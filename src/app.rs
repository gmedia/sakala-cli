//! What a command can reach: the outside world, the output, and the session.

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::PathBuf;

use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};

use crate::api::url::DEFAULT_API_URL;
use crate::api::{ApiUrl, Client};
use crate::cli::GlobalArgs;
use crate::clock::Clock;
use crate::config::{self, Config, ConfigStore};
use crate::error::{CliError, Exit, Result, code};
use crate::output::{Notes, Tone, Ui};
use crate::token::Token;

pub mod env {
    pub const TOKEN: &str = "SAKALA_TOKEN";
    pub const API_URL: &str = "SAKALA_API_URL";
    pub const PROFILE: &str = "SAKALA_PROFILE";
    pub const PROJECT: &str = "SAKALA_PROJECT";
    pub const CONFIG_DIR: &str = "SAKALA_CONFIG_DIR";
}

const HOURS_PER_DAY: i64 = 24;
/// A token is about to expire when a fifth of its lifetime is left, and never
/// earlier than this: a token made for a week must not be nagged about all week.
const EXPIRY_WARNING: SignedDuration = SignedDuration::from_hours(7 * HOURS_PER_DAY);
const EXPIRY_WARNING_SHARE: i32 = 5;
/// Up to here, hours say more than days.
const HOURS_SPOKEN: i64 = 48;

/// Everything that belongs to the process, so tests can run the whole CLI
/// without one.
pub struct Host<'a> {
    pub env: HashMap<String, String>,
    pub stdin: &'a mut dyn BufRead,
    pub stdin_is_terminal: bool,
    pub stdout: &'a mut dyn Write,
    pub stdout_is_terminal: bool,
    pub stderr: &'a mut dyn Write,
    pub color_out: bool,
    pub color_err: bool,
    pub clock: &'a dyn Clock,
    pub time_zone: TimeZone,
    /// Reads one line from the terminal without showing it.
    pub read_secret: &'a mut dyn FnMut() -> std::io::Result<String>,
    pub config_dir: Option<PathBuf>,
}

pub struct App<'a> {
    pub ui: Ui<'a>,
    pub env: HashMap<String, String>,
    pub stdin: &'a mut dyn BufRead,
    pub stdin_is_terminal: bool,
    pub stdout_is_terminal: bool,
    pub clock: &'a dyn Clock,
    pub time_zone: TimeZone,
    pub read_secret: &'a mut dyn FnMut() -> std::io::Result<String>,
    pub config_dir: Option<PathBuf>,
    pub global: GlobalArgs,
}

impl<'a> App<'a> {
    pub fn new(host: Host<'a>, global: GlobalArgs) -> Self {
        Self {
            ui: Ui {
                out: host.stdout,
                notes: Notes::new(
                    host.stderr,
                    global.quiet || global.json,
                    host.color_err && !global.no_color,
                ),
                json: global.json,
                quiet: global.quiet,
                color_out: host.color_out && !global.no_color,
            },
            env: host.env,
            stdin: host.stdin,
            stdin_is_terminal: host.stdin_is_terminal,
            stdout_is_terminal: host.stdout_is_terminal,
            clock: host.clock,
            time_zone: host.time_zone,
            read_secret: host.read_secret,
            config_dir: host.config_dir,
            global,
        }
    }

    /// An environment variable; empty counts as unset.
    pub fn env(&self, name: &str) -> Option<&str> {
        self.env
            .get(name)
            .map(|value| value.trim())
            .filter(|value| !value.is_empty())
    }

    pub fn store(&self) -> Result<ConfigStore> {
        let dir = self
            .env(env::CONFIG_DIR)
            .map(PathBuf::from)
            .or_else(|| self.config_dir.clone())
            .ok_or_else(|| {
                CliError::failure(code::CONFIG, "Folder config pengguna tidak ditemukan.")
                    .hint("Isi SAKALA_CONFIG_DIR dengan folder yang bisa ditulis.")
            })?;
        Ok(ConfigStore::new(dir))
    }

    /// The address the user named for this run, by flag or environment.
    pub fn named_api_url(&self) -> Result<Option<ApiUrl>> {
        self.global
            .api_url
            .as_deref()
            .or_else(|| self.env(env::API_URL))
            .map(ApiUrl::parse)
            .transpose()
    }

    pub fn profile_name(&self, config: &Config) -> Result<String> {
        let name = self
            .global
            .profile
            .as_deref()
            .or_else(|| self.env(env::PROFILE))
            .unwrap_or(&config.default_profile);
        config::validate_profile_name(name).map(str::to_owned)
    }

    /// A client with the token this run should use.
    ///
    /// `SAKALA_TOKEN` stands on its own and never takes a saved profile's
    /// address. A saved token only ever goes to the address it was saved for.
    pub fn connect(&mut self) -> Result<Client<'a>> {
        let named = self.named_api_url()?;
        if let Some(raw) = self.env(env::TOKEN) {
            if self.global.profile.is_some() {
                return Err(CliError::usage(
                    "SAKALA_TOKEN dan --profile sama-sama diisi. Pakai salah satu.",
                ));
            }
            let token = Token::parse(raw).map_err(|_| {
                CliError::new(
                    Exit::Auth,
                    code::TOKEN_FORMAT,
                    "Isi SAKALA_TOKEN bukan token Sakala.",
                )
                .hint("Token berawalan skl_pat_ dan dibuat di Console, menu Pengaturan.")
            })?;
            let base = match named {
                Some(url) => url,
                None => ApiUrl::parse(DEFAULT_API_URL)?,
            };
            return Ok(self.client(base, token));
        }

        let store = self.store()?;
        self.warn_about_exposed_config(&store)?;
        let config = store.load()?;
        let name = self.profile_name(&config)?;
        let Some(profile) = config.profiles.get(&name) else {
            let mut error = CliError::new(
                Exit::Auth,
                code::NOT_LOGGED_IN,
                format!("Belum login di profil `{name}`."),
            )
            .hint("Jalankan `sakala login`, atau isi SAKALA_TOKEN di CI.");
            if !config.profiles.is_empty() {
                let known: Vec<_> = config.profiles.keys().map(String::as_str).collect();
                error = error.hint(format!("Profil yang tersimpan: {}", known.join(", ")));
            }
            return Err(error);
        };
        let saved = ApiUrl::parse(&profile.api_url)?;
        if named.is_some_and(|named| named != saved) {
            return Err(CliError::usage(format!(
                "Token profil `{name}` hanya dikirim ke {saved}, bukan ke alamat API lain."
            ))
            .hint("Login ke server itu dengan `sakala login --profile NAMA --api-url URL`."));
        }
        self.warn_about_expiry(profile.created_at.as_deref(), &profile.expires_at)?;
        Ok(self.client(saved, profile.token.clone()))
    }

    pub fn client(&self, base: ApiUrl, token: Token) -> Client<'a> {
        Client::new(base, token, self.clock, self.ui.notes.clone())
    }

    pub fn warn_about_exposed_config(&mut self, store: &ConfigStore) -> Result<()> {
        for path in store.exposed_paths() {
            self.ui.warn(&format!(
                "{} bisa dibuka akun lain di komputer ini. Tutup dengan `chmod go-rwx`.",
                path.display()
            ))?;
        }
        Ok(())
    }

    pub fn warn_about_expiry(&mut self, created_at: Option<&str>, expires_at: &str) -> Result<()> {
        let Ok(expires_at) = expires_at.parse::<Timestamp>() else {
            return Ok(());
        };
        let left = expires_at.duration_since(self.clock.now());
        let limit = created_at
            .and_then(|at| at.parse::<Timestamp>().ok())
            .map_or(EXPIRY_WARNING, |created_at| {
                EXPIRY_WARNING.min(expires_at.duration_since(created_at) / EXPIRY_WARNING_SHARE)
            });
        if left.is_negative() || left > limit {
            return Ok(());
        }
        let hours = left.as_hours();
        let left = match hours {
            0 => "kurang dari satu jam lagi".to_owned(),
            1..=HOURS_SPOKEN => format!("{hours} jam lagi"),
            _ => format!("{} hari lagi", hours / HOURS_PER_DAY),
        };
        let text = format!(
            "Token hanya berlaku sampai {} ({left}). Buat ulang di Console, lalu jalankan \
             `sakala login` atau ganti SAKALA_TOKEN.",
            self.local_time(&expires_at.to_string())
        );
        self.ui.note(Tone::Warning, &text)
    }

    /// An API time in the user's time zone; anything unreadable as it came.
    pub fn local_time(&self, raw: &str) -> String {
        self.format_time(raw, "%Y-%m-%d %H:%M")
    }

    pub fn log_time(&self, raw: &str) -> String {
        self.format_time(raw, "%Y-%m-%d %H:%M:%S")
    }

    fn format_time(&self, raw: &str, format: &str) -> String {
        raw.parse::<Timestamp>().map_or_else(
            |_| raw.to_owned(),
            |time| {
                time.to_zoned_datetime(self.time_zone.clone())
                    .strftime(format)
                    .to_string()
            },
        )
    }

    /// The `PROJECT` argument or `SAKALA_PROJECT`.
    pub fn project_reference(&self, argument: Option<&str>) -> Result<String> {
        argument
            .or_else(|| self.env(env::PROJECT))
            .map(str::to_owned)
            .ok_or_else(|| {
                CliError::usage("Project belum disebut.")
                    .hint("Tulis slug atau ID project, atau isi SAKALA_PROJECT.")
            })
    }

    /// `[PROJECT] LAST`: the project may be left out when `SAKALA_PROJECT` is set.
    pub fn project_and_last(&self, first: &str, second: Option<&str>) -> Result<(String, String)> {
        match second {
            Some(last) => Ok((first.to_owned(), last.to_owned())),
            None => Ok((self.project_reference(None)?, first.to_owned())),
        }
    }
}
