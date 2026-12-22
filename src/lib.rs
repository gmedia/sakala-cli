//! Sakala CLI, as a library so tests can run every command in-process.
//!
//! [`run`] takes the arguments and a [`Host`] (environment, streams, clock) and
//! returns the exit code; `main.rs` only fills in the real ones.

pub mod api;
pub mod app;
pub mod cli;
pub mod clock;
mod commands;
pub mod config;
pub mod error;
mod follow;
mod labels;
mod output;
pub mod text;
pub mod token;

use std::ffi::OsString;

use clap::FromArgMatches;
use clap::error::ErrorKind;

use app::App;
pub use app::Host;
use cli::{Cli, GlobalArgs};
use error::{CliError, Exit};

pub fn run(args: Vec<OsString>, host: Host<'_>) -> u8 {
    // Known before parsing, so a usage error has the format that was asked for.
    let json = args.iter().any(|arg| arg == "--json");
    let parsed = cli::command()
        .try_get_matches_from(args)
        .and_then(|matches| Cli::from_arg_matches(&matches));
    match parsed {
        Ok(cli) => {
            let mut app = App::new(host, cli.global);
            let result =
                commands::run(&mut app, cli.command).and_then(|()| Ok(app.ui.out.flush()?));
            report(&mut app, result)
        }
        Err(error)
            if matches!(
                error.kind(),
                ErrorKind::DisplayHelp
                    | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand
                    | ErrorKind::DisplayVersion
            ) =>
        {
            let result = write!(host.stdout, "{}", cli::help_text(&error)).map_err(CliError::from);
            let mut app = App::new(host, GlobalArgs::default());
            report(&mut app, result)
        }
        Err(error) => {
            let global = GlobalArgs {
                json,
                ..GlobalArgs::default()
            };
            let mut app = App::new(host, global);
            report(&mut app, Err(cli::usage_error(&error)))
        }
    }
}

fn report(app: &mut App<'_>, result: error::Result<()>) -> u8 {
    let exit = match result {
        Ok(()) => Exit::Ok,
        // `sakala logs | head`: the reader has what it wanted.
        Err(error) if error.broken_pipe => Exit::Ok,
        Err(error) => {
            // Nothing is left to tell anyone when stderr is gone too.
            let _ = app.ui.error(&error);
            error.exit
        }
    };
    exit as u8
}
