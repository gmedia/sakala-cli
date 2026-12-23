//! `projects`, `status`, and finding the project a command is about.

use uuid::Uuid;

use super::logs::failure_log_command;
use crate::api::Client;
use crate::api::endpoints::project_not_found;
use crate::api::models::{LatestDeployment, Project, Uptime, view};
use crate::app::App;
use crate::cli::ProjectArgs;
use crate::error::{CliError, Exit, Result};
use crate::labels;
use crate::output::Tone;

const UUID_TEXT_LENGTH: usize = 36;
const SLUG_MAX_LENGTH: usize = 80;
const SHORT_SHA_LENGTH: usize = 7;
const SECONDS_PER_MINUTE: i64 = 60;

/// The hyphenated form only: 32 bare hexadecimal digits can be a slug.
pub fn parse_uuid(raw: &str) -> Option<String> {
    (raw.len() == UUID_TEXT_LENGTH)
        .then(|| Uuid::try_parse(raw).ok())
        .flatten()
        .map(|id| id.to_string())
}

fn is_slug(raw: &str) -> bool {
    (1..=SLUG_MAX_LENGTH).contains(&raw.len())
        && raw.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// Turns the slug or ID a user typed into an ID.
///
/// Anything else is neither sent nor repeated: in the project's place there may
/// be a `KEY=VALUE` or a pasted token.
pub fn resolve(client: &Client<'_>, reference: &str) -> Result<String> {
    if let Some(id) = parse_uuid(reference) {
        return Ok(id);
    }
    if !is_slug(reference) {
        return Err(
            CliError::usage("Yang ditulis di tempat project bukan slug atau ID project.")
                .hint("Slug hanya berisi huruf, angka, dan `-`. Lihat alamat project di Console."),
        );
    }
    // Slugs are part of a domain name: always lowercase, whatever was typed.
    client
        .project_id_by_slug(&reference.to_ascii_lowercase())?
        .ok_or_else(|| project_not_found(reference))
}

/// The command that brings changed settings and variables to the app. Only a
/// project with something live can be redeployed.
pub fn apply_command(has_live_deployment: bool, reference: &str) -> String {
    let command = if has_live_deployment {
        "redeploy"
    } else {
        "deploy"
    };
    format!("`sakala {command} {reference}`")
}

pub fn short_commit(sha: Option<&str>) -> String {
    sha.map_or_else(
        || "-".to_owned(),
        |sha| sha.chars().take(SHORT_SHA_LENGTH).collect(),
    )
}

pub fn list(app: &mut App<'_>) -> Result<()> {
    let client = app.connect()?;
    let projects = client.projects()?;
    if app.ui.json {
        return app.ui.json(&projects.into());
    }
    if projects.is_empty() {
        return app
            .ui
            .note(Tone::Plain, "Belum ada project di workspace ini.");
    }
    let projects: Vec<Project> = projects.iter().map(view).collect::<Result<_>>()?;
    // An older API leaves the slug out of the list.
    let with_slug = projects.iter().any(|project| project.slug.is_some());
    let mut headers = vec!["NAMA", "STATUS", "ALAMAT", "DEPLOY TERAKHIR", "ID"];
    if with_slug {
        headers.insert(1, "SLUG");
    }
    let mut rows = Vec::new();
    for project in projects {
        let deployed_at = project
            .last_deployed_at
            .as_deref()
            .map_or_else(|| "-".to_owned(), |at| app.local_time(at));
        let mut row = vec![
            project.name,
            labels::runtime_status(&project.runtime_status).to_owned(),
            project.public_url,
            deployed_at,
            project.id,
        ];
        if with_slug {
            row.insert(1, project.slug.unwrap_or_else(|| "-".to_owned()));
        }
        rows.push(row);
    }
    app.ui.table(&headers, &rows)
}

/// `--json` prints the project alone, so it stays the API's own object; uptime
/// is part of the human output only.
pub fn status(app: &mut App<'_>, args: &ProjectArgs) -> Result<()> {
    let reference = app.project_reference(args.project.as_deref())?;
    let client = app.connect()?;
    let id = resolve(&client, &reference)?;
    let data = client.project(&id)?;
    if app.ui.json {
        return app.ui.json(&data);
    }
    let project: Project = view(&data)?;
    let mut fields = vec![
        ("Project", project.name),
        (
            "Status",
            labels::runtime_status(&project.runtime_status).to_owned(),
        ),
        ("Alamat", project.public_url),
        (
            "Repository",
            format!(
                "{} ({})",
                project.repository_full_name.as_deref().unwrap_or("-"),
                project.branch
            ),
        ),
    ];
    if let Some(suspension) = &project.suspension {
        fields.push((
            "Ditangguhkan",
            suspension.reason.clone().unwrap_or_else(|| "ya".to_owned()),
        ));
    }
    if let Some(latest) = &project.latest_deployment {
        let live = project.active_deployment_id.as_ref() == Some(&latest.id);
        fields.push((
            "Deployment",
            format!(
                "#{} {}{}, commit {} {}",
                latest.sequence,
                labels::deployment_status(&latest.status),
                if live { " (aktif)" } else { "" },
                short_commit(latest.commit_sha.as_deref()),
                latest.commit_message.as_deref().unwrap_or_default()
            ),
        ));
    }
    // An extra: without it the rest of the status is still worth showing.
    match uptime(&client, &id) {
        Ok(Some(uptime)) => fields.push(("Uptime", uptime)),
        Ok(None) => {}
        Err(_) => fields.push(("Uptime", "sedang tidak bisa dibaca".to_owned())),
    }
    app.ui.fields(&fields)?;
    if let Some(latest) = project
        .latest_deployment
        .filter(LatestDeployment::has_failed)
    {
        app.ui.note(
            Tone::Warning,
            &format!(
                "Sebab deployment #{} gagal ada di log-nya: {}.",
                latest.sequence,
                failure_log_command(&reference, latest.sequence)
            ),
        )?;
    }
    if project.redeploy_required {
        app.ui.note(
            Tone::Warning,
            &format!(
                "Ada perubahan yang berlaku setelah deploy berikutnya: {}.",
                apply_command(project.active_deployment_id.is_some(), &reference)
            ),
        )?;
    }
    if project.auto_deploy_pause.is_some() {
        app.ui.note(
            Tone::Warning,
            "Auto-deploy sedang dijeda karena rollback. Nyalakan lagi di Console.",
        )?;
    }
    Ok(())
}

/// None when the server has uptime turned off.
fn uptime(client: &Client<'_>, project: &str) -> Result<Option<String>> {
    let data = match client.uptime(project) {
        Err(error) if error.exit == Exit::NotFound => return Ok(None),
        data => data?,
    };
    let uptime: Uptime = view(&data)?;
    let mut text = labels::uptime_status(&uptime.status).to_owned();
    if let Some(reason) = &uptime.not_monitored_reason {
        text = format!("{text} ({})", labels::not_monitored_reason(reason));
    }
    if uptime.downtime_seconds_7d > 0 {
        let minutes = (uptime.downtime_seconds_7d + SECONDS_PER_MINUTE - 1) / SECONDS_PER_MINUTE;
        text = format!("{text}; total {minutes} menit tidak menjawab dalam 7 hari");
    }
    Ok(Some(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_hyphenated_uuids_are_ids() {
        let id = "0193a9c2-5d1e-7a40-9c11-2f6a8b3e4d51";
        assert_eq!(parse_uuid(id).as_deref(), Some(id));
        assert_eq!(parse_uuid(&id.to_uppercase()).as_deref(), Some(id));
        for raw in ["toko-kopi", &id.replace('-', ""), "", "12"] {
            assert_eq!(parse_uuid(raw), None, "{raw}");
        }
    }
}
