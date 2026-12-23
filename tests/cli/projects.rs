use insta::assert_snapshot;
use serde_json::json;

use crate::support::fixtures::{
    PROJECT, current_token, listed_project, page, project, project_path,
    project_without_a_live_deployment, with,
};
use crate::support::{Reply, Sandbox};

const OTHER: &str = "0193a9c2-5d1e-7a40-9c11-2f6a8b3e4d52";

fn uptime() -> serde_json::Value {
    json!({
        "status": "up", "not_monitored_reason": null,
        "status_since": "2026-12-20T03:00:00+00:00",
        "last_checked_at": "2026-12-22T03:05:00+00:00",
        "consecutive_failures": 0, "last_failure": null, "downtime_seconds_7d": 61,
        "incidents": [],
        "policy": { "failures_before_alert": 3, "successes_before_recovery": 2 }
    })
}

#[test]
fn projects_reads_every_page_and_drops_repeats() {
    let sandbox = Sandbox::new();
    let second = with(
        listed_project(),
        json!({ "id": OTHER, "name": "Blog", "slug": "blog", "runtime_status": "sleeping", "last_deployed_at": null }),
    );
    sandbox.get(
        "/projects",
        [
            Reply::new(200, page(vec![listed_project()], 1, 2)),
            Reply::new(200, page(vec![listed_project(), second.clone()], 2, 2)),
            Reply::new(200, page(vec![listed_project(), second.clone()], 1, 1)),
        ],
    );
    assert_snapshot!(sandbox.run(&["projects"]).transcript());
    assert_eq!(sandbox.seen()[1].query["page"], "2");
    assert_eq!(
        sandbox.run(&["projects", "--json"]).json(),
        json!([listed_project(), second])
    );
}

#[test]
fn a_long_slug_is_whole_and_a_missing_one_leaves_no_column() {
    let sandbox = Sandbox::new();
    let longest = "a".repeat(63);
    let long = with(listed_project(), json!({ "slug": longest }));
    let mut older = listed_project();
    older.as_object_mut().unwrap().remove("slug");
    sandbox.get(
        "/projects",
        [
            Reply::new(200, page(vec![long], 1, 1)),
            Reply::new(200, page(vec![older], 1, 1)).unchecked(),
        ],
    );
    assert!(sandbox.run(&["projects"]).stdout.contains(&longest));
    let output = sandbox.run(&["projects"]);
    assert_eq!(output.exit, Some(0));
    assert!(!output.stdout.contains("SLUG"), "{}", output.stdout);
}

#[test]
fn a_slug_is_found_however_it_is_typed() {
    let sandbox = Sandbox::new();
    sandbox
        .get(
            "/projects",
            [Reply::new(200, page(vec![listed_project()], 1, 1))],
        )
        .get(&project_path(""), [Reply::ok(project())])
        .get(
            &project_path("/uptime"),
            [Reply::error(404, "Data tidak ditemukan.")],
        );
    assert_eq!(sandbox.run(&["status", "Toko-Kopi"]).exit, Some(0));
    assert_eq!(sandbox.seen()[0].query["slug"], "toko-kopi");
}

#[test]
fn an_unknown_id_is_named_in_every_command() {
    let sandbox = Sandbox::new();
    let missing = || [Reply::error(404, "Data tidak ditemukan.")];
    for path in [
        "",
        "/deployments",
        "/runtime-logs",
        "/environment-variables",
    ] {
        sandbox.get(&project_path(path), missing());
    }
    for args in [
        &["status", PROJECT][..],
        &["deployments", PROJECT],
        &["logs", PROJECT],
        &["env", "list", PROJECT],
        &["deploy", PROJECT],
    ] {
        let output = sandbox.run(args);
        assert_eq!(output.exit, Some(5), "{args:?}");
        assert!(output.stderr.contains(PROJECT), "{}", output.stderr);
        assert!(output.stderr.contains("`sakala projects`"));
    }
    let error = &sandbox.run(&["status", PROJECT, "--json"]).error_json()["error"];
    assert_eq!(error["code"], "PROJECT_NOT_FOUND");
    assert_eq!(error["http_status"], 404);
}

#[test]
fn an_empty_workspace_is_not_an_error() {
    let sandbox = Sandbox::new();
    sandbox.get("/projects", [Reply::new(200, page(vec![], 1, 1))]);
    let output = sandbox.run(&["projects"]);
    assert_eq!((output.exit, output.stdout.as_str()), (Some(0), ""));
    assert_eq!(sandbox.run(&["projects", "--json"]).json(), json!([]));
}

#[test]
fn status_finds_the_project_by_slug() {
    let sandbox = Sandbox::new();
    let detail = with(
        project(),
        json!({
            "redeploy_required": true,
            "auto_deploy_pause": {
                "paused_at": "2026-12-22T03:00:00+00:00", "reason": "rollback",
                "deployment_id": null, "deployment_sequence": null, "held_push_count": 0
            }
        }),
    );
    sandbox
        .get(
            "/projects",
            [Reply::new(200, page(vec![listed_project()], 1, 1))],
        )
        .get(&project_path(""), [Reply::ok(detail.clone())])
        .get(&project_path("/uptime"), [Reply::ok(uptime())]);
    assert_snapshot!(sandbox.run(&["status", "toko-kopi"]).transcript());
    assert_eq!(sandbox.seen()[0].query["slug"], "toko-kopi");
    assert_eq!(
        sandbox.run(&["status", "toko-kopi", "--json"]).json(),
        detail
    );
}

#[test]
fn status_works_by_id_from_the_environment_and_without_uptime() {
    let mut sandbox = Sandbox::new();
    sandbox.env.insert("SAKALA_PROJECT".into(), PROJECT.into());
    sandbox.get(&project_path(""), [Reply::ok(project())]).get(
        &project_path("/uptime"),
        [Reply::error(404, "Data tidak ditemukan.")],
    );
    let output = sandbox.run(&["status"]);
    assert_eq!(output.exit, Some(0), "{}", output.transcript());
    assert!(!output.stdout.contains("Uptime"));
    // The project once, uptime once.
    assert_eq!(sandbox.seen().len(), 2);
}

#[test]
fn an_unknown_slug_is_not_found() {
    let sandbox = Sandbox::new();
    sandbox.get("/projects", [Reply::new(200, page(vec![], 1, 1))]);
    assert_snapshot!(sandbox.run(&["status", "tidak-ada"]).transcript());
}

#[test]
fn unknown_fields_and_enum_values_are_tolerated() {
    let sandbox = Sandbox::new();
    let newer = with(
        project(),
        json!({ "runtime_status": "hibernating", "field_baru": { "a": [1] } }),
    );
    let role = with(
        current_token()["workspace"].clone(),
        json!({ "role": "auditor" }),
    );
    sandbox
        .get(&project_path(""), [Reply::ok(newer.clone()).unchecked()])
        .get(
            &project_path("/uptime"),
            [Reply::ok(with(uptime(), json!({ "status": "degraded" }))).unchecked()],
        )
        .get(
            "/token",
            [Reply::ok(with(current_token(), json!({ "workspace": role }))).unchecked()],
        );
    let output = sandbox.run(&["status", PROJECT]);
    assert_eq!(output.exit, Some(0));
    assert!(output.stdout.contains("hibernating"));
    assert!(output.stdout.contains("degraded"));
    assert_eq!(sandbox.run(&["status", PROJECT, "--json"]).json(), newer);
    assert!(sandbox.run(&["whoami"]).stdout.contains("auditor"));
}

#[test]
fn names_cannot_drive_the_terminal() {
    let sandbox = Sandbox::new();
    let hostile = with(
        listed_project(),
        json!({ "name": "\u{1b}]0;palsu\u{7}Toko\u{1b}[2J\u{9b}31m\u{202e}\nBaris\r\tdua" }),
    );
    sandbox.get(
        "/projects",
        [Reply::new(200, page(vec![hostile.clone()], 1, 1))],
    );
    let output = sandbox.run(&["projects"]);
    assert!(output.stdout.contains("Toko"));
    assert_eq!(output.stdout.lines().count(), 2, "{}", output.stdout);
    assert!(
        !output
            .stdout
            .chars()
            .any(|c| (c.is_control() && c != '\n') || c == '\u{202e}'),
        "{:?}",
        output.stdout
    );

    // JSON keeps the value, written so that a terminal does not act on it.
    let output = sandbox.run(&["projects", "--json"]);
    assert_eq!(output.json(), json!([hostile]));
    assert!(!output.stdout.contains(['\u{1b}', '\u{9b}', '\u{202e}']));
}

#[test]
fn status_survives_an_uptime_failure() {
    let sandbox = Sandbox::new();
    sandbox.get(&project_path(""), [Reply::ok(project())]).get(
        &project_path("/uptime"),
        [Reply::error(500, "Server Error").unchecked()],
    );
    let output = sandbox.run(&["status", PROJECT]);
    assert_eq!(output.exit, Some(0));
    assert!(output.stdout.contains("sedang tidak bisa dibaca"));
}

#[test]
fn status_after_a_failed_first_deployment_says_where_to_look_and_what_works() {
    let sandbox = Sandbox::new();
    let failed = with(
        project_without_a_live_deployment(1),
        json!({ "redeploy_required": true }),
    );
    sandbox.get(&project_path(""), [Reply::ok(failed)]).get(
        &project_path("/uptime"),
        [Reply::error(404, "Data tidak ditemukan.")],
    );
    assert_snapshot!(sandbox.run(&["status", PROJECT]).transcript());
}
