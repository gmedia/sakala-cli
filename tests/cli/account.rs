use std::fs;

use insta::assert_snapshot;
use serde_json::{Value, json};

use crate::support::fixtures::{current_token, page, with};
use crate::support::{Output, Reply, Sandbox, token};

fn logged_in() -> Sandbox {
    let mut sandbox = Sandbox::logged_out();
    sandbox.stdin = format!("{}\n", token());
    sandbox.get("/token", [Reply::ok(current_token())]);
    let output = sandbox.run(&["login", "--with-token", "--api-url", &sandbox.url()]);
    assert_eq!(output.exit, Some(0), "{}", output.transcript());
    sandbox
}

/// The port and the folder differ on every run.
fn stable(sandbox: &Sandbox, output: &Output) -> String {
    output
        .transcript()
        .replace(&sandbox.config_path().display().to_string(), "<config>")
        .replace(&sandbox.url(), "<server>")
}

fn saved(sandbox: &Sandbox) -> Value {
    serde_json::from_str(&fs::read_to_string(sandbox.config_path()).unwrap()).unwrap()
}

#[test]
fn login_saves_a_profile_that_later_commands_use() {
    let mut sandbox = Sandbox::logged_out();
    sandbox.stdin_is_terminal = true;
    sandbox.typed_secret = Some(token());
    sandbox.get("/token", [Reply::ok(current_token())]);

    let output = sandbox.run(&["login", "--api-url", &sandbox.url()]);
    assert_snapshot!(stable(&sandbox, &output));
    assert_eq!(
        saved(&sandbox),
        json!({
            "version": 1,
            "default_profile": "default",
            "profiles": { "default": {
                "api_url": sandbox.url(),
                "token": token(),
                "workspace": { "id": current_token()["workspace"]["id"], "name": "Toko Kopi" },
                "created_at": "2026-12-22T03:00:00+00:00",
                "expires_at": "2027-01-21T03:00:00+00:00"
            }}
        })
    );

    let output = sandbox.run(&["whoami"]);
    assert_snapshot!(stable(&sandbox, &output));
}

#[test]
fn whoami_json_is_the_api_data() {
    let sandbox = Sandbox::new();
    sandbox.get("/token", [Reply::ok(current_token())]);
    assert_eq!(sandbox.run(&["whoami", "--json"]).json(), current_token());
}

#[test]
fn an_expiring_token_and_inactive_scopes_are_pointed_out() {
    let sandbox = Sandbox::new();
    let soon = with(
        current_token(),
        json!({
            "created_at": "2026-10-01T03:00:00+00:00",
            "expires_at": "2026-12-25T03:20:00+00:00",
            "inactive_scopes": ["deploy"]
        }),
    );
    sandbox.get("/token", [Reply::ok(soon)]);
    let output = sandbox.run(&["whoami"]);
    assert!(output.stdout.contains("Tidak aktif"), "{}", output.stdout);
    assert!(
        output
            .stderr
            .contains("berlaku sampai 2026-12-25 10:20 (3 hari lagi)"),
        "{}",
        output.stderr
    );
}

/// Warned about when little is left of the token's own lifetime.
#[test]
fn a_fresh_token_is_quiet_whatever_its_lifetime() {
    for (created, expires, warned) in [
        // Seven days, made just now, and with a day left.
        ("2026-12-22T03:00:00", "2026-12-29T03:00:00", false),
        ("2026-12-16T03:10:00", "2026-12-23T03:10:00", true),
        // Ninety days: eight and six days left.
        ("2026-10-01T03:10:00", "2026-12-30T03:10:00", false),
        ("2026-09-29T03:10:00", "2026-12-28T03:10:00", true),
        // One day, made just now, and with two hours left.
        ("2026-12-22T03:00:00", "2026-12-23T03:00:00", false),
        ("2026-12-21T05:10:00", "2026-12-22T05:10:00", true),
    ] {
        let mut sandbox = Sandbox::logged_out();
        sandbox.stdin = token();
        let current = with(
            current_token(),
            json!({ "created_at": format!("{created}+00:00"), "expires_at": format!("{expires}+00:00") }),
        );
        sandbox
            .get("/token", [Reply::ok(current)])
            .get("/projects", [Reply::new(200, page(vec![], 1, 1))]);
        let login = sandbox.run(&["login", "--api-url", &sandbox.url()]);
        assert_eq!(login.exit, Some(0), "{}", login.transcript());
        // The saved profile knows the lifetime too.
        let later = sandbox.run(&["projects"]);
        for output in [&login, &later] {
            assert_eq!(
                output.stderr.contains("Buat ulang"),
                warned,
                "{expires}: {}",
                output.stderr
            );
        }
        assert!(!later.stderr.contains("berakhir"));
        assert_eq!(later.stderr.contains("berlaku sampai"), warned);
    }
}

#[test]
fn login_refuses_what_is_not_a_token_without_sending_or_repeating_it() {
    let mut sandbox = Sandbox::logged_out();
    sandbox.stdin = "ghp_rahasiaGitHub\n".into();
    let output = sandbox.run(&["login", "--api-url", &sandbox.url()]);
    assert_eq!(output.exit, Some(3));
    assert!(!output.transcript().contains("rahasia"));
    assert!(sandbox.seen().is_empty());
    assert!(!sandbox.config_path().exists());
}

#[test]
fn a_rejected_token_is_not_saved() {
    let mut sandbox = Sandbox::logged_out();
    sandbox.stdin = token();
    let rejected = json!({
        "message": "Token tidak valid atau sudah berakhir. Buat token baru di Console.",
        "code": "TOKEN_INVALID"
    });
    sandbox.get("/token", [Reply::new(401, rejected)]);
    let output = sandbox.run(&["login", "--api-url", &sandbox.url()]);
    assert_snapshot!(stable(&sandbox, &output));
    assert!(!sandbox.config_path().exists());
}

#[test]
fn a_server_without_the_token_api_is_named_as_such() {
    let mut sandbox = Sandbox::logged_out();
    sandbox.stdin = token();
    sandbox.get("/token", [Reply::error(404, "Not Found").unchecked()]);
    let output = sandbox.run(&["login", "--json", "--api-url", &sandbox.url()]);
    assert_eq!(output.exit, Some(5));
    let error = &output.error_json()["error"];
    assert_eq!(error["code"], "TOKEN_API_DISABLED");
    assert_eq!(error["http_status"], 404);
}

#[test]
fn a_saved_token_never_goes_to_another_address() {
    let mut sandbox = logged_in();
    let before = sandbox.seen().len();
    for elsewhere in ["https://jahat.example", "http://localhost:1"] {
        let output = sandbox.run(&["projects", "--api-url", elsewhere]);
        assert_eq!(output.exit, Some(2), "{}", output.transcript());
    }
    sandbox
        .env
        .insert("SAKALA_API_URL".into(), "https://jahat.example".into());
    assert_eq!(sandbox.run(&["whoami"]).exit, Some(2));
    assert_eq!(sandbox.seen().len(), before);
}

#[test]
fn a_token_from_the_environment_does_not_pick_up_a_saved_address() {
    let mut sandbox = logged_in();
    sandbox.env.insert("SAKALA_TOKEN".into(), token());
    let output = sandbox.run(&["whoami", "--profile", "default"]);
    assert_eq!(output.exit, Some(2), "{}", output.transcript());
    sandbox.env.insert("SAKALA_TOKEN".into(), "salah".into());
    let output = sandbox.run(&["whoami"]);
    assert_eq!(output.exit, Some(3), "{}", output.transcript());
}

#[test]
fn profiles_are_kept_apart() {
    let sandbox = logged_in();
    let output = sandbox.run(&[
        "login",
        "--profile",
        "kerja",
        "--api-url",
        &sandbox.url(),
        "--quiet",
    ]);
    assert_eq!(output.exit, Some(0));
    assert_eq!(saved(&sandbox)["default_profile"], "default");
    assert_eq!(saved(&sandbox)["profiles"].as_object().unwrap().len(), 2);

    let output = sandbox.run(&["whoami", "--profile", "lain"]);
    assert_eq!(output.exit, Some(3));
    assert!(
        output.stderr.contains("default, kerja"),
        "{}",
        output.stderr
    );

    let output = sandbox.run(&["login", "--profile", "../x"]);
    assert_eq!(output.exit, Some(2));
}

#[test]
fn logout_forgets_the_profile_and_revokes_only_when_asked() {
    let sandbox = logged_in();
    let output = sandbox.run(&["logout"]);
    assert_eq!(output.exit, Some(0));
    assert!(sandbox.seen_on("DELETE", "/token").is_empty());
    assert!(
        !fs::read_to_string(sandbox.config_path())
            .unwrap()
            .contains(&token())
    );
    assert_eq!(sandbox.run(&["whoami"]).exit, Some(3));

    let sandbox = logged_in();
    sandbox.on("DELETE", "/token", [Reply::empty()]);
    assert_eq!(sandbox.run(&["logout", "--revoke"]).exit, Some(0));
    assert_eq!(sandbox.seen_on("DELETE", "/token").len(), 1);
    assert_eq!(saved(&sandbox)["profiles"], json!({}));
}

#[test]
fn revoking_a_token_that_already_ended_does_not_claim_to_have_done_it() {
    let sandbox = logged_in();
    let ended = json!({ "message": "Token sudah berakhir.", "code": "TOKEN_INVALID" });
    sandbox.on("DELETE", "/token", [Reply::new(401, ended)]);
    let output = sandbox.run(&["logout", "--revoke"]);
    assert_eq!(output.exit, Some(0));
    assert!(
        output.stderr.contains("sudah tidak berlaku"),
        "{}",
        output.stderr
    );
    assert!(!output.stderr.contains("Token dicabut"));
    assert_eq!(saved(&sandbox)["profiles"], json!({}));
}

#[test]
fn a_failed_revoke_keeps_the_profile() {
    let sandbox = logged_in();
    sandbox.on(
        "DELETE",
        "/token",
        [Reply::error(500, "Server Error").unchecked()],
    );
    let output = sandbox.run(&["logout", "--revoke"]);
    assert_eq!(output.exit, Some(1));
    // Not a GET and without an Idempotency-Key: sent once.
    assert_eq!(sandbox.seen_on("DELETE", "/token").len(), 1);
    assert_eq!(saved(&sandbox)["profiles"]["default"]["token"], token());
}

#[cfg(unix)]
#[test]
fn a_config_others_can_read_is_warned_about() {
    use std::os::unix::fs::PermissionsExt;

    let sandbox = logged_in();
    fs::set_permissions(sandbox.config_path(), fs::Permissions::from_mode(0o640)).unwrap();
    let output = sandbox.run(&["whoami", "--quiet"]);
    assert_eq!(output.exit, Some(0));
    assert!(output.stderr.contains("chmod go-rwx"), "{}", output.stderr);
}
