//! One module per group of commands.

mod account;
mod deployments;
mod logs;
mod projects;
mod variables;

use clap_complete::generate;
use serde_json::json;

use crate::app::App;
use crate::cli::{self, Commands, EnvCommands};
use crate::error::Result;
use crate::output::Tone;

pub fn run(app: &mut App<'_>, command: Commands) -> Result<()> {
    match command {
        Commands::Login(args) => account::login(app, &args),
        Commands::Logout(args) => account::logout(app, &args),
        Commands::Whoami => account::whoami(app),
        Commands::Projects => projects::list(app),
        Commands::Status(args) => projects::status(app, &args),
        Commands::Deploy(args) => deployments::deploy(app, &args),
        Commands::Redeploy(args) => deployments::redeploy(app, &args),
        Commands::Deployments(args) => deployments::list(app, &args),
        Commands::Rollback(args) => deployments::rollback(app, &args),
        Commands::Logs(args) if args.build => logs::build(app, &args),
        Commands::Logs(args) => logs::runtime(app, &args),
        Commands::Env(EnvCommands::List(args)) => variables::list(app, &args),
        Commands::Env(EnvCommands::Get(args)) => variables::get(app, &args),
        Commands::Env(EnvCommands::Set(args)) => variables::set(app, &args),
        Commands::Env(EnvCommands::Unset(args)) => variables::unset(app, &args),
        Commands::Version => version(app),
        Commands::Completion(args) => completion(app, args.shell),
    }
}

fn version(app: &mut App<'_>) -> Result<()> {
    let version = env!("CARGO_PKG_VERSION");
    if app.ui.json {
        return app.ui.json(&json!({ "version": version }));
    }
    app.ui
        .line(Tone::Plain, &format!("{} {version}", cli::BINARY))
}

/// Rendered to memory first: `generate` panics when its writer fails, for
/// example because the reader of a pipe went away.
fn completion(app: &mut App<'_>, shell: clap_complete::Shell) -> Result<()> {
    let mut script = Vec::new();
    generate(shell, &mut cli::command(), cli::BINARY, &mut script);
    Ok(app.ui.out.write_all(&script)?)
}
