//! Sending requests: headers, redirects, timeouts, retries, and errors.

use std::cell::Cell;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use backon::{BackoffBuilder, ExponentialBuilder};
use jiff::fmt::rfc2822;
use serde_json::{Map, Value};
use ureq::http::header::{
    ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderValue, LOCATION, RETRY_AFTER,
};
use ureq::http::{self, Method};
use ureq::tls::{RootCerts, TlsConfig};

use super::ApiUrl;
use crate::clock::Clock;
use crate::error::{CliError, Exit, Result, code};
use crate::output::{Notes, Tone};
use crate::token::{self, Token};

const JSON: &str = "application/json";
const IDEMPOTENCY_KEY: &str = "Idempotency-Key";

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Long enough for a deploy, during which the API asks GitHub about the commit.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
/// 200 log lines per page stay far below this.
const MAX_BODY_BYTES: u64 = 32 * 1024 * 1024;

const MAX_RETRIES: usize = 3;
const FIRST_RETRY_DELAY: Duration = Duration::from_millis(500);
const MAX_RETRY_DELAY: Duration = Duration::from_secs(8);
/// The rate limit window is a minute; a server asking for more than that gets
/// its answer shown instead of a CLI that looks frozen.
const MAX_RETRY_AFTER: Duration = Duration::from_secs(65);
/// A server asking for a longer wait than this makes the CLI look frozen.
const LONG_WAIT: Duration = Duration::from_secs(3);

/// What Laravel says when a policy refuses and gives no reason of its own.
const REFUSALS_WITHOUT_A_REASON: [&str; 3] =
    ["This action is unauthorized.", "Forbidden", "Forbidden."];

pub struct Request<'a> {
    method: Method,
    segments: Vec<&'a str>,
    query: Vec<(&'static str, String)>,
    body: Option<Value>,
    idempotency_key: Option<&'a str>,
}

impl<'a> Request<'a> {
    pub fn new(method: Method, segments: &[&'a str]) -> Self {
        Self {
            method,
            segments: segments.to_vec(),
            query: Vec::new(),
            body: None,
            idempotency_key: None,
        }
    }

    #[must_use]
    pub fn query(mut self, query: &[(&'static str, String)]) -> Self {
        self.query = query.to_vec();
        self
    }

    #[must_use]
    pub fn body(mut self, body: Value) -> Self {
        self.body = Some(body);
        self
    }

    #[must_use]
    pub fn idempotency_key(mut self, key: &'a str) -> Self {
        self.idempotency_key = Some(key);
        self
    }

    pub fn segments(&self) -> &[&'a str] {
        &self.segments
    }

    /// Sending it twice cannot do something twice.
    fn is_repeatable(&self) -> bool {
        self.method == Method::GET || self.idempotency_key.is_some()
    }
}

struct Reply {
    status: u16,
    retry_after: Option<String>,
    location: Option<String>,
    body: Vec<u8>,
}

/// Why no reply arrived, and whether trying again can help.
struct TransportError {
    message: String,
    transient: bool,
}

pub struct Client<'a> {
    agent: ureq::Agent,
    base: ApiUrl,
    token: Token,
    clock: &'a dyn Clock,
    notes: Notes<'a>,
    /// The user knows that the server is slow; until it answers in time again.
    slow_noted: Cell<bool>,
}

impl<'a> Client<'a> {
    pub fn new(base: ApiUrl, token: Token, clock: &'a dyn Clock, notes: Notes<'a>) -> Self {
        let mut config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            // The API never redirects. Following one would send the request,
            // and possibly the token, somewhere the user did not name.
            .max_redirects(0)
            .max_redirects_will_error(false)
            .https_only(!base.is_plain_http())
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .timeout_global(Some(REQUEST_TIMEOUT))
            .user_agent(user_agent())
            // The operating system's trust store, so a self-hosted API behind a
            // private CA works the way it does in the browser.
            .tls_config(
                TlsConfig::builder()
                    .root_certs(RootCerts::PlatformVerifier)
                    .build(),
            );
        if base.is_plain_http() {
            // `http_proxy` would carry a localhost token to another machine.
            config = config.proxy(None);
        }
        Self {
            agent: config.build().new_agent(),
            base,
            token,
            clock,
            notes,
            slow_noted: Cell::new(false),
        }
    }

    pub fn base(&self) -> &ApiUrl {
        &self.base
    }

    pub fn clock(&self) -> &'a dyn Clock {
        self.clock
    }

    /// Sends the request and returns its JSON body, `null` for `204`.
    pub fn send(&self, request: &Request<'_>) -> Result<Value> {
        let reply = self.send_with_retries(request).map_err(|error| {
            let message = token::redact(&error.message).into_owned();
            let mut failure = CliError::failure(code::NETWORK, message);
            failure.transient = error.transient;
            failure
        })?;
        self.interpret(&reply)
    }

    /// `backon` computes the delays. Its blocking `retry` cannot wait for
    /// `Retry-After` (only the async one can), hence the loop.
    fn send_with_retries(
        &self,
        request: &Request<'_>,
    ) -> std::result::Result<Reply, TransportError> {
        let mut delays = ExponentialBuilder::default()
            .with_min_delay(FIRST_RETRY_DELAY)
            .with_max_delay(MAX_RETRY_DELAY)
            .with_max_times(MAX_RETRIES)
            .with_jitter()
            .build();
        loop {
            let outcome = self.attempt(request);
            let (transient, retry_after) = match &outcome {
                Ok(reply) => (is_transient(reply.status), self.retry_after(reply)),
                Err(error) => (error.transient, None),
            };
            if !transient || !request.is_repeatable() {
                return outcome;
            }
            let Some(delay) = delays.next() else {
                return outcome;
            };
            let wait = retry_after.map_or(delay, |asked| asked.max(delay));
            if wait > MAX_RETRY_AFTER {
                return outcome;
            }
            let seconds = wait.as_secs_f64().ceil();
            if matches!(&outcome, Ok(reply) if reply.status == 429) {
                self.say(&format!(
                    "Kena rate limit. Dicoba lagi dalam {seconds} detik."
                ));
            } else if retry_after.is_some_and(|asked| asked >= LONG_WAIT) {
                self.say(&format!(
                    "Server sedang bermasalah. Dicoba lagi dalam {seconds} detik."
                ));
            }
            self.clock.sleep(wait);
        }
    }

    /// Stderr being gone is no reason to give up the request.
    fn say(&self, text: &str) {
        let _ = self.notes.note(Tone::Dim, text);
    }

    /// The exchange runs on a thread of its own, so this one can tell the user
    /// when it takes long.
    fn attempt(&self, request: &Request<'_>) -> std::result::Result<Reply, TransportError> {
        let url = self.base.endpoint(&request.segments, &request.query);
        let mut authorization = HeaderValue::from_str(&format!("Bearer {}", self.token.expose()))
            .expect("a parsed token is plain ASCII");
        authorization.set_sensitive(true);

        let mut builder = http::Request::builder()
            .method(request.method.clone())
            .uri(url.as_str())
            .header(AUTHORIZATION, authorization)
            .header(ACCEPT, JSON);
        if let Some(key) = request.idempotency_key {
            builder = builder.header(IDEMPOTENCY_KEY, key);
        }
        let body = request.body.as_ref().map(Value::to_string);
        let agent = &self.agent;
        let (sender, receiver) = mpsc::channel();
        thread::scope(|scope| {
            scope.spawn(move || sender.send(exchange(agent, builder, body)));
            let mut outcome = receiver.recv_timeout(self.clock.patience_with_a_request());
            let is_slow = matches!(outcome, Err(RecvTimeoutError::Timeout));
            // Once per slow spell: a follow sends many requests.
            if is_slow && !self.slow_noted.replace(is_slow) {
                self.say("Server belum menjawab, masih ditunggu.");
            }
            if is_slow {
                outcome = receiver.recv().map_err(RecvTimeoutError::from);
            } else {
                self.slow_noted.set(false);
            }
            outcome.expect("the exchange always has an outcome")
        })
    }

    /// Seconds or an HTTP date.
    fn retry_after(&self, reply: &Reply) -> Option<Duration> {
        let raw = reply.retry_after.as_deref()?.trim();
        if let Ok(seconds) = raw.parse() {
            return Some(Duration::from_secs(seconds));
        }
        let at = rfc2822::parse(raw).ok()?.timestamp();
        Some(Duration::try_from(at.duration_since(self.clock.now())).unwrap_or_default())
    }

    fn interpret(&self, reply: &Reply) -> Result<Value> {
        let status = reply.status;
        if status == 204 {
            return Ok(Value::Null);
        }
        if (300..400).contains(&status) {
            let target = reply.location.as_deref().unwrap_or("alamat lain");
            let mut error = CliError::failure(
                code::UNEXPECTED_RESPONSE,
                format!(
                    "{} mengalihkan request ke {}. Demi keamanan token, pengalihan tidak diikuti.",
                    self.base,
                    token::redact(target)
                ),
            )
            .hint("Periksa alamat API (`--api-url` atau `SAKALA_API_URL`).");
            error.http_status = Some(status);
            return Err(error);
        }
        let mut body: Option<Value> = serde_json::from_slice(&reply.body).ok();
        if let Some(body) = &mut body {
            redact_value(body, self.token.expose());
        }
        if (200..300).contains(&status) {
            return match body {
                Some(body @ Value::Object(_)) => Ok(body),
                _ => {
                    let mut error = CliError::failure(
                        code::UNEXPECTED_RESPONSE,
                        format!("Jawaban {} bukan jawaban API Sakala.", self.base),
                    )
                    .hint("Periksa alamat API (`--api-url` atau `SAKALA_API_URL`).");
                    error.http_status = Some(status);
                    Err(error)
                }
            };
        }
        let fields = match body {
            Some(Value::Object(fields)) => fields,
            _ => Map::new(),
        };
        Err(api_error(status, fields, self.retry_after(reply)))
    }
}

/// Sends one request and reads its whole reply.
fn exchange(
    agent: &ureq::Agent,
    builder: http::request::Builder,
    body: Option<String>,
) -> std::result::Result<Reply, TransportError> {
    let response = match body {
        Some(body) => builder
            .header(CONTENT_TYPE, JSON)
            .body(body)
            .map_err(ureq::Error::from)
            .and_then(|request| agent.run(request)),
        None => builder
            .body(())
            .map_err(ureq::Error::from)
            .and_then(|request| agent.run(request)),
    };
    let mut response = response.map_err(|error| describe(&error))?;
    let text = |headers: &HeaderMap, name| {
        let value: &HeaderValue = headers.get(name)?;
        value.to_str().ok().map(str::to_owned)
    };
    let retry_after = text(response.headers(), RETRY_AFTER);
    let location = text(response.headers(), LOCATION);
    let status = response.status().as_u16();
    let body = response
        .body_mut()
        .with_config()
        .limit(MAX_BODY_BYTES)
        .read_to_vec()
        .map_err(|error| describe(&error))?;
    Ok(Reply {
        status,
        retry_after,
        location,
        body,
    })
}

fn is_transient(status: u16) -> bool {
    status == 429 || status >= 500
}

pub fn user_agent() -> String {
    format!(
        "sakala-cli/{} ({}; {})",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    )
}

/// Our own token never comes back out, whatever the server puts in a body.
fn redact_value(value: &mut Value, secret: &str) {
    match value {
        Value::String(text) if text.contains(secret) => {
            *text = text.replace(secret, token::REDACTED);
        }
        Value::Array(items) => items.iter_mut().for_each(|item| redact_value(item, secret)),
        Value::Object(fields) => {
            if fields.keys().any(|key| key.contains(secret)) {
                *fields = std::mem::take(fields)
                    .into_iter()
                    .map(|(key, value)| (key.replace(secret, token::REDACTED), value))
                    .collect();
            }
            fields
                .values_mut()
                .for_each(|value| redact_value(value, secret));
        }
        _ => {}
    }
}

const HOST_NOT_FOUND: &str =
    "Alamat server tidak ditemukan. Periksa koneksi internet dan alamat API.";

/// The standard library has no error kind for a name that does not resolve:
/// on Unix only its text tells, on Windows the Winsock codes from
/// `WSAHOST_NOT_FOUND` to `WSANO_DATA`.
fn is_failed_lookup(error: &std::io::Error) -> bool {
    if cfg!(windows) {
        matches!(error.raw_os_error(), Some(11001..=11004))
    } else {
        error
            .to_string()
            .starts_with("failed to lookup address information")
    }
}

fn describe(error: &ureq::Error) -> TransportError {
    use ureq::Error;

    let (message, transient) = match error {
        Error::Timeout(_) | Error::BodyStalled => {
            ("Server tidak menjawab tepat waktu.".to_owned(), true)
        }
        Error::HostNotFound => (HOST_NOT_FOUND.to_owned(), true),
        Error::Io(error) if is_failed_lookup(error) => (HOST_NOT_FOUND.to_owned(), true),
        // Also when the proxy answers with an error: it says that for a server
        // it cannot reach.
        Error::ConnectProxyFailed(reason) => (
            format!("Tidak bisa terhubung ke server lewat proxy: {reason}"),
            true,
        ),
        Error::ConnectionFailed => ("Tidak bisa terhubung ke server.".to_owned(), true),
        // rustls reports a certificate it does not trust as invalid data.
        Error::Io(error) if error.kind() == std::io::ErrorKind::InvalidData => {
            (format!("Koneksi aman ke server gagal: {error}"), false)
        }
        Error::Io(error) => (format!("Tidak bisa terhubung ke server: {error}"), true),
        Error::Rustls(error) => (format!("Koneksi aman ke server gagal: {error}"), false),
        Error::Tls(error) => (format!("Koneksi aman ke server gagal: {error}"), false),
        Error::BodyExceedsLimit(_) => ("Jawaban server terlalu besar.".to_owned(), false),
        other => (format!("Request ke server gagal: {other}"), false),
    };
    TransportError { message, transient }
}

fn api_error(
    status: u16,
    mut fields: Map<String, Value>,
    retry_after: Option<Duration>,
) -> CliError {
    let mut take_text = |name: &str| match fields.remove(name) {
        Some(Value::String(text)) if !text.is_empty() => Some(text),
        _ => None,
    };
    let code = take_text("code");
    let mut message = take_text("message");
    let mut hints = Vec::new();
    if status == 403
        && code.is_none()
        && message
            .as_deref()
            .is_none_or(|text| REFUSALS_WITHOUT_A_REASON.contains(&text))
    {
        message = None;
        hints.push("Lihat peran dan workspace token ini dengan `sakala whoami`.".to_owned());
    }
    let mut error = CliError {
        exit: Exit::from_status(status),
        message: message.unwrap_or_else(|| fallback_message(status)),
        code,
        http_status: Some(status),
        details: Box::default(),
        hints: Vec::new(),
        broken_pipe: false,
        transient: is_transient(status),
    };
    if let Some(Value::Object(errors)) = fields.get("errors") {
        for text in errors
            .values()
            .filter_map(Value::as_array)
            .flatten()
            .filter_map(Value::as_str)
            // Laravel repeats the first field message as `message`.
            .filter(|text| *text != error.message)
        {
            hints.push(format!("- {text}"));
        }
    }
    if let Some(Value::Array(scopes)) = fields.get("required_scopes") {
        let scopes: Vec<_> = scopes.iter().filter_map(Value::as_str).collect();
        hints.push(format!("Scope yang dibutuhkan: {}", scopes.join(", ")));
    }
    match status {
        401 => hints.push(
            "Setelah punya token baru, jalankan `sakala login` atau ganti SAKALA_TOKEN.".to_owned(),
        ),
        429 if error.code.is_none() => {
            error.message = "Terlalu banyak request dalam satu menit.".to_owned();
        }
        _ => {}
    }
    if let Some(wait) = retry_after {
        hints.push(format!("Coba lagi dalam {} detik.", wait.as_secs()));
        fields
            .entry("retry_after")
            .or_insert_with(|| wait.as_secs().into());
    }
    error.details = Box::new(fields);
    error.hints = hints;
    error
}

fn fallback_message(status: u16) -> String {
    match status {
        401 => "Token tidak valid atau sudah berakhir.".to_owned(),
        403 => "Peranmu di workspace ini tidak mengizinkannya, atau project-nya milik \
                workspace lain."
            .to_owned(),
        404 => "Tidak ditemukan.".to_owned(),
        500..=599 => format!("Server sedang bermasalah (HTTP {status})."),
        _ => format!("Server menjawab HTTP {status}."),
    }
}
