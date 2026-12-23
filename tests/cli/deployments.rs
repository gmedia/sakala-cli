use std::time::Duration;

use insta::assert_snapshot;
use serde_json::{Value, json};

use crate::support::fixtures::{
    PROJECT, build_line, commit, crash_log, crash_reason, crashed_deployment, cursor_page,
    deployment, deployment_id, deployment_path, event, failed_deployment, live_deployment, page,
    project, project_path, running_deployment, with,
};
use crate::support::{Reply, Sandbox};

fn sandbox() -> Sandbox {
    let sandbox = Sandbox::new();
    sandbox.get(&project_path(""), [Reply::ok(project())]);
    sandbox
}

fn queued(sequence: i64) -> Value {
    with(
        running_deployment(sequence, "queued"),
        json!({ "queue_state": "assigned", "queue_position": 2 }),
    )
}

/// Deployment 13: queued, building, done.
fn follow_script(sandbox: &Sandbox, last: Value) {
    sandbox
        .get(
            &deployment_path(13, ""),
            [
                Reply::ok(queued(13)),
                Reply::ok(running_deployment(13, "building")),
                Reply::ok(running_deployment(13, "building")),
                Reply::ok(last),
            ],
        )
        .get(
            &deployment_path(13, "/events"),
            [
                Reply::new(200, cursor_page(vec![event(1, "Masuk antrean")], None)),
                Reply::new(
                    200,
                    cursor_page(
                        vec![event(1, "Masuk antrean"), event(2, "Mulai build")],
                        None,
                    ),
                ),
            ],
        )
        .get(
            &deployment_path(13, "/logs"),
            [
                Reply::new(200, cursor_page(vec![], None)),
                // A page fills up: the next one opens with its own cursor, and
                // is the one polled from then on.
                Reply::new(
                    200,
                    cursor_page(
                        vec![build_line(1, "npm ci"), build_line(2, "npm run build")],
                        Some("halaman-2"),
                    ),
                ),
                Reply::new(200, cursor_page(vec![build_line(3, "modul 1")], None)),
                Reply::new(
                    200,
                    cursor_page(
                        vec![build_line(3, "modul 1"), build_line(4, "modul 2")],
                        None,
                    ),
                ),
                Reply::new(
                    200,
                    cursor_page(
                        vec![
                            build_line(3, "modul 1"),
                            build_line(4, "modul 2"),
                            build_line(5, "\u{1b}[32mselesai\u{1b}[0m"),
                        ],
                        None,
                    ),
                ),
            ],
        );
}

#[test]
fn deploy_follows_until_success() {
    let sandbox = sandbox();
    sandbox.on(
        "POST",
        &project_path("/deployments"),
        [Reply::created(queued(13))],
    );
    follow_script(&sandbox, live_deployment(13));

    let output = sandbox.run(&["deploy", PROJECT]);
    assert_snapshot!(output.transcript());
    assert_eq!(output.sleeps, [Duration::from_secs(3); 3]);

    let sent = &sandbox.seen_on("POST", &project_path("/deployments"))[0];
    assert_eq!(sent.body, json!({ "branch": "main" }));
    uuid::Uuid::parse_str(&sent.headers["idempotency-key"]).unwrap();

    let logs = sandbox.seen_on("GET", &deployment_path(13, "/logs"));
    let cursors: Vec<_> = logs
        .iter()
        .map(|seen| seen.query.get("cursor").map(String::as_str))
        .collect();
    let next = Some("halaman-2");
    assert_eq!(cursors, [None, None, next, next, next]);
}

fn typed_event(sequence: i64, kind: &str, message: &str) -> Value {
    with(event(sequence, message), json!({ "type": kind }))
}

/// What a real deployment that reuses an image sends.
#[test]
fn followed_output_has_no_english_or_repeated_stages_of_our_own() {
    let sandbox = sandbox();
    let events = vec![
        typed_event(1, "command.claimed", "Agent claimed command."),
        typed_event(
            2,
            "deployment.resources.resolved",
            "Runtime resource request passed node safety checks.",
        ),
        typed_event(
            3,
            "deployment.image.reused",
            "Starting from the image of the earlier deployment; no build needed.",
        ),
        typed_event(
            4,
            "deployment.container.started",
            "Starting candidate application container.",
        ),
        typed_event(
            5,
            "deployment.jenis.baru",
            "Something this version does not know.",
        ),
        with(
            typed_event(
                6,
                "deployment.static_files.skipped",
                "This deployment runs as a container, not as static files (custom_commands).",
            ),
            json!({ "metadata": { "reason": "custom_commands" } }),
        ),
        typed_event(7, "deployment.succeeded", "Deployment succeeded."),
    ];
    let lines = vec![
        build_line(1, "[docker-run] 9df2c95e14a3"),
        build_line(2, "[runtime] Deployment succeeded."),
        build_line(3, "Deployment succeeded."),
    ];
    sandbox
        .on(
            "POST",
            &project_path("/deployments"),
            [Reply::created(queued(13))],
        )
        .get(
            &deployment_path(13, ""),
            [
                Reply::ok(running_deployment(13, "deploying")),
                Reply::ok(live_deployment(13)),
            ],
        )
        .get(
            &deployment_path(13, "/events"),
            [Reply::new(200, cursor_page(events, None))],
        )
        .get(
            &deployment_path(13, "/logs"),
            [Reply::new(200, cursor_page(lines, None))],
        );
    assert_snapshot!(sandbox.run(&["deploy", PROJECT]).stdout);
}

#[test]
fn a_failed_deployment_exits_1_with_the_reason() {
    let sandbox = sandbox();
    sandbox
        .on(
            "POST",
            &project_path("/deployments"),
            [Reply::created(queued(13))],
        )
        .get(&deployment_path(13, ""), [Reply::ok(failed_deployment(13))])
        .get(
            &deployment_path(13, "/logs"),
            [Reply::new(
                200,
                cursor_page(vec![build_line(1, "npm run build")], None),
            )],
        );
    let output = sandbox.run(&["deploy", PROJECT, "--quiet"]);
    assert_snapshot!(output.transcript());

    let output = sandbox.run(&["deploy", PROJECT, "--json"]);
    assert_eq!(output.exit, Some(1));
    // The API's object, and nothing the app could have said: it never started.
    assert_eq!(
        output.json(),
        with(failed_deployment(13), json!({ "app_output": [] }))
    );
    assert_eq!(output.error_json()["error"]["code"], "DEPLOYMENT_FAILED");
}

#[test]
fn a_cancelled_deployment_exits_1() {
    let sandbox = sandbox();
    let cancelled = with(
        running_deployment(13, "cancelled"),
        json!({ "cancelled_at": "2026-12-22T03:02:00+00:00" }),
    );
    sandbox
        .on(
            "POST",
            &project_path("/deployments"),
            [Reply::created(queued(13))],
        )
        .get(&deployment_path(13, ""), [Reply::ok(cancelled)]);
    let output = sandbox.run(&["deploy", PROJECT, "-q"]);
    assert_eq!(output.exit, Some(1));
    assert!(output.stderr.contains("dibatalkan"));
}

#[test]
fn a_final_status_from_a_newer_api_ends_the_follow() {
    let sandbox = sandbox();
    let superseded = with(deployment(13), json!({ "status": "superseded" }));
    sandbox
        .on(
            "POST",
            &project_path("/deployments"),
            [Reply::created(queued(13))],
        )
        .get(
            &deployment_path(13, ""),
            [Reply::ok(superseded).unchecked()],
        );
    assert_eq!(sandbox.run(&["deploy", PROJECT, "-q"]).exit, Some(1));
}

#[test]
fn deploy_options_reach_the_api() {
    let sandbox = sandbox();
    sandbox.on(
        "POST",
        &project_path("/deployments"),
        [Reply::created(queued(13))],
    );
    let args = [
        "deploy",
        PROJECT,
        "--commit",
        "ABCDEF1",
        "--force-build",
        "--no-follow",
    ];
    let output = sandbox.run(&args);
    assert_eq!(output.exit, Some(0));
    assert!(output.stdout.contains("#13"));
    assert_eq!(output.sleeps, []);
    let first = sandbox.run(&[&args[..], &["--json"]].concat());
    assert_eq!(first.json(), queued(13));

    let sent = sandbox.seen_on("POST", &project_path("/deployments"));
    assert_eq!(
        sent[0].body,
        json!({ "branch": "main", "commit_sha": "abcdef1", "force_build": true })
    );
    // Two commands, two keys.
    assert_ne!(
        sent[0].headers["idempotency-key"],
        sent[1].headers["idempotency-key"]
    );
}

#[test]
fn a_retried_deploy_keeps_its_idempotency_key() {
    let sandbox = sandbox();
    let github = json!({ "message": "GitHub sedang bermasalah.", "code": "GITHUB_UNAVAILABLE" });
    sandbox.on(
        "POST",
        &project_path("/deployments"),
        [
            Reply::new(503, github),
            Reply::error(502, "Bad Gateway").unchecked(),
            Reply::created(queued(13)),
        ],
    );
    let output = sandbox.run(&["deploy", PROJECT, "--no-follow"]);
    assert_eq!(output.exit, Some(0), "{}", output.transcript());
    let sent = sandbox.seen_on("POST", &project_path("/deployments"));
    assert_eq!(sent.len(), 3);
    assert!(
        sent.iter()
            .all(|seen| seen.headers["idempotency-key"] == sent[0].headers["idempotency-key"])
    );
}

#[test]
fn without_logs_read_only_the_stages_are_shown() {
    let sandbox = sandbox();
    let missing = json!({
        "message": "Token ini tidak punya izin logs:read.",
        "code": "TOKEN_SCOPE_MISSING",
        "required_scopes": ["logs:read"]
    });
    sandbox
        .on(
            "POST",
            &project_path("/deployments"),
            [Reply::created(queued(13))],
        )
        .get(
            &deployment_path(13, ""),
            [
                Reply::ok(running_deployment(13, "building")),
                Reply::ok(live_deployment(13)),
            ],
        )
        .get(
            &deployment_path(13, "/events"),
            [Reply::new(200, cursor_page(vec![], None))],
        )
        .get(&deployment_path(13, "/logs"), [Reply::new(403, missing)]);
    let output = sandbox.run(&["deploy", PROJECT]);
    assert_eq!(output.exit, Some(0), "{}", output.transcript());
    assert!(output.stderr.contains("logs:read"));
    assert_eq!(
        sandbox.seen_on("GET", &deployment_path(13, "/logs")).len(),
        1
    );
}

#[test]
fn losing_the_server_while_following_says_the_deployment_goes_on() {
    let sandbox = sandbox();
    sandbox
        .on(
            "POST",
            &project_path("/deployments"),
            [Reply::created(queued(13))],
        )
        .get(
            &deployment_path(13, ""),
            [Reply::error(500, "Server Error").unchecked()],
        );
    let output = sandbox.run(&["deploy", PROJECT, "-q"]);
    assert_eq!(output.exit, Some(1));
    assert!(
        output.stderr.contains("tetap berjalan"),
        "{}",
        output.stderr
    );
    let waited: Duration = output.sleeps.iter().sum();
    assert!(waited > Duration::from_secs(5 * 60) && waited < Duration::from_secs(6 * 60));

    let output = sandbox.run(&["deploy", PROJECT, "--json"]);
    let error = &output.error_json()["error"];
    assert_eq!(error["code"], "FOLLOW_INTERRUPTED");
    assert_eq!(
        error["details"],
        json!({ "deployment_id": deployment_id(13), "deployment_sequence": 13 })
    );
}

#[test]
fn redeploy_sends_the_live_commit() {
    let sandbox = sandbox();
    sandbox
        .get(&deployment_path(12, ""), [Reply::ok(live_deployment(12))])
        .on(
            "POST",
            &project_path("/deployments"),
            [Reply::created(queued(13))],
        );
    assert_eq!(
        sandbox.run(&["redeploy", PROJECT, "--no-follow"]).exit,
        Some(0)
    );
    assert_eq!(
        sandbox.seen_on("POST", &project_path("/deployments"))[0].body,
        json!({ "branch": "main", "commit_sha": commit(12) })
    );
}

#[test]
fn redeploy_without_a_live_deployment_explains_itself() {
    let sandbox = Sandbox::new();
    sandbox.get(
        &project_path(""),
        [Reply::ok(with(
            project(),
            json!({ "active_deployment_id": null }),
        ))],
    );
    let output = sandbox.run(&["redeploy", PROJECT, "--json"]);
    assert_eq!(output.exit, Some(1));
    assert_eq!(output.error_json()["error"]["code"], "NO_ACTIVE_DEPLOYMENT");
}

#[test]
fn deployments_lists_the_newest_up_to_the_limit() {
    let sandbox = sandbox();
    let rolled_back = with(
        live_deployment(14),
        json!({
            "trigger": "rollback",
            "rollback": { "target_deployment_id": deployment_id(12), "target_sequence": 12 },
            "triggered_by": { "kind": "user", "name": "Rina", "user_id": 7 }
        }),
    );
    let first = vec![rolled_back.clone(), failed_deployment(13)];
    let second = vec![deployment(12), deployment(11)];
    sandbox.get(
        &project_path("/deployments"),
        [
            Reply::new(200, page(first.clone(), 1, 2)),
            Reply::new(200, page(second.clone(), 2, 2)),
            Reply::new(200, page(first, 1, 2)),
            Reply::new(200, page(second, 2, 2)),
        ],
    );
    assert_snapshot!(
        sandbox
            .run(&["deployments", PROJECT, "-n", "3"])
            .transcript()
    );
    assert_eq!(
        sandbox
            .run(&["deployments", PROJECT, "-n", "3", "--json"])
            .json(),
        json!([rolled_back, failed_deployment(13), deployment(12)])
    );
}

/// 12 is live; 11 failed and cannot be a target; 10 is the answer.
fn rollback_sandbox() -> Sandbox {
    let sandbox = sandbox();
    sandbox
        .get(&deployment_path(12, ""), [Reply::ok(live_deployment(12))])
        .get(
            &project_path("/deployments"),
            [Reply::new(
                200,
                page(
                    vec![
                        deployment(13),
                        live_deployment(12),
                        failed_deployment(11),
                        deployment(10),
                        deployment(9),
                    ],
                    1,
                    1,
                ),
            )],
        )
        .on(
            "POST",
            &deployment_path(10, "/rollback"),
            [Reply::created(queued(14))],
        );
    sandbox
}

#[test]
fn rollback_asks_and_goes_to_the_previous_good_deployment() {
    let mut sandbox = rollback_sandbox();
    sandbox.stdin_is_terminal = true;
    sandbox.stdin = "y\n".into();
    assert_snapshot!(
        sandbox
            .run(&["rollback", PROJECT, "--no-follow"])
            .transcript()
    );
    let sent = sandbox.seen_on("POST", &deployment_path(10, "/rollback"));
    assert!(sent[0].headers.contains_key("idempotency-key"));
}

#[test]
fn rollback_does_nothing_without_a_clear_yes() {
    let mut sandbox = rollback_sandbox();
    // No terminal to ask on.
    assert_eq!(sandbox.run(&["rollback", PROJECT]).exit, Some(2));
    sandbox.stdin_is_terminal = true;
    for answer in ["\n", "", "t\n", "tidak\n"] {
        sandbox.stdin = answer.into();
        let output = sandbox.run(&["rollback", PROJECT]);
        assert_eq!(output.exit, Some(2), "{answer:?}");
        assert!(output.stderr.contains("Rollback dibatalkan"));
        assert!(!output.stderr.contains("Gagal"), "{}", output.stderr);
    }
    assert!(sandbox.seen().iter().all(|seen| seen.method == "GET"));
}

#[test]
fn rollback_only_mentions_auto_deploy_when_it_is_on() {
    let paused = json!({ "auto_deploy_pause": {
        "paused_at": "2026-12-22T03:00:00+00:00", "reason": "rollback",
        "deployment_id": null, "deployment_sequence": null, "held_push_count": 0
    }});
    for off in [json!({ "auto_deploy": false }), paused] {
        let mut sandbox = Sandbox::new();
        sandbox.stdin_is_terminal = true;
        sandbox
            .get(&project_path(""), [Reply::ok(with(project(), off))])
            .get(
                &project_path("/deployments"),
                [Reply::new(200, page(vec![deployment(8)], 1, 1))],
            );
        let output = sandbox.run(&["rollback", PROJECT, "8"]);
        assert!(output.stderr.contains("Rollback Toko Kopi"));
        assert!(!output.stderr.contains("Auto-deploy"), "{}", output.stderr);
    }
}

#[test]
fn an_unknown_deployment_id_points_to_the_history() {
    let sandbox = sandbox();
    sandbox.get(
        &deployment_path(8, ""),
        [Reply::error(404, "Data tidak ditemukan.")],
    );
    let output = sandbox.run(&["rollback", PROJECT, &deployment_id(8), "--yes"]);
    assert_eq!(output.exit, Some(5));
    assert!(
        output.stderr.contains("`sakala deployments`"),
        "{}",
        output.stderr
    );
}

#[test]
fn rollback_after_a_rollback_goes_further_back() {
    let sandbox = sandbox();
    let active = with(
        live_deployment(12),
        json!({
            "trigger": "rollback",
            "rollback": { "target_deployment_id": deployment_id(10), "target_sequence": 10 }
        }),
    );
    sandbox
        .get(&deployment_path(12, ""), [Reply::ok(active.clone())])
        .get(&deployment_path(10, ""), [Reply::ok(deployment(10))])
        .get(
            &project_path("/deployments"),
            [Reply::new(
                200,
                page(
                    vec![active, deployment(11), deployment(10), deployment(9)],
                    1,
                    1,
                ),
            )],
        )
        .on(
            "POST",
            &deployment_path(9, "/rollback"),
            [Reply::created(queued(13))],
        );
    let output = sandbox.run(&["rollback", PROJECT, "--yes", "--no-follow"]);
    assert_eq!(output.exit, Some(0), "{}", output.transcript());
}

#[test]
fn rollback_accepts_a_number_and_shows_why_it_is_refused() {
    let sandbox = sandbox();
    sandbox
        .get(
            &project_path("/deployments"),
            [Reply::new(200, page(vec![deployment(8)], 1, 1))],
        )
        .on(
            "POST",
            &deployment_path(8, "/rollback"),
            [Reply::new(
                409,
                json!({
                    "message": "Deployment ini tidak bisa dijadikan tujuan rollback.",
                    "code": "DEPLOYMENT_NOT_ROLLBACK_TARGET",
                    "reason": "branch_changed"
                }),
            )
            .unchecked()],
        );
    let output = sandbox.run(&["rollback", PROJECT, "#8", "--yes", "--json"]);
    assert_eq!(output.exit, Some(1));
    assert_eq!(
        output.error_json(),
        json!({ "error": {
            "code": "DEPLOYMENT_NOT_ROLLBACK_TARGET",
            "message": "Deployment ini tidak bisa dijadikan tujuan rollback.",
            "http_status": 409,
            "details": { "reason": "branch_changed" }
        }})
    );
    assert_eq!(
        sandbox.seen_on("GET", &project_path("/deployments"))[0].query["search"],
        "8"
    );
    for (wrong, exit) in [("abc", 2), ("0", 2), ("99", 5)] {
        let output = sandbox.run(&["rollback", PROJECT, wrong, "--yes"]);
        assert_eq!(output.exit, Some(exit), "{wrong}");
    }
}

#[test]
fn an_outage_while_following_is_waited_out() {
    let sandbox = sandbox();
    let down = Reply::error(503, "Service Unavailable").unchecked();
    // Each round tries four times: this is three failed rounds.
    let mut replies = vec![Reply::ok(running_deployment(13, "building"))];
    replies.extend(std::iter::repeat_n(down, 12));
    replies.push(Reply::ok(live_deployment(13)));
    sandbox
        .on(
            "POST",
            &project_path("/deployments"),
            [Reply::created(queued(13))],
        )
        .get(&deployment_path(13, ""), replies)
        .get(
            &deployment_path(13, "/events"),
            [Reply::new(200, cursor_page(vec![], None))],
        )
        .get(
            &deployment_path(13, "/logs"),
            [Reply::new(
                200,
                cursor_page(vec![build_line(1, "npm ci")], None),
            )],
        );
    let output = sandbox.run(&["deploy", PROJECT]);
    assert_eq!(output.exit, Some(0), "{}", output.transcript());
    assert_eq!(output.stdout.matches("npm ci").count(), 1);
    assert_eq!(output.stderr.matches("Server belum menjawab").count(), 1);
}

fn rolled_back(base: Value, target: i64) -> Value {
    with(
        base,
        json!({
            "trigger": "rollback",
            "rollback": {
                "target_deployment_id": deployment_id(target), "target_sequence": target
            }
        }),
    )
}

/// 10 good, 11 bad, 12 back to 10, 13 bad, 14 back to 12. 14 runs the version of
/// 10, so the previous one is 9 and never the bad 11.
#[test]
fn rollback_looks_through_a_chain_of_rollbacks() {
    let sandbox = Sandbox::new();
    let active = rolled_back(live_deployment(14), 12);
    let middle = rolled_back(deployment(12), 10);
    let history = vec![
        active.clone(),
        deployment(13),
        middle.clone(),
        deployment(11),
        deployment(10),
        deployment(9),
    ];
    sandbox
        .get(
            &project_path(""),
            [Reply::ok(with(
                project(),
                json!({ "active_deployment_id": deployment_id(14) }),
            ))],
        )
        .get(&deployment_path(14, ""), [Reply::ok(active)])
        .get(&deployment_path(12, ""), [Reply::ok(middle)])
        .get(&deployment_path(10, ""), [Reply::ok(deployment(10))])
        .get(
            &project_path("/deployments"),
            [Reply::new(200, page(history, 1, 1))],
        )
        .on(
            "POST",
            &deployment_path(9, "/rollback"),
            [Reply::created(queued(15))],
        );
    let output = sandbox.run(&["rollback", PROJECT, "--yes", "--no-follow"]);
    assert_eq!(output.exit, Some(0), "{}", output.transcript());
}

#[test]
fn rollback_from_a_deleted_target_asks_for_a_number() {
    let sandbox = sandbox();
    let active = with(
        rolled_back(live_deployment(12), 10),
        json!({ "rollback": { "target_deployment_id": null, "target_sequence": null } }),
    );
    sandbox.get(&deployment_path(12, ""), [Reply::ok(active)]);
    let output = sandbox.run(&["rollback", PROJECT, "--yes", "--json"]);
    assert_eq!(output.exit, Some(1));
    assert_eq!(output.error_json()["error"]["code"], "NO_ROLLBACK_TARGET");
}

#[test]
fn rollback_takes_a_lone_number_when_the_project_is_in_the_environment() {
    let mut sandbox = sandbox();
    sandbox.env.insert("SAKALA_PROJECT".into(), PROJECT.into());
    sandbox
        .get(
            &project_path("/deployments"),
            [Reply::new(200, page(vec![deployment(8)], 1, 1))],
        )
        .on(
            "POST",
            &deployment_path(8, "/rollback"),
            [Reply::created(queued(13))],
        );
    let output = sandbox.run(&["rollback", "8", "--yes", "--no-follow"]);
    assert_eq!(output.exit, Some(0), "{}", output.transcript());
}

#[test]
fn a_broken_log_endpoint_does_not_hide_the_result() {
    let sandbox = sandbox();
    sandbox
        .on(
            "POST",
            &project_path("/deployments"),
            [Reply::created(queued(13))],
        )
        .get(&deployment_path(13, ""), [Reply::ok(live_deployment(13))])
        .get(
            &deployment_path(13, "/events"),
            [Reply::new(200, cursor_page(vec![], None))],
        )
        .get(
            &deployment_path(13, "/logs"),
            [Reply::error(500, "Server Error").unchecked()],
        );
    let output = sandbox.run(&["deploy", PROJECT]);
    assert_eq!(output.exit, Some(0), "{}", output.transcript());
    assert!(output.stdout.contains("berhasil"));
    assert!(output.stderr.contains("Baris log terakhir"));
}

#[test]
fn a_crash_at_startup_is_explained_in_every_form_of_output() {
    let sandbox = sandbox();
    let mut newest_first = crash_log();
    newest_first.reverse();
    let silent_worker = vec![with(
        build_line(3, "The application wrote no output before it failed."),
        json!({ "process": "queue", "stream": "system" }),
    )];
    let missing = json!({
        "message": "Token ini tidak punya izin logs:read.",
        "code": "TOKEN_SCOPE_MISSING",
        "required_scopes": ["logs:read"]
    });
    sandbox
        .on(
            "POST",
            &project_path("/deployments"),
            [Reply::created(queued(13))],
        )
        .get(
            &deployment_path(13, ""),
            [Reply::ok(crashed_deployment(13))],
        )
        .get(
            &deployment_path(13, "/events"),
            [Reply::new(200, cursor_page(vec![], None))],
        )
        .get(
            &deployment_path(13, "/logs"),
            [
                Reply::new(200, cursor_page(crash_log(), None)),
                Reply::new(200, cursor_page(newest_first, None)),
                Reply::new(200, cursor_page(silent_worker, None)),
                Reply::new(403, missing),
            ],
        );
    assert_snapshot!(sandbox.run(&["deploy", PROJECT]).transcript());

    let output = sandbox.run(&["deploy", PROJECT, "--json"]);
    assert_eq!(output.exit, Some(1));
    assert_eq!(
        output.json(),
        with(
            crashed_deployment(13),
            json!({ "app_output": [crash_reason()] })
        )
    );
    // The agent's remarks about a worker are not the worker's output.
    let output = sandbox.run(&["deploy", PROJECT, "--json"]);
    assert_eq!(output.json()["app_output"], json!([]));
    // Not readable is not the same as nothing said, and never hides the result.
    let output = sandbox.run(&["deploy", PROJECT, "--json"]);
    assert_eq!(output.exit, Some(1));
    assert_eq!(
        output.json(),
        with(crashed_deployment(13), json!({ "app_output": null }))
    );
}

#[test]
fn deployments_points_to_the_log_when_the_newest_failed() {
    let sandbox = sandbox();
    let history = |items| Reply::new(200, page(items, 1, 1));
    sandbox.get(
        &project_path("/deployments"),
        [
            history(vec![crashed_deployment(13), deployment(12)]),
            history(vec![live_deployment(14), crashed_deployment(13)]),
        ],
    );
    let output = sandbox.run(&["deployments", PROJECT]);
    let command = format!("`sakala logs {PROJECT} --build --deployment 13`");
    assert!(output.stderr.contains(&command), "{}", output.stderr);
    assert_eq!(sandbox.run(&["deployments", PROJECT]).stderr, "");
}
