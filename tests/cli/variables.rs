use insta::assert_snapshot;
use serde_json::{Value, json};

use crate::support::contract::Contract;
use crate::support::fixtures::{
    PROJECT, project, project_path, project_without_a_live_deployment, secret, variable, with,
};
use crate::support::{Reply, Sandbox, token};

fn path() -> String {
    project_path("/environment-variables")
}

fn sandbox() -> Sandbox {
    let sandbox = sandbox_without_the_project();
    sandbox.get(&project_path(""), [Reply::ok(project())]);
    sandbox
}

fn sandbox_without_the_project() -> Sandbox {
    let sandbox = Sandbox::new();
    sandbox.get(
        &path(),
        [Reply::ok(json!([
            secret(31, "DATABASE_PASSWORD"),
            variable(30, "APP_NAME", "Toko \u{1b}[1mKopi"),
        ]))],
    );
    sandbox
}

fn redeploy(variable: Value) -> Value {
    with(variable, json!({ "redeploy_required": true }))
}

#[test]
fn list_never_has_a_secret_to_show() {
    let sandbox = sandbox();
    assert_snapshot!(sandbox.run(&["env", "list", PROJECT]).transcript());
    assert_eq!(
        sandbox.run(&["env", "list", PROJECT, "--json"]).json()[0],
        secret(31, "DATABASE_PASSWORD")
    );
}

#[test]
fn get_is_exact_for_scripts_and_clean_for_terminals() {
    let mut sandbox = sandbox();
    let output = sandbox.run(&["env", "get", PROJECT, "APP_NAME"]);
    assert_eq!(output.stdout, "Toko \u{1b}[1mKopi\n");
    sandbox.stdout_is_terminal = true;
    let output = sandbox.run(&["env", "get", PROJECT, "APP_NAME"]);
    assert_eq!(output.stdout, "Toko Kopi\n");
}

#[test]
fn get_refuses_secrets_and_unknown_names() {
    let mut sandbox = sandbox();
    sandbox.env.insert("SAKALA_PROJECT".into(), PROJECT.into());
    assert_snapshot!(
        sandbox
            .run(&["env", "get", "DATABASE_PASSWORD"])
            .transcript()
    );
    assert_eq!(sandbox.run(&["env", "get", "TIDAK_ADA"]).exit, Some(5));
}

#[test]
fn an_invalid_name_gets_the_rule_and_is_not_sent_or_repeated() {
    let sandbox = Sandbox::new();
    let long = format!("{}=x", "A".repeat(129));
    for assignment in ["1BURUK=x", "=x", "kecil=x", "PAKAI-STRIP=x", "É=x", &long] {
        let output = sandbox.run(&["env", "set", PROJECT, assignment]);
        assert_eq!(output.exit, Some(2), "{assignment}");
        assert!(output.stderr.contains("tidak diawali angka"));
        assert!(!output.stderr.contains("BURUK"));
    }
    assert!(sandbox.seen().is_empty());
}

/// The rule is written down in the CLI, so it has to follow the contract.
#[test]
fn the_rule_for_names_is_the_contracts() {
    let key = Contract::load().schema("EnvironmentVariableRequest")["properties"]["key"].clone();
    assert_eq!(key["pattern"], "^[A-Z_][A-Z0-9_]*$");
    assert_eq!(key["maxLength"], 128);
}

#[test]
fn set_creates_a_secret_unless_told_otherwise() {
    let sandbox = sandbox();
    sandbox.on(
        "POST",
        &path(),
        [
            Reply::created(redeploy(secret(32, "API_KEY"))),
            Reply::created(with(
                variable(33, "MODE", "a=b"),
                json!({ "redeploy_required": false }),
            )),
        ],
    );
    let output = sandbox.run(&["env", "set", PROJECT, "API_KEY=nilai-rahasia"]);
    assert_snapshot!(output.transcript());
    let output = sandbox.run(&["env", "set", PROJECT, "MODE=a=b", "--no-secret"]);
    assert_eq!((output.exit, output.stderr.as_str()), (Some(0), ""));

    let sent = sandbox.seen_on("POST", &path());
    assert_eq!(
        sent[0].body,
        json!({ "key": "API_KEY", "value": "nilai-rahasia" })
    );
    assert_eq!(
        sent[1].body,
        json!({ "key": "MODE", "value": "a=b", "is_secret": false })
    );
}

#[test]
fn set_replaces_an_existing_variable_and_keeps_its_kind() {
    let mut sandbox = sandbox();
    let item = format!("{}/31", path());
    sandbox.on(
        "PATCH",
        &item,
        [Reply::ok(redeploy(secret(31, "DATABASE_PASSWORD")))],
    );
    sandbox.stdin = "dari stdin\nbaris dua\n".into();
    let output = sandbox.run(&["env", "set", PROJECT, "DATABASE_PASSWORD=-"]);
    assert_eq!(output.exit, Some(0), "{}", output.transcript());
    assert!(!output.transcript().contains("stdin"));

    sandbox.stdin_is_terminal = true;
    sandbox.typed_secret = Some("diketik".into());
    let output = sandbox.run(&["env", "set", PROJECT, "DATABASE_PASSWORD=-", "--secret"]);
    assert_eq!(output.exit, Some(0));
    assert!(!output.transcript().contains("diketik"));

    let sent = sandbox.seen_on("PATCH", &item);
    assert_eq!(sent[0].body, json!({ "value": "dari stdin\nbaris dua\n" }));
    assert_eq!(
        sent[1].body,
        json!({ "value": "diketik", "is_secret": true })
    );
}

/// The API decides which variables a token may not touch, and says so itself.
#[test]
fn a_refused_variable_shows_the_apis_own_message() {
    let sandbox = sandbox();
    let message = "Variabel NODE_OPTIONS menentukan apa yang dijalankan aplikasi, jadi tidak \
                   bisa diubah lewat token. Ubah di Console.";
    let refused = Reply::new(
        422,
        json!({
            "message": message,
            "code": "TOKEN_VARIABLE_RESERVED",
            "key": "NODE_OPTIONS",
            "errors": { "key": [message] }
        }),
    );
    sandbox.on("POST", &path(), [refused.clone()]).on(
        "DELETE",
        &format!("{}/30", path()),
        [refused],
    );
    for args in [
        ["env", "set", PROJECT, "NODE_OPTIONS=--require=x"],
        ["env", "unset", PROJECT, "APP_NAME"],
    ] {
        let output = sandbox.run(&args);
        assert_eq!(output.exit, Some(1));
        assert_eq!(output.stderr, format!("Gagal: {message}\n"));
    }
    // Not repeated: a write without an Idempotency-Key is sent once.
    assert_eq!(sandbox.seen_on("POST", &path()).len(), 1);
}

#[test]
fn validation_messages_are_listed_per_field() {
    let sandbox = sandbox();
    sandbox.on(
        "POST",
        &path(),
        [Reply::new(
            422,
            json!({
                "message": "Nama variabel tidak valid.",
                "errors": { "key": ["Nama variabel tidak valid."], "value": ["Nilai wajib diisi."] }
            }),
        )],
    );
    assert_snapshot!(sandbox.run(&["env", "set", PROJECT, "X="]).transcript());
}

#[test]
fn unset_deletes_by_name() {
    let sandbox = sandbox();
    sandbox.on("DELETE", &format!("{}/30", path()), [Reply::empty()]);
    assert_snapshot!(
        sandbox
            .run(&["env", "unset", PROJECT, "APP_NAME"])
            .transcript()
    );
    assert_eq!(
        sandbox.run(&["env", "unset", PROJECT, "TIDAK_ADA"]).exit,
        Some(5)
    );
}

#[test]
fn a_value_without_a_name_is_never_repeated() {
    let sandbox = sandbox();
    let output = sandbox.run(&["env", "set", PROJECT, "nilai-rahasia"]);
    assert_eq!(output.exit, Some(2));
    assert!(!output.transcript().contains("nilai-rahasia"));
}

/// `KEY=VALUE KEY=VALUE`, as other CLIs take it: the first is not a project.
#[test]
fn an_assignment_in_the_projects_place_is_neither_sent_nor_repeated() {
    let mut sandbox = sandbox();
    sandbox.env.insert("SAKALA_PROJECT".into(), PROJECT.into());
    for args in [
        &["env", "set", "DB_PASSWORD=rahasia", "MODE=x"][..],
        &["env", "get", "DB_PASSWORD=rahasia", "MODE"],
        &["status", "DB_PASSWORD=rahasia"],
        &["deploy", &token()],
    ] {
        let output = sandbox.run(args);
        assert_eq!(output.exit, Some(2), "{args:?}");
        assert!(!output.transcript().contains("rahasia"));
    }
    assert!(sandbox.seen().is_empty());
}

/// `redeploy` refuses when nothing is live, and the API sets `redeploy_required`
/// only when something is. `deploy` always works, so it is also the answer when
/// the project cannot be read.
#[test]
fn a_change_recommends_deploy_when_nothing_is_live() {
    let nothing_live = Reply::ok(project_without_a_live_deployment(1));
    let unreadable = Reply::error(500, "Server Error").unchecked();
    for (project, redeploy_required) in [(nothing_live, false), (unreadable, true)] {
        let created = with(
            secret(32, "API_KEY"),
            json!({ "redeploy_required": redeploy_required }),
        );
        let sandbox = sandbox_without_the_project();
        sandbox
            .get(&project_path(""), [project])
            .on("POST", &path(), [Reply::created(created)])
            .on("DELETE", &format!("{}/30", path()), [Reply::empty()]);
        for args in [
            ["env", "set", PROJECT, "API_KEY=x"],
            ["env", "unset", PROJECT, "APP_NAME"],
        ] {
            let output = sandbox.run(&args);
            assert_eq!(output.exit, Some(0), "{}", output.transcript());
            let command = format!("`sakala deploy {PROJECT}`");
            assert!(output.stderr.contains(&command), "{}", output.stderr);
            assert!(!output.stderr.contains("redeploy"), "{}", output.stderr);
        }
    }
}
