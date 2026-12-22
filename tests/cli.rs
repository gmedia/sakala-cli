//! Every command, in-process, against the contract-checking mock server.

#![recursion_limit = "256"]

mod support;

#[path = "cli/account.rs"]
mod account;
#[path = "cli/deployments.rs"]
mod deployments;
#[path = "cli/http.rs"]
mod http;
#[path = "cli/logs.rs"]
mod logs;
#[path = "cli/projects.rs"]
mod projects;
#[path = "cli/usage.rs"]
mod usage;
#[path = "cli/variables.rs"]
mod variables;
