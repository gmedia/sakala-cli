//! One error type for the whole CLI, carrying its exit code.

use serde_json::{Map, Value, json};

/// Process exit codes, part of the CLI's interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Exit {
    Ok = 0,
    Failure = 1,
    Usage = 2,
    Auth = 3,
    Forbidden = 4,
    NotFound = 5,
    RateLimited = 6,
}

impl Exit {
    pub fn from_status(status: u16) -> Self {
        match status {
            401 => Self::Auth,
            403 => Self::Forbidden,
            404 => Self::NotFound,
            429 => Self::RateLimited,
            _ => Self::Failure,
        }
    }
}

/// `code` values this CLI sets itself, next to the ones the API sends.
pub mod code {
    pub const USAGE: &str = "USAGE";
    /// A question was answered with no.
    pub const CANCELLED: &str = "CANCELLED";
    pub const NOT_LOGGED_IN: &str = "NOT_LOGGED_IN";
    pub const TOKEN_FORMAT: &str = "TOKEN_FORMAT";
    pub const CONFIG: &str = "CONFIG";
    pub const NETWORK: &str = "NETWORK";
    pub const UNEXPECTED_RESPONSE: &str = "UNEXPECTED_RESPONSE";
    pub const TOKEN_API_DISABLED: &str = "TOKEN_API_DISABLED";
    pub const PROJECT_NOT_FOUND: &str = "PROJECT_NOT_FOUND";
    pub const DEPLOYMENT_NOT_FOUND: &str = "DEPLOYMENT_NOT_FOUND";
    pub const NO_ACTIVE_DEPLOYMENT: &str = "NO_ACTIVE_DEPLOYMENT";
    pub const NO_ROLLBACK_TARGET: &str = "NO_ROLLBACK_TARGET";
    pub const DEPLOYMENT_FAILED: &str = "DEPLOYMENT_FAILED";
    pub const DEPLOYMENT_CANCELLED: &str = "DEPLOYMENT_CANCELLED";
    pub const VARIABLE_NOT_FOUND: &str = "VARIABLE_NOT_FOUND";
    pub const SECRET_NOT_READABLE: &str = "SECRET_NOT_READABLE";
    /// The deployment exists; only watching it ended early.
    pub const FOLLOW_INTERRUPTED: &str = "FOLLOW_INTERRUPTED";
    pub const RUNTIME_LOGS_DISABLED: &str = "RUNTIME_LOGS_DISABLED";
    pub const TOKEN_SCOPE_MISSING: &str = "TOKEN_SCOPE_MISSING";
    pub const LOG_SEARCH_TOO_BROAD: &str = "LOG_SEARCH_TOO_BROAD";
}

#[derive(Debug, Clone, PartialEq)]
pub struct CliError {
    pub exit: Exit,
    /// The API's `code`, one of [`code`], or none when the API sent none.
    pub code: Option<String>,
    pub message: String,
    pub http_status: Option<u16>,
    /// The other fields of the API's error body, for `--json`.
    /// Boxed to keep `Result<()>` small.
    pub details: Box<Map<String, Value>>,
    /// Extra lines for people, such as the next command to run.
    pub hints: Vec<String>,
    /// The reader of our output went away; nothing is left to report.
    pub broken_pipe: bool,
    /// The server or the network may answer the same request later.
    pub transient: bool,
}

pub type Result<T> = std::result::Result<T, CliError>;

impl CliError {
    pub fn new(exit: Exit, code: &str, message: impl Into<String>) -> Self {
        Self {
            exit,
            code: Some(code.to_owned()),
            message: message.into(),
            http_status: None,
            details: Box::default(),
            hints: Vec::new(),
            broken_pipe: false,
            transient: false,
        }
    }

    pub fn usage(message: impl Into<String>) -> Self {
        Self::new(Exit::Usage, code::USAGE, message)
    }

    pub fn failure(code: &str, message: impl Into<String>) -> Self {
        Self::new(Exit::Failure, code, message)
    }

    #[must_use]
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hints.push(hint.into());
        self
    }

    pub fn has_code(&self, code: &str) -> bool {
        self.code.as_deref() == Some(code)
    }

    /// The `--json` form, `{"error":{"code","message","http_status"}}`, plus
    /// `details` when the API sent more than that.
    pub fn to_json(&self) -> Value {
        let mut error = json!({
            "code": self.code,
            "message": self.message,
            "http_status": self.http_status,
        });
        if !self.details.is_empty() {
            error["details"] = Value::Object((*self.details).clone());
        }
        json!({ "error": error })
    }
}

impl From<std::io::Error> for CliError {
    fn from(error: std::io::Error) -> Self {
        let broken_pipe = error.kind() == std::io::ErrorKind::BrokenPipe;
        let mut converted = Self::failure("IO", format!("Gagal membaca atau menulis: {error}"));
        converted.broken_pipe = broken_pipe;
        converted
    }
}
