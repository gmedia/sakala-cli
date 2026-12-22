//! Running the whole CLI in-process against a mock server that enforces the
//! contract, with a clock that never waits.

#![allow(dead_code, reason = "each test binary uses part of this")]

pub mod contract;
pub mod fixtures;

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use contract::Contract;
use jiff::Timestamp;
use jiff::tz::{Offset, TimeZone};
use sakala_cli::clock::Clock;
use sakala_cli::{Host, run};
use serde_json::Value;
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

const API_PATH: &str = "/api/token/v1";
/// Seven hours ahead, no daylight saving: WIB.
const WIB: Offset = jiff::tz::offset(7);
pub const NOW: &str = "2026-12-22T03:10:00Z";

/// Not a real token: the server made this shape up for its documentation.
pub fn token() -> String {
    format!("skl_pat_{}{}", "Contoh0123".repeat(4), "0badcafe")
}

#[derive(Clone)]
pub struct Reply {
    status: u16,
    body: Value,
    headers: Vec<(&'static str, String)>,
    /// Outside the contract on purpose: a proxy's error page, a newer API.
    unchecked: bool,
    delay: Duration,
}

impl Reply {
    pub fn new(status: u16, body: Value) -> Self {
        Self {
            status,
            body,
            headers: Vec::new(),
            unchecked: false,
            delay: Duration::ZERO,
        }
    }

    pub fn ok(data: Value) -> Self {
        Self::new(200, serde_json::json!({ "data": data }))
    }

    pub fn created(data: Value) -> Self {
        Self::new(201, serde_json::json!({ "data": data }))
    }

    pub fn empty() -> Self {
        Self::new(204, Value::Null)
    }

    pub fn error(status: u16, message: &str) -> Self {
        Self::new(status, serde_json::json!({ "message": message }))
    }

    pub fn header(mut self, name: &'static str, value: impl ToString) -> Self {
        self.headers.push((name, value.to_string()));
        self
    }

    pub fn after(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }

    pub fn unchecked(mut self) -> Self {
        self.unchecked = true;
        self
    }
}

#[derive(Debug, Clone)]
pub struct Seen {
    pub method: String,
    pub path: String,
    pub query: HashMap<String, String>,
    pub headers: HashMap<String, String>,
    pub body: Value,
}

struct Route {
    method: String,
    path: String,
    replies: Vec<Reply>,
    served: usize,
}

#[derive(Default)]
struct Script {
    routes: Vec<Route>,
    seen: Vec<Seen>,
    problems: Vec<String>,
}

struct Responder {
    contract: Contract,
    script: Arc<Mutex<Script>>,
}

impl Respond for Responder {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let mut script = self.script.lock().unwrap();
        let method = request.method.to_string();
        let path = request.url.path().strip_prefix(API_PATH);
        let Some(path) = path.map(str::to_owned) else {
            script
                .problems
                .push(format!("{} is outside {API_PATH}", request.url));
            return ResponseTemplate::new(599);
        };
        let query: Vec<(String, String)> = request
            .url
            .query_pairs()
            .map(|(name, value)| (name.into_owned(), value.into_owned()))
            .collect();
        let headers: HashMap<String, String> = request
            .headers
            .iter()
            .map(|(name, value)| {
                let value = String::from_utf8_lossy(value.as_bytes()).into_owned();
                (name.as_str().to_owned(), value)
            })
            .collect();
        let names = headers.keys().cloned().collect();
        let mut problems =
            self.contract
                .check_request(&method, &path, &query, &names, &request.body);
        if headers.get("authorization") != Some(&format!("Bearer {}", token())) {
            problems.push(format!("{method} {path} came without the token"));
        }
        script.seen.push(Seen {
            method: method.clone(),
            path: path.clone(),
            query: query.into_iter().collect(),
            headers,
            body: serde_json::from_slice(&request.body).unwrap_or(Value::Null),
        });

        let route = script
            .routes
            .iter_mut()
            .find(|route| route.method == method && route.path == path);
        let Some(route) = route else {
            problems.push(format!("the test has no reply for {method} {path}"));
            script.problems.append(&mut problems);
            return ResponseTemplate::new(599);
        };
        // The last reply repeats.
        let reply = route.replies[route.served.min(route.replies.len() - 1)].clone();
        route.served += 1;
        if !reply.unchecked {
            problems.extend(self.contract.check_response(
                &method,
                &path,
                reply.status,
                &reply.body,
            ));
        }
        script.problems.append(&mut problems);

        let mut response = ResponseTemplate::new(reply.status).set_delay(reply.delay);
        if !reply.body.is_null() {
            response = response.set_body_json(&reply.body);
        }
        for (name, value) in &reply.headers {
            response = response.insert_header(*name, value.as_str());
        }
        response
    }
}

/// Counts what would have been waited, and moves the time by it.
pub struct FakeClock {
    now: RefCell<Timestamp>,
    pub sleeps: RefCell<Vec<Duration>>,
    /// Ends an endless follow the way Ctrl+C would: by not coming back.
    stop_after: Option<usize>,
    slow_after: Duration,
}

struct Interrupted;

impl Clock for FakeClock {
    fn now(&self) -> Timestamp {
        *self.now.borrow()
    }

    fn sleep(&self, duration: Duration) {
        self.sleeps.borrow_mut().push(duration);
        let next = *self.now.borrow() + duration;
        *self.now.borrow_mut() = next;
        if self.stop_after == Some(self.sleeps.borrow().len()) {
            std::panic::resume_unwind(Box::new(Interrupted));
        }
    }

    fn patience_with_a_request(&self) -> Duration {
        self.slow_after
    }
}

pub struct Output {
    pub exit: Option<u8>,
    pub stdout: String,
    pub stderr: String,
    pub sleeps: Vec<Duration>,
}

impl Output {
    /// Everything a user would see, for snapshots.
    pub fn transcript(&self) -> String {
        format!(
            "exit: {}\n--- stdout\n{}--- stderr\n{}",
            self.exit
                .map_or_else(|| "interrupted".to_owned(), |exit| exit.to_string()),
            self.stdout,
            self.stderr
        )
    }

    pub fn json(&self) -> Value {
        serde_json::from_str(&self.stdout)
            .unwrap_or_else(|error| panic!("{error} in {}", self.transcript()))
    }

    pub fn error_json(&self) -> Value {
        serde_json::from_str(&self.stderr)
            .unwrap_or_else(|error| panic!("{error} in {}", self.transcript()))
    }
}

pub struct Sandbox {
    pub env: HashMap<String, String>,
    pub stdin: String,
    pub stdin_is_terminal: bool,
    pub stdout_is_terminal: bool,
    pub color: bool,
    /// What is typed at the hidden prompt.
    pub typed_secret: Option<String>,
    pub stop_after_sleeps: Option<usize>,
    /// When a request counts as slow. Far away, so a busy machine changes no
    /// output, except in the test about it.
    pub slow_after: Duration,
    dir: tempfile::TempDir,
    server: MockServer,
    script: Arc<Mutex<Script>>,
    // Dropped last: the server runs on it.
    _runtime: tokio::runtime::Runtime,
}

impl Sandbox {
    /// Logged in through `SAKALA_TOKEN`, as in CI.
    pub fn new() -> Self {
        let mut sandbox = Self::logged_out();
        sandbox.env.insert("SAKALA_TOKEN".into(), token());
        sandbox.env.insert("SAKALA_API_URL".into(), sandbox.url());
        sandbox
    }

    pub fn logged_out() -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let script = Arc::new(Mutex::new(Script::default()));
        let server = runtime.block_on(async {
            let server = MockServer::start().await;
            Mock::given(any())
                .respond_with(Responder {
                    contract: Contract::load(),
                    script: Arc::clone(&script),
                })
                .mount(&server)
                .await;
            server
        });
        Self {
            env: HashMap::new(),
            stdin: String::new(),
            stdin_is_terminal: false,
            stdout_is_terminal: false,
            color: false,
            typed_secret: None,
            stop_after_sleeps: None,
            slow_after: Duration::from_secs(600),
            dir: tempfile::tempdir().unwrap(),
            server,
            script,
            _runtime: runtime,
        }
    }

    pub fn url(&self) -> String {
        self.server.uri()
    }

    pub fn config_path(&self) -> PathBuf {
        self.dir.path().join("sakala").join("config.json")
    }

    pub fn on(&self, method: &str, path: &str, replies: impl Into<Vec<Reply>>) -> &Self {
        self.script.lock().unwrap().routes.push(Route {
            method: method.to_owned(),
            path: path.to_owned(),
            replies: replies.into(),
            served: 0,
        });
        self
    }

    pub fn get(&self, path: &str, replies: impl Into<Vec<Reply>>) -> &Self {
        self.on("GET", path, replies)
    }

    pub fn seen(&self) -> Vec<Seen> {
        self.script.lock().unwrap().seen.clone()
    }

    pub fn seen_on(&self, method: &str, path: &str) -> Vec<Seen> {
        self.seen()
            .into_iter()
            .filter(|seen| seen.method == method && seen.path == path)
            .collect()
    }

    /// Runs one command, then fails the test if a request or a reply broke the
    /// contract, or if the token shows up in what was printed.
    pub fn run(&self, args: &[&str]) -> Output {
        let clock = FakeClock {
            now: RefCell::new(NOW.parse().unwrap()),
            sleeps: RefCell::default(),
            stop_after: self.stop_after_sleeps,
            slow_after: self.slow_after,
        };
        let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
        let mut stdin = Cursor::new(self.stdin.clone().into_bytes());
        let mut read_secret = || {
            self.typed_secret
                .clone()
                .ok_or_else(|| std::io::Error::other("the test typed nothing"))
        };
        let arguments = std::iter::once("sakala")
            .chain(args.iter().copied())
            .map(Into::into)
            .collect();
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run(
                arguments,
                Host {
                    env: self.env.clone(),
                    stdin: &mut stdin,
                    stdin_is_terminal: self.stdin_is_terminal,
                    stdout: &mut stdout,
                    stdout_is_terminal: self.stdout_is_terminal,
                    stderr: &mut stderr,
                    color_out: self.color,
                    color_err: self.color,
                    clock: &clock,
                    time_zone: TimeZone::fixed(WIB),
                    read_secret: &mut read_secret,
                    config_dir: Some(self.dir.path().join("sakala")),
                },
            )
        }));
        let exit = match outcome {
            Ok(exit) => Some(exit),
            Err(panic) if panic.is::<Interrupted>() => None,
            Err(panic) => std::panic::resume_unwind(panic),
        };
        let output = Output {
            exit,
            stdout: String::from_utf8(stdout).unwrap(),
            stderr: String::from_utf8(stderr).unwrap(),
            sleeps: clock.sleeps.take(),
        };
        let problems = std::mem::take(&mut self.script.lock().unwrap().problems);
        assert!(
            problems.is_empty(),
            "{problems:#?}\n{}",
            output.transcript()
        );
        let transcript = output.transcript();
        assert!(
            !transcript.contains(&token()),
            "the token was printed: {transcript}"
        );
        output
    }
}
