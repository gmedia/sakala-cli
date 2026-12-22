use std::io::{self, IsTerminal, Write};
use std::process::ExitCode;

use anstream::{AutoStream, ColorChoice};
use jiff::tz::TimeZone;
use sakala_cli::clock::SystemClock;
use sakala_cli::{Host, config, run};

fn main() -> ExitCode {
    // `AutoStream::choice` knows NO_COLOR, CLICOLOR, TERM, and whether this is a
    // terminal; the stream itself turns colors on in the Windows console.
    let color_out = AutoStream::choice(&io::stdout()) != ColorChoice::Never;
    let color_err = AutoStream::choice(&io::stderr()) != ColorChoice::Never;
    let mut stdout: Box<dyn Write> = if color_out {
        Box::new(AutoStream::always(io::stdout()))
    } else {
        Box::new(io::stdout())
    };
    let mut stderr: Box<dyn Write> = if color_err {
        Box::new(AutoStream::always(io::stderr()))
    } else {
        Box::new(io::stderr())
    };

    let host = Host {
        // Names and values that are not Unicode cannot be ours.
        env: std::env::vars_os()
            .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
            .collect(),
        stdin: &mut io::stdin().lock(),
        stdin_is_terminal: io::stdin().is_terminal(),
        stdout: &mut *stdout,
        stdout_is_terminal: io::stdout().is_terminal(),
        stderr: &mut *stderr,
        color_out,
        color_err,
        clock: &SystemClock,
        time_zone: TimeZone::system(),
        read_secret: &mut rpassword::read_password,
        config_dir: config::default_dir(),
    };
    ExitCode::from(run(std::env::args_os().collect(), host))
}
