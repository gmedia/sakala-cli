//! The parts of API objects that people get to read.
//!
//! `--json` prints the API's own JSON, so these only need what the human output
//! shows. Enums stay strings: `v1` may add values, and an unknown one is shown
//! as it came.

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::error::{CliError, Result, code};

pub fn view<T: DeserializeOwned>(value: &Value) -> Result<T> {
    T::deserialize(value).map_err(|error| {
        CliError::failure(
            code::UNEXPECTED_RESPONSE,
            format!("Jawaban API tidak lengkap: {error}"),
        )
    })
}

#[derive(Debug, Deserialize)]
pub struct CurrentToken {
    pub name: String,
    pub scopes: Vec<String>,
    #[serde(default)]
    pub inactive_scopes: Vec<String>,
    pub workspace: TokenWorkspace,
    pub user: TokenUser,
    #[serde(default)]
    pub created_at: Option<String>,
    pub expires_at: String,
}

#[derive(Debug, Deserialize)]
pub struct TokenWorkspace {
    pub id: String,
    pub name: String,
    pub role: String,
}

#[derive(Debug, Deserialize)]
pub struct TokenUser {
    pub username: String,
    pub name: String,
}

/// A project as in the list and in the detail.
#[derive(Debug, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    /// Missing in the list of an older API.
    pub slug: Option<String>,
    pub branch: String,
    pub public_url: String,
    pub runtime_status: String,
    pub repository_full_name: Option<String>,
    pub suspension: Option<Suspension>,
    pub latest_deployment: Option<LatestDeployment>,
    #[serde(default)]
    pub active_deployment_id: Option<String>,
    #[serde(default)]
    pub redeploy_required: bool,
    #[serde(default)]
    pub auto_deploy: bool,
    #[serde(default)]
    pub auto_deploy_pause: Option<Value>,
    pub last_deployed_at: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct Suspension {
    pub reason: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct LatestDeployment {
    pub id: String,
    pub sequence: i64,
    pub status: String,
    pub commit_sha: Option<String>,
    pub commit_message: Option<String>,
}

impl LatestDeployment {
    pub fn has_failed(&self) -> bool {
        self.status == Deployment::FAILED
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Deployment {
    pub id: String,
    pub sequence: i64,
    pub status: String,
    pub trigger: String,
    pub triggered_by: Actor,
    pub rollback: Option<Rollback>,
    pub rollback_target: Option<Value>,
    pub commit_sha: Option<String>,
    pub commit_message: Option<String>,
    pub is_active: bool,
    pub queue_state: Option<String>,
    pub queue_position: Option<i64>,
    pub finished_at: Option<String>,
    pub cancelled_at: Option<String>,
    pub failure: Option<Failure>,
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Actor {
    pub name: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Rollback {
    pub target_deployment_id: Option<String>,
    pub target_sequence: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Failure {
    pub summary: String,
    pub recovery_hint: String,
    pub detail: Option<String>,
}

impl Deployment {
    pub const SUCCEEDED: &'static str = "succeeded";
    pub const FAILED: &'static str = "failed";
    pub const CANCELLED: &'static str = "cancelled";

    pub fn has_failed(&self) -> bool {
        self.status == Self::FAILED
    }

    /// Also true for a final status this version does not know, which the API
    /// marks with a finish time.
    pub fn is_finished(&self) -> bool {
        matches!(
            self.status.as_str(),
            Self::SUCCEEDED | Self::FAILED | Self::CANCELLED
        ) || self.finished_at.is_some()
            || self.cancelled_at.is_some()
    }
}

#[derive(Debug, Deserialize)]
pub struct DeploymentEvent {
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub level: String,
    pub message: String,
    pub metadata: Option<Value>,
}

/// A build log line or a runtime log line.
#[derive(Debug, Deserialize)]
pub struct LogLine {
    pub stream: String,
    pub process: Option<String>,
    pub message: String,
    pub recorded_at: String,
}

#[derive(Debug, Deserialize)]
pub struct Variable {
    pub id: i64,
    pub key: String,
    pub is_secret: bool,
    #[serde(default)]
    pub value: Option<String>,
    pub created_at: String,
    #[serde(default)]
    pub redeploy_required: bool,
}

#[derive(Debug, Deserialize)]
pub struct Uptime {
    pub status: String,
    pub not_monitored_reason: Option<String>,
    pub downtime_seconds_7d: i64,
}
