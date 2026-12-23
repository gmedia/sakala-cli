//! `env list`, `env get`, `env set`, and `env unset`.

use serde_json::Value;

use super::projects::resolve;
use crate::api::Client;
use crate::api::models::{Project, Variable, view};
use crate::app::App;
use crate::cli::{EnvKeyArgs, EnvSetArgs, ProjectArgs};
use crate::error::{CliError, Exit, Result, code};
use crate::output::Tone;
use crate::text;

/// Read the value from stdin instead of the command line, which other users of
/// the machine can see and the shell keeps in its history.
const FROM_STDIN: &str = "-";

/// The rule of the contract, `^[A-Z_][A-Z0-9_]*$`.
const NAME_MAX_LENGTH: usize = 128;

fn is_variable_name(raw: &str) -> bool {
    (1..=NAME_MAX_LENGTH).contains(&raw.len())
        && !raw.starts_with(|first: char| first.is_ascii_digit())
        && raw
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

pub fn list(app: &mut App<'_>, args: &ProjectArgs) -> Result<()> {
    let reference = app.project_reference(args.project.as_deref())?;
    let client = app.connect()?;
    let id = resolve(&client, &reference)?;
    let variables = client.variables(&id)?;
    if app.ui.json {
        return app.ui.json(&variables.into());
    }
    if variables.is_empty() {
        return app
            .ui
            .note(Tone::Plain, "Project ini belum punya variabel.");
    }
    let mut rows = Vec::new();
    for variable in &variables {
        let variable: Variable = view(variable)?;
        let value = match variable.value {
            Some(value) if !variable.is_secret => value,
            _ => "(secret)".to_owned(),
        };
        rows.push(vec![
            variable.key,
            value,
            app.local_time(&variable.created_at),
        ]);
    }
    app.ui.table(&["NAMA", "NILAI", "DIBUAT"], &rows)
}

fn find(client: &Client<'_>, project: &str, key: &str) -> Result<Option<Value>> {
    Ok(client
        .variables(project)?
        .into_iter()
        .find(|variable| variable["key"].as_str() == Some(key)))
}

fn find_required(client: &Client<'_>, project: &str, key: &str) -> Result<Value> {
    find(client, project, key)?.ok_or_else(|| {
        CliError::new(
            Exit::NotFound,
            code::VARIABLE_NOT_FOUND,
            format!("Variabel {key} tidak ada di project ini."),
        )
    })
}

pub fn get(app: &mut App<'_>, args: &EnvKeyArgs) -> Result<()> {
    let (reference, key) = app.project_and_last(&args.first, args.second.as_deref())?;
    let client = app.connect()?;
    let id = resolve(&client, &reference)?;
    let data = find_required(&client, &id, &key)?;
    let variable: Variable = view(&data)?;
    let value = match variable.value {
        Some(value) if !variable.is_secret => value,
        _ => {
            return Err(CliError::failure(
                code::SECRET_NOT_READABLE,
                "Nilai secret hanya bisa dibuka di Console.",
            ));
        }
    };
    if app.ui.json {
        return app.ui.json(&data);
    }
    // A script gets the exact value; a terminal gets one that cannot drive it.
    let printable = if app.stdout_is_terminal {
        text::block(&value)
    } else {
        value
    };
    writeln!(app.ui.out, "{printable}")?;
    Ok(())
}

pub fn set(app: &mut App<'_>, args: &EnvSetArgs) -> Result<()> {
    if args.second.is_some() && args.first.contains('=') {
        return Err(
            CliError::usage("Satu perintah hanya mengatur satu variabel.")
                .hint("Pakai `sakala env set PROJECT KEY=VALUE`, sekali untuk tiap variabel."),
        );
    }
    let (reference, assignment) = app.project_and_last(&args.first, args.second.as_deref())?;
    // The value is never part of an error: it may be a secret.
    let Some((key, value)) = assignment.split_once('=') else {
        return Err(CliError::usage("Tulis variabelnya sebagai KEY=VALUE.")
            .hint("Untuk secret, pakai KEY=- supaya nilainya dibaca dari stdin."));
    };
    if !is_variable_name(key) {
        // Not repeated either: it can be a piece of a value.
        return Err(CliError::usage("Nama variabel tidak valid.").hint(format!(
            "Pakai huruf besar A-Z, angka, dan `_`, tidak diawali angka, paling panjang \
             {NAME_MAX_LENGTH} karakter. Contoh: DATABASE_URL"
        )));
    }
    let value = if value == FROM_STDIN {
        read_value(app, key)?
    } else {
        value.to_owned()
    };
    // Without a flag a new variable is a secret, the API's own default, and an
    // existing one keeps what it is.
    let is_secret = match (args.secret, args.no_secret) {
        (true, _) => Some(true),
        (_, true) => Some(false),
        _ => None,
    };

    let client = app.connect()?;
    let id = resolve(&client, &reference)?;
    let existing = find(&client, &id, key)?;
    let saved = match &existing {
        Some(existing) => {
            let existing: Variable = view(existing)?;
            client.update_variable(&id, existing.id, &value, is_secret)?
        }
        None => client.create_variable(&id, key, &value, is_secret)?,
    };
    if app.ui.json {
        return app.ui.json(&saved);
    }
    let variable: Variable = view(&saved)?;
    let action = if existing.is_some() {
        "diganti"
    } else {
        "ditambahkan"
    };
    let kind = if variable.is_secret {
        "secret"
    } else {
        "bisa dibaca"
    };
    app.ui
        .line(Tone::Good, &format!("{key} {action} ({kind})."))?;
    note_next_deploy(app, &client, &id, &reference, variable.redeploy_required)
}

fn read_value(app: &mut App<'_>, key: &str) -> Result<String> {
    if app.stdin_is_terminal {
        app.ui.ask(&format!("Nilai {key} (tidak terlihat):"))?;
        return Ok((app.read_secret)()?);
    }
    let mut value = String::new();
    app.stdin.read_to_string(&mut value)?;
    Ok(value)
}

pub fn unset(app: &mut App<'_>, args: &EnvKeyArgs) -> Result<()> {
    let (reference, key) = app.project_and_last(&args.first, args.second.as_deref())?;
    let client = app.connect()?;
    let id = resolve(&client, &reference)?;
    let variable: Variable = view(&find_required(&client, &id, &key)?)?;
    client.delete_variable(&id, variable.id)?;
    app.ui.note(Tone::Good, &format!("{key} dihapus."))?;
    note_next_deploy(app, &client, &id, &reference, true)
}

/// Says how the change gets to the app. Only a project with something live can be
/// redeployed, and only for one does the API set `redeploy_required`: it says
/// that something was written since the running deployment, not that this value
/// differs from what it runs with.
///
/// The variable is already saved, so a project that cannot be read is no error;
/// `deploy` works with and without a live deployment.
fn note_next_deploy(
    app: &mut App<'_>,
    client: &Client<'_>,
    project: &str,
    reference: &str,
    redeploy_required: bool,
) -> Result<()> {
    if app.ui.json || app.ui.quiet {
        return Ok(());
    }
    let has_live_deployment = client
        .project(project)
        .and_then(|project| view::<Project>(&project))
        .map(|project| project.active_deployment_id.is_some());
    let command = match has_live_deployment {
        Ok(true) if redeploy_required => "redeploy",
        Ok(false) => "deploy",
        Err(_) if redeploy_required => "deploy",
        _ => return Ok(()),
    };
    app.ui.note(
        Tone::Warning,
        &format!(
            "Perubahan variabel baru sampai ke aplikasi setelah deploy berikutnya: \
             `sakala {command} {reference}`."
        ),
    )
}
