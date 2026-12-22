//! `login`, `logout`, and `whoami`.

use serde_json::Value;

use crate::api::models::{CurrentToken, view};
use crate::api::url::DEFAULT_API_URL;
use crate::api::{ApiUrl, Client};
use crate::app::{App, env};
use crate::cli::{LoginArgs, LogoutArgs};
use crate::config::{Profile, Workspace};
use crate::error::{CliError, Exit, Result, code};
use crate::labels;
use crate::output::Tone;
use crate::token::Token;

pub fn login(app: &mut App<'_>, args: &LoginArgs) -> Result<()> {
    let store = app.store()?;
    let mut config = store.load()?;
    let name = app.profile_name(&config)?;
    let base = match app.named_api_url()? {
        Some(url) => url,
        // Logging in again renews the token of the same server.
        None => match config.profiles.get(&name) {
            Some(profile) => ApiUrl::parse(&profile.api_url)?,
            None => ApiUrl::parse(DEFAULT_API_URL)?,
        },
    };

    let token = read_token(app, args, &base)?;
    let client = app.client(base, token.clone());
    let data = current_token(&client)?;
    let current: CurrentToken = view(&data)?;

    if config.profiles.is_empty() {
        config.default_profile.clone_from(&name);
    }
    config.profiles.insert(
        name.clone(),
        Profile {
            api_url: client.base().to_string(),
            token,
            workspace: Workspace {
                id: current.workspace.id.clone(),
                name: current.workspace.name.clone(),
            },
            created_at: current.created_at.clone(),
            expires_at: current.expires_at.clone(),
        },
    );
    store.save(&config)?;

    if app.env(env::TOKEN).is_some() {
        app.ui.warn(
            "SAKALA_TOKEN masih terisi dan dipakai sebagai ganti profil ini. \
             Hapus variabel itu untuk memakai profil.",
        )?;
    }
    if app.ui.json {
        return app.ui.json(&data);
    }
    app.ui.line(
        Tone::Good,
        &format!(
            "Masuk ke workspace {} sebagai {}.",
            current.workspace.name, current.user.username
        ),
    )?;
    let expires_at = app.local_time(&current.expires_at);
    app.ui.note(
        Tone::Dim,
        &format!(
            "Token berlaku sampai {expires_at} dan tersimpan di profil `{name}` ({}).",
            store.path().display()
        ),
    )?;
    app.warn_about_expiry(current.created_at.as_deref(), &current.expires_at)
}

/// From a hidden prompt, or from stdin; never from an argument, which other
/// users of the machine can read in the process list.
fn read_token(app: &mut App<'_>, args: &LoginArgs, base: &ApiUrl) -> Result<Token> {
    let raw = if args.with_token || !app.stdin_is_terminal {
        let mut line = String::new();
        app.stdin.read_line(&mut line)?;
        line
    } else {
        app.ui.note(
            Tone::Plain,
            &format!(
                "Login ke {base}. Buat token di Console, menu Pengaturan, tab token API, \
                 lalu tempel di sini. Yang diketik tidak terlihat."
            ),
        )?;
        app.ui.ask("Token:")?;
        (app.read_secret)()?
    };
    Token::parse(&raw).map_err(|_| {
        CliError::new(Exit::Auth, code::TOKEN_FORMAT, "Itu bukan token Sakala.")
            .hint("Token berawalan skl_pat_ dan panjangnya 56 karakter. Salin utuh dari Console.")
    })
}

/// `GET /token` exists whenever the Token API is on, so a 404 means it is off.
fn current_token(client: &Client<'_>) -> Result<Value> {
    client.current_token().map_err(|error| {
        if error.exit != Exit::NotFound {
            return error;
        }
        let mut disabled = CliError::new(
            Exit::NotFound,
            code::TOKEN_API_DISABLED,
            format!("Token API belum dibuka di {}.", client.base()),
        )
        .hint("Periksa alamat API, atau tanyakan ke pengelola server itu.");
        disabled.http_status = error.http_status;
        disabled
    })
}

/// Only ever about a saved profile, never about `SAKALA_TOKEN`.
pub fn logout(app: &mut App<'_>, args: &LogoutArgs) -> Result<()> {
    let store = app.store()?;
    let mut config = store.load()?;
    let name = app.profile_name(&config)?;
    let Some(profile) = config.profiles.get(&name) else {
        return Err(CliError::new(
            Exit::Auth,
            code::NOT_LOGGED_IN,
            format!("Tidak ada profil `{name}` di komputer ini."),
        ));
    };
    let mut revoked = false;
    if args.revoke {
        let client = app.client(ApiUrl::parse(&profile.api_url)?, profile.token.clone());
        match client.revoke_token() {
            // Already expired or revoked: that is what was asked for.
            Err(error) if error.exit == Exit::Auth => {}
            Err(error) => {
                return Err(error.hint(format!(
                    "Token belum dicabut dan profil `{name}` masih tersimpan."
                )));
            }
            Ok(()) => revoked = true,
        }
    }
    config.profiles.remove(&name);
    store.save(&config)?;

    let text = if revoked {
        format!("Token dicabut dan profil `{name}` dihapus.")
    } else if args.revoke {
        format!("Token sudah tidak berlaku, jadi tidak perlu dicabut. Profil `{name}` dihapus.")
    } else {
        format!("Profil `{name}` dihapus dari komputer ini.")
    };
    app.ui.note(Tone::Good, &text)?;
    if !args.revoke {
        app.ui.note(
            Tone::Dim,
            "Tokennya masih berlaku. Cabut di Console bila tidak dipakai lagi.",
        )?;
    }
    Ok(())
}

pub fn whoami(app: &mut App<'_>) -> Result<()> {
    let client = app.connect()?;
    let data = current_token(&client)?;
    if app.ui.json {
        return app.ui.json(&data);
    }
    let current: CurrentToken = view(&data)?;
    let mut fields = vec![
        (
            "Akun",
            format!("{} ({})", current.user.username, current.user.name),
        ),
        (
            "Workspace",
            format!(
                "{} ({})",
                current.workspace.name,
                labels::role(&current.workspace.role)
            ),
        ),
        ("Token", current.name),
        ("Scope", current.scopes.join(", ")),
    ];
    if !current.inactive_scopes.is_empty() {
        fields.push((
            "Tidak aktif",
            format!(
                "{} (peranmu di workspace ini tidak mengizinkannya)",
                current.inactive_scopes.join(", ")
            ),
        ));
    }
    fields.push(("Berlaku sampai", app.local_time(&current.expires_at)));
    fields.push(("Server", client.base().to_string()));
    app.ui.fields(&fields)?;
    // A saved profile was already checked against the date in the config.
    if app.env(env::TOKEN).is_some() {
        app.warn_about_expiry(current.created_at.as_deref(), &current.expires_at)?;
    }
    Ok(())
}
