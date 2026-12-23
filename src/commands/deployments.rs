//! `deploy`, `redeploy`, `deployments`, and `rollback`.

use serde_json::Value;
use uuid::Uuid;

use super::logs::failure_log_command;
use super::projects::{parse_uuid, resolve, short_commit};
use crate::api::Client;
use crate::api::models::{Deployment, DeploymentEvent, LogLine, Project, view};
use crate::app::{App, env};
use crate::cli::{DeployArgs, DeploymentsArgs, RedeployArgs, RollbackArgs};
use crate::error::{CliError, Exit, Result, code};
use crate::follow::{
    self, DEPLOY_INTERVAL, DeploymentFollow, LogAccess, PATIENCE_MINUTES, Progress,
};
use crate::labels::{self, EventText};
use crate::output::{Tone, Ui};
use crate::text;

/// Keep a row of `deployments` within 100 columns.
const MESSAGE_WIDTH: usize = 30;
const TRIGGER_WIDTH: usize = 24;

/// The one field `--json` adds to the API's deployment, when it failed: the last
/// log lines of its app, or null when they could not be read.
const APP_OUTPUT: &str = "app_output";

/// One key per command run: a retry sends the same key, a new command a new one.
fn new_idempotency_key() -> String {
    Uuid::new_v4().to_string()
}

pub fn deploy(app: &mut App<'_>, args: &DeployArgs) -> Result<()> {
    let reference = app.project_reference(args.project.project.as_deref())?;
    let client = app.connect()?;
    let id = resolve(&client, &reference)?;
    let project: Project = view(&client.project(&id)?)?;
    let created = client.deploy(
        &id,
        &project.branch,
        args.commit.as_deref(),
        args.force_build,
        &new_idempotency_key(),
    )?;
    finish(app, &client, &project, &created, args.follow.no_follow)
}

pub fn redeploy(app: &mut App<'_>, args: &RedeployArgs) -> Result<()> {
    let reference = app.project_reference(args.project.project.as_deref())?;
    let client = app.connect()?;
    let id = resolve(&client, &reference)?;
    let project: Project = view(&client.project(&id)?)?;
    let live = active_deployment(&client, &id, &project)?;
    let commit = live.commit_sha.ok_or_else(|| {
        CliError::failure(
            code::NO_ACTIVE_DEPLOYMENT,
            format!(
                "Deployment #{} tidak mencatat commit, jadi tidak bisa dideploy ulang.",
                live.sequence
            ),
        )
        .hint(format!("Pakai `sakala deploy {reference}`."))
    })?;
    let created = client.deploy(
        &id,
        &project.branch,
        Some(&commit),
        args.force_build,
        &new_idempotency_key(),
    )?;
    finish(app, &client, &project, &created, args.follow.no_follow)
}

fn active_deployment(client: &Client<'_>, id: &str, project: &Project) -> Result<Deployment> {
    let active = project.active_deployment_id.as_deref().ok_or_else(|| {
        CliError::failure(
            code::NO_ACTIVE_DEPLOYMENT,
            "Project ini belum punya deployment yang berjalan.",
        )
        .hint("Mulai dengan `sakala deploy`.")
    })?;
    view(&client.deployment(id, active)?)
}

pub fn list(app: &mut App<'_>, args: &DeploymentsArgs) -> Result<()> {
    let reference = app.project_reference(args.project.project.as_deref())?;
    let client = app.connect()?;
    let id = resolve(&client, &reference)?;
    let limit = usize::from(args.limit);
    let mut found = Vec::new();
    client.each_deployment(&id, |deployment| {
        found.push(deployment);
        Ok(found.len() < limit)
    })?;
    if app.ui.json {
        return app.ui.json(&found.into());
    }
    if found.is_empty() {
        return app.ui.note(Tone::Plain, "Belum ada deployment.");
    }
    let mut rows = Vec::new();
    for deployment in &found {
        let deployment: Deployment = view(deployment)?;
        // Only a deployment that succeeded can be the active one.
        let status = if deployment.is_active {
            "aktif"
        } else {
            labels::deployment_status(&deployment.status)
        };
        let created_at = deployment
            .created_at
            .as_deref()
            .map_or_else(|| "-".to_owned(), |at| app.local_time(at));
        let by = deployment.triggered_by.name.as_deref().unwrap_or("Sakala");
        rows.push(vec![
            format!("#{}", deployment.sequence),
            status.to_owned(),
            short_commit(deployment.commit_sha.as_deref()),
            text::cell(
                deployment.commit_message.as_deref().unwrap_or_default(),
                MESSAGE_WIDTH,
            ),
            text::cell(
                &format!("{}, {by}", describe_trigger(&deployment)),
                TRIGGER_WIDTH,
            ),
            created_at,
        ]);
    }
    app.ui.table(
        &["NOMOR", "STATUS", "COMMIT", "PESAN", "PEMICU", "DIBUAT"],
        &rows,
    )?;
    // An older failure was already dealt with.
    let newest: Deployment = view(&found[0])?;
    if newest.has_failed() {
        app.ui.note(
            Tone::Warning,
            &format!(
                "Sebab deployment #{} gagal ada di log-nya: {}.",
                newest.sequence,
                failure_log_command(&reference, newest.sequence)
            ),
        )?;
    }
    Ok(())
}

fn describe_trigger(deployment: &Deployment) -> String {
    match &deployment.rollback {
        Some(rollback) => rollback.target_sequence.map_or_else(
            || "rollback".to_owned(),
            |sequence| format!("rollback ke #{sequence}"),
        ),
        None => labels::trigger(&deployment.trigger).to_owned(),
    }
}

/// `12` or `#12`.
fn parse_sequence(raw: &str) -> Option<i64> {
    raw.strip_prefix('#')
        .unwrap_or(raw)
        .parse()
        .ok()
        .filter(|sequence| *sequence > 0)
}

/// A deployment by its number (`12`, `#12`) or its ID.
pub fn find_deployment(client: &Client<'_>, project: &str, reference: &str) -> Result<Value> {
    let not_found = |name: &str| {
        CliError::new(
            Exit::NotFound,
            code::DEPLOYMENT_NOT_FOUND,
            format!("Deployment {name} tidak ditemukan."),
        )
        .hint("Lihat riwayatnya dengan `sakala deployments`.")
    };
    if let Some(id) = parse_uuid(reference) {
        return client.deployment(project, &id).map_err(|error| {
            if error.exit == Exit::NotFound && error.code.is_none() {
                not_found(&format!("`{id}`"))
            } else {
                error
            }
        });
    }
    let sequence = parse_sequence(reference).ok_or_else(|| {
        CliError::usage(format!(
            "`{reference}` bukan nomor atau ID deployment. Contoh: 12"
        ))
    })?;
    client
        .deployment_by_sequence(project, sequence)?
        .ok_or_else(|| not_found(&format!("#{sequence}")))
}

pub fn rollback(app: &mut App<'_>, args: &RollbackArgs) -> Result<()> {
    let (project, deployment) = rollback_arguments(app, args);
    let reference = app.project_reference(project)?;
    let client = app.connect()?;
    let id = resolve(&client, &reference)?;
    let project: Project = view(&client.project(&id)?)?;
    let target = match deployment {
        Some(deployment) => view(&find_deployment(&client, &id, deployment)?)?,
        None => previous_deployment(&client, &id, &project)?,
    };

    if !args.yes {
        let pauses = project.auto_deploy && project.auto_deploy_pause.is_none();
        let question = format!(
            "Rollback {} ke deployment #{} (commit {} {}, dibuat {})?{} [y/T]",
            project.name,
            target.sequence,
            short_commit(target.commit_sha.as_deref()),
            target.commit_message.as_deref().unwrap_or_default(),
            target
                .created_at
                .as_deref()
                .map_or_else(|| "-".to_owned(), |at| app.local_time(at)),
            if pauses {
                " Auto-deploy akan dijeda."
            } else {
                ""
            },
        );
        confirm(app, &question)?;
    }
    let created = client.rollback(&id, &target.id, &new_idempotency_key())?;
    finish(app, &client, &project, &created, args.follow.no_follow)
}

/// `[PROJECT] [DEPLOYMENT]`. With `SAKALA_PROJECT` set, a single number or ID is
/// the deployment.
fn rollback_arguments<'b>(
    app: &App<'_>,
    args: &'b RollbackArgs,
) -> (Option<&'b str>, Option<&'b str>) {
    let project = args.project.project.as_deref();
    let deployment = args.deployment.as_deref();
    let names_deployment = |raw: &str| parse_sequence(raw).is_some() || parse_uuid(raw).is_some();
    if deployment.is_none()
        && app.env(env::PROJECT).is_some()
        && project.is_some_and(names_deployment)
    {
        return (None, project);
    }
    (project, deployment)
}

fn confirm(app: &mut App<'_>, question: &str) -> Result<()> {
    if !app.stdin_is_terminal {
        return Err(CliError::usage(
            "Rollback butuh konfirmasi. Tambahkan --yes bila dijalankan tanpa terminal.",
        ));
    }
    app.ui.ask(question)?;
    let mut answer = String::new();
    app.stdin.read_line(&mut answer)?;
    if matches!(
        answer.trim().to_lowercase().as_str(),
        "y" | "ya" | "yes" | "iya"
    ) {
        Ok(())
    } else {
        Err(CliError::new(
            Exit::Usage,
            code::CANCELLED,
            "Rollback dibatalkan, tidak ada yang berubah.",
        ))
    }
}

/// The newest deployment that can be rolled back to and is older than the
/// version that runs now.
///
/// A rollback is itself a deployment, and can be the target of another one. The
/// version that runs is found by following them back to the deployment that was
/// built; otherwise a second rollback could return to the version the first one
/// left.
fn previous_deployment(client: &Client<'_>, id: &str, project: &Project) -> Result<Deployment> {
    let no_target = |message: &str| {
        CliError::failure(code::NO_ROLLBACK_TARGET, message)
            .hint("Pilih tujuannya sendiri: `sakala rollback PROJECT NOMOR`.")
    };
    let mut running = active_deployment(client, id, project)?;
    while let Some(rollback) = &running.rollback {
        let source = rollback.target_deployment_id.as_deref().ok_or_else(|| {
            no_target(
                "Asal versi yang sedang berjalan sudah dihapus, jadi tujuannya tidak bisa ditebak.",
            )
        })?;
        let source: Deployment = view(&client.deployment(id, source)?)?;
        // A rollback always goes to an older deployment; this also ends the loop.
        if source.sequence >= running.sequence {
            return Err(no_target(
                "Riwayat rollback project ini tidak bisa diikuti.",
            ));
        }
        running = source;
    }
    let mut target = None;
    client.each_deployment(id, |deployment| {
        let deployment: Deployment = view(&deployment)?;
        let found = deployment.rollback_target.is_some() && deployment.sequence < running.sequence;
        if found {
            target = Some(deployment);
        }
        Ok(!found)
    })?;
    target.ok_or_else(|| no_target("Tidak ada deployment sebelumnya yang bisa dituju."))
}

/// Reports a deployment that was just created, and unless told otherwise waits
/// for its result.
fn finish(
    app: &mut App<'_>,
    client: &Client<'_>,
    project: &Project,
    created: &Value,
    no_follow: bool,
) -> Result<()> {
    let deployment: Deployment = view(created)?;
    if no_follow {
        if app.ui.json {
            return app.ui.json(created);
        }
        return app.ui.line(
            Tone::Plain,
            &format!(
                "Deployment #{} dibuat ({}).",
                deployment.sequence, deployment.id
            ),
        );
    }
    app.ui.note(
        Tone::Dim,
        &format!(
            "Deployment #{} dibuat. Ctrl+C berhenti mengikuti; deployment tetap berjalan.",
            deployment.sequence
        ),
    )?;

    // With --json or --quiet only the result is printed, so only it is read.
    let show_progress = !app.ui.json && !app.ui.quiet;
    let mut printer = ProgressPrinter::default();
    let ui = &mut app.ui;
    let last = DeploymentFollow {
        project: &project.id,
        deployment: &deployment.id,
        process: None,
        // An app that does not start says why in its own output.
        build_only: false,
        events: show_progress,
        logs: if show_progress {
            LogAccess::Optional
        } else {
            LogAccess::None
        },
        interval: DEPLOY_INTERVAL,
    }
    .run(client, &mut |progress| {
        if show_progress {
            printer.print(ui, &progress)
        } else {
            Ok(())
        }
    })
    .map_err(|error| interrupted(error, &deployment))?;
    report_result(app, client, project, &last)
}

/// The deployment goes on without us. A script needs to know that it exists, or
/// it would deploy again.
fn interrupted(mut error: CliError, deployment: &Deployment) -> CliError {
    if error.broken_pipe {
        return error;
    }
    if error.transient {
        error.code = Some(code::FOLLOW_INTERRUPTED.to_owned());
    }
    error
        .details
        .insert("deployment_id".to_owned(), deployment.id.clone().into());
    error
        .details
        .insert("deployment_sequence".to_owned(), deployment.sequence.into());
    error.hint(format!(
        "Deployment #{} tetap berjalan di server. Cek hasilnya dengan `sakala status`.",
        deployment.sequence
    ))
}

pub fn note_reconnecting(ui: &mut Ui<'_>) -> Result<()> {
    ui.note(
        Tone::Warning,
        &format!(
            "Server belum menjawab. Dicoba terus sampai {PATIENCE_MINUTES} menit; \
             Ctrl+C untuk berhenti."
        ),
    )
}

fn report_result(
    app: &mut App<'_>,
    client: &Client<'_>,
    project: &Project,
    last: &Value,
) -> Result<()> {
    let deployment: Deployment = view(last)?;
    if app.ui.json {
        let mut printed = last.clone();
        if deployment.has_failed() {
            // Whatever goes wrong here must not hide the result.
            printed[APP_OUTPUT] =
                follow::failed_app_output(client, &project.id, &deployment.id, None).map_or(
                    Value::Null,
                    |mut lines| {
                        // About a worker, the agent's own remarks come along.
                        lines.retain(follow::is_app_line);
                        lines.into()
                    },
                );
        }
        app.ui.json(&printed)?;
    }
    let number = deployment.sequence;
    match deployment.status.as_str() {
        Deployment::SUCCEEDED => {
            if app.ui.json {
                return Ok(());
            }
            app.ui
                .line(Tone::Good, &format!("Deployment #{number} berhasil."))?;
            app.ui
                .line(Tone::Plain, &format!("Alamat: {}", project.public_url))
        }
        Deployment::CANCELLED => Err(CliError::failure(
            code::DEPLOYMENT_CANCELLED,
            format!("Deployment #{number} dibatalkan."),
        )),
        _ => {
            let project = project.slug.as_deref().unwrap_or(&project.id);
            Err(failure_of(&deployment).hint(format!(
                "Baca log-nya dengan {} (butuh token dengan izin logs:read).",
                failure_log_command(project, number)
            )))
        }
    }
}

fn failure_of(deployment: &Deployment) -> CliError {
    let number = deployment.sequence;
    let Some(failure) = &deployment.failure else {
        return CliError::failure(
            code::DEPLOYMENT_FAILED,
            format!("Deployment #{number} gagal."),
        );
    };
    let mut error = CliError::failure(
        code::DEPLOYMENT_FAILED,
        format!("Deployment #{number}: {}", failure.summary),
    );
    if let Some(detail) = &failure.detail {
        error = error.hint(detail);
    }
    error.hint(&failure.recovery_hint)
}

/// Prints a status only when it changed, and events and log lines as they come.
#[derive(Default)]
struct ProgressPrinter {
    last_status: String,
}

impl ProgressPrinter {
    fn print(&mut self, ui: &mut Ui<'_>, progress: &Progress<'_>) -> Result<()> {
        match progress {
            Progress::Status(deployment) => self.status(ui, deployment),
            Progress::Event(event) => {
                let event: DeploymentEvent = view(event)?;
                let kind = event.kind.as_deref().unwrap_or_default();
                let message = match labels::event(kind) {
                    EventText::Covered => return Ok(()),
                    EventText::Known(text) => match event
                        .metadata
                        .as_ref()
                        .and_then(|metadata| metadata["reason"].as_str())
                    {
                        Some(reason) => format!("{} ({reason}).", text.trim_end_matches('.')),
                        None => text.to_owned(),
                    },
                    EventText::Unknown => event.message,
                };
                let tone = match event.level.as_str() {
                    "error" => Tone::Bad,
                    "warning" => Tone::Warning,
                    _ => Tone::Dim,
                };
                ui.line(tone, &format!("  * {message}"))
            }
            Progress::Log(line) => {
                let line: LogLine = view(line)?;
                if line.process.is_none() && labels::is_status_sentence(&line.message) {
                    return Ok(());
                }
                ui.line(Tone::Plain, &format!("  | {}", line.message))
            }
            Progress::Incomplete => ui.note(
                Tone::Warning,
                "Baris log terakhir belum bisa dibaca. Coba lagi dengan `sakala logs --build`.",
            ),
            Progress::Reconnecting => note_reconnecting(ui),
            Progress::LogsUnavailable => ui.note(
                Tone::Warning,
                "Token ini tidak punya izin membaca log (logs:read); hanya tahapannya yang tampil.",
            ),
        }
    }

    fn status(&mut self, ui: &mut Ui<'_>, deployment: &Deployment) -> Result<()> {
        let mut status = labels::deployment_status(&deployment.status).to_owned();
        if let Some(state) = &deployment.queue_state {
            status = format!("{status}, {}", labels::queue_state(state));
            if let Some(position) = deployment.queue_position {
                status = format!("{status} (kira-kira urutan ke-{position})");
            }
        }
        // The final status is the command's last line.
        if status == self.last_status || deployment.is_finished() {
            return Ok(());
        }
        ui.line(Tone::Heading, &format!("==> {status}"))?;
        self.last_status = status;
        Ok(())
    }
}
