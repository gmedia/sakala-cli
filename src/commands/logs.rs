//! `logs`: the running app's output, or a deployment's with `--build`.

use jiff::{Span, SpanRelativeTo, Timestamp};
use serde_json::Value;

use super::deployments::{find_deployment, note_reconnecting};
use super::projects::resolve;
use crate::api::endpoints::LOG_LINES_PER_PAGE;
use crate::api::models::{Deployment, LogLine, Project, view};
use crate::app::App;
use crate::cli::LogsArgs;
use crate::error::{CliError, Exit, Result, code};
use crate::follow::{
    self, DeploymentFollow, LOG_INTERVAL, LogAccess, Outage, Patience, Progress, RUNTIME_INTERVAL,
    RuntimeFollow,
};
use crate::output::Tone;

/// The API's name for lines that carry no process.
const WEB_PROCESS: &str = "web";
const DEFAULT_RUNTIME_LINES: u16 = 100;
const DEFAULT_BUILD_LINES: u16 = 1000;

/// The command that shows why a deployment failed, also when its app crashed at
/// startup and the server has the runtime log search turned off.
pub fn failure_log_command(project: &str, sequence: i64) -> String {
    format!("`sakala logs {project} --build --deployment {sequence}`")
}

/// `30m`, `1h`, `2d` before now, or an ISO 8601 time.
fn parse_since(raw: &str, now: Timestamp) -> Result<Timestamp> {
    if let Ok(time) = raw.parse::<Timestamp>() {
        return Ok(time);
    }
    raw.parse::<Span>()
        .and_then(|span| span.to_duration(SpanRelativeTo::days_are_24_hours()))
        .ok()
        .filter(|duration| duration.is_positive())
        .and_then(|duration| now.checked_sub(duration).ok())
        .ok_or_else(|| {
            CliError::usage(format!("`{raw}` bukan waktu yang dikenal."))
                .hint("Contoh: --since 30m, --since 2d, atau --since 2026-12-22T03:00:00Z.")
        })
}

fn print(app: &mut App<'_>, line: &Value, with_time: bool, ndjson: bool) -> Result<()> {
    if ndjson {
        return app.ui.ndjson(line);
    }
    let line: LogLine = view(line)?;
    let tone = if line.stream == "stderr" {
        Tone::Bad
    } else {
        Tone::Plain
    };
    let process = line
        .process
        .map(|process| format!("[{process}] "))
        .unwrap_or_default();
    let time = if with_time {
        format!("{}  ", app.log_time(&line.recorded_at))
    } else {
        String::new()
    };
    app.ui
        .line(tone, &format!("{time}{process}{}", line.message))
}

fn print_all(app: &mut App<'_>, lines: Vec<Value>) -> Result<()> {
    if app.ui.json {
        return app.ui.json(&lines.into());
    }
    lines
        .iter()
        .try_for_each(|line| print(app, line, true, false))
}

fn note_older_lines(app: &mut App<'_>, shown: usize) -> Result<()> {
    app.ui.note(
        Tone::Dim,
        &format!("Hanya {shown} baris terbaru yang ditampilkan. Tambah dengan --limit."),
    )
}

pub fn build(app: &mut App<'_>, args: &LogsArgs) -> Result<()> {
    let reference = app.project_reference(args.project.project.as_deref())?;
    if args.follow && args.limit.is_some() {
        return Err(CliError::usage(
            "--limit tidak bisa dipakai bersama --build --follow, yang selalu mulai dari awal.",
        ));
    }
    let client = app.connect()?;
    let project = resolve(&client, &reference)?;
    let (deployment, has_failed) = match &args.deployment {
        Some(deployment) => {
            let deployment: Deployment = view(&find_deployment(&client, &project, deployment)?)?;
            (deployment.id.clone(), deployment.has_failed())
        }
        None => {
            let detail: Project = view(&client.project(&project)?)?;
            detail
                .latest_deployment
                .map(|latest| (latest.id.clone(), latest.has_failed()))
                .ok_or_else(|| {
                    CliError::new(
                        Exit::NotFound,
                        code::DEPLOYMENT_NOT_FOUND,
                        "Project ini belum pernah dideploy.",
                    )
                })?
        }
    };
    let process = args.process.as_deref();
    // The build has no process of its own; asked for by name, a worker or a job
    // is what the user wants to read.
    let build_only = process.is_none_or(|process| process == WEB_PROCESS);

    if args.follow {
        let ndjson = app.ui.json;
        let last = DeploymentFollow {
            project: &project,
            deployment: &deployment,
            process,
            build_only,
            events: false,
            logs: LogAccess::Required,
            interval: LOG_INTERVAL,
        }
        .run(&client, &mut |progress| match progress {
            Progress::Log(line) => print(app, line, true, ndjson),
            Progress::Reconnecting => note_reconnecting(&mut app.ui),
            _ => Ok(()),
        })?;
        if build_only && view::<Deployment>(&last)?.has_failed() {
            let output = follow::failed_app_output(&client, &project, &deployment, process)?;
            if !output.is_empty() {
                app.ui.note(
                    Tone::Heading,
                    "Output terakhir aplikasi sebelum deployment gagal:",
                )?;
            }
            for line in &output {
                print(app, line, true, ndjson)?;
            }
        }
        return Ok(());
    }

    let limit = usize::from(args.limit.unwrap_or(DEFAULT_BUILD_LINES));
    // On an older API the build can be far behind the lines of the app.
    let per_page = if build_only {
        LOG_LINES_PER_PAGE
    } else {
        limit.min(LOG_LINES_PER_PAGE)
    };
    let (mut lines, mut more, _) = follow::newest(
        limit,
        per_page,
        |line| !build_only || follow::is_build_line(line),
        |per_page, cursor| {
            let filter = follow::deployment_log_filter("desc", per_page, process, build_only);
            client.deployment_logs(&project, &deployment, filter, cursor)
        },
    )?;
    if build_only && has_failed {
        lines.extend(follow::failed_app_output(
            &client,
            &project,
            &deployment,
            process,
        )?);
        lines.sort_by_key(|line| line["sequence"].as_i64());
        let surplus = lines.len().saturating_sub(limit);
        lines.drain(..surplus);
        more |= surplus > 0;
    }
    if more {
        note_older_lines(app, lines.len())?;
    }
    if lines.is_empty() {
        app.ui.note(Tone::Plain, "Belum ada baris log.")?;
    }
    print_all(app, lines)
}

pub fn runtime(app: &mut App<'_>, args: &LogsArgs) -> Result<()> {
    let reference = app.project_reference(args.project.project.as_deref())?;
    let since = args
        .since
        .as_deref()
        .map(|raw| parse_since(raw, app.clock.now()))
        .transpose()?;
    let client = app.connect()?;
    let project = resolve(&client, &reference)?;

    let mut filter = Vec::new();
    let mut build_log_command = format!("`sakala logs {reference} --build`");
    if let Some(deployment) = &args.deployment {
        let deployment: Deployment = view(&find_deployment(&client, &project, deployment)?)?;
        build_log_command = failure_log_command(&reference, deployment.sequence);
        filter.push(("deployment_id", deployment.id));
    }
    if let Some(search) = &args.search {
        filter.push(("q", search.clone()));
    }
    if let Some(process) = &args.process {
        filter.push(("process", process.clone()));
    }
    if let Some(stream) = args.stream {
        filter.push(("stream", stream.as_str().to_owned()));
    }
    let search = |since: Option<String>, per_page: usize, cursor: Option<&str>| {
        let mut query = filter.clone();
        query.push(("per_page", per_page.to_string()));
        query.extend(since.map(|since| ("since", since)));
        client
            .runtime_logs(&project, query, cursor)
            .map_err(|error| explain(error, &build_log_command))
    };

    let limit = usize::from(args.limit.unwrap_or(DEFAULT_RUNTIME_LINES));
    let (lines, more, meta) = follow::newest(
        limit,
        limit.min(LOG_LINES_PER_PAGE),
        |_| true,
        |per_page, cursor| search(since.map(|since| since.to_string()), per_page, cursor),
    )?;
    if more {
        note_older_lines(app, lines.len())?;
    }
    if !args.follow {
        if lines.is_empty() {
            app.ui
                .note(Tone::Plain, "Tidak ada baris log di rentang waktu ini.")?;
        }
        return print_all(app, lines);
    }

    let ndjson = app.ui.json;
    let mut runtime = RuntimeFollow::start(&lines, &meta, app.clock.now());
    for line in &lines {
        print(app, line, true, ndjson)?;
    }
    let mut patience = Patience::default();
    loop {
        app.clock.sleep(RUNTIME_INTERVAL);
        let polled = runtime.poll(|since, cursor| search(Some(since), LOG_LINES_PER_PAGE, cursor));
        let batch = match polled {
            Ok(batch) => batch,
            Err(error) => {
                if let Outage::Started = patience.endure(error, app.clock.now())? {
                    note_reconnecting(&mut app.ui)?;
                }
                continue;
            }
        };
        patience.recovered();
        if batch.skipped {
            app.ui.warn(
                "Log masuk lebih cepat daripada yang bisa diikuti; sebagian baris dilewati.",
            )?;
        }
        for line in &batch.lines {
            print(app, line, true, ndjson)?;
        }
    }
}

fn explain(error: CliError, build_log_command: &str) -> CliError {
    // With the project there, what is missing is the feature.
    if error.exit == Exit::NotFound && !error.has_code(code::PROJECT_NOT_FOUND) {
        let mut disabled = CliError::new(
            Exit::NotFound,
            code::RUNTIME_LOGS_DISABLED,
            "Pencarian log aplikasi belum dinyalakan di server ini.",
        )
        .hint(format!(
            "Log build tetap bisa dibaca dengan {build_log_command}. Bila deployment-nya gagal, \
             output terakhir aplikasi ikut tampil di sana."
        ));
        disabled.http_status = error.http_status;
        return disabled;
    }
    if error.has_code(code::LOG_SEARCH_TOO_BROAD)
        && let Some(hours) = error.details.get("suggested_window_hours")
    {
        let hint = format!("Persempit rentangnya, misalnya --since {hours}h.");
        return error.hint(hint);
    }
    error
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn since_accepts_durations_and_times() {
        let now: Timestamp = "2026-12-22T03:00:00Z".parse().unwrap();
        for (raw, expected) in [
            ("30m", "2026-12-22T02:30:00Z"),
            ("1h", "2026-12-22T02:00:00Z"),
            ("1h30m", "2026-12-22T01:30:00Z"),
            ("2d", "2026-12-20T03:00:00Z"),
            ("1w", "2026-12-15T03:00:00Z"),
            ("2026-12-21T10:00:00+07:00", "2026-12-21T03:00:00Z"),
        ] {
            assert_eq!(
                parse_since(raw, now).unwrap().to_string(),
                expected,
                "{raw}"
            );
        }
        for raw in ["", "kemarin", "-1h", "0h", "5", "99999999999y"] {
            assert_eq!(
                parse_since(raw, now).unwrap_err().exit,
                Exit::Usage,
                "{raw}"
            );
        }
    }
}
