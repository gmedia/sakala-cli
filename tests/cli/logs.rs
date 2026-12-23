use std::time::Duration;

use insta::assert_snapshot;
use serde_json::{Value, json};

use crate::support::fixtures::{
    PROJECT, build_line, crash_log, crash_reason, crashed_deployment, cursor_page, deployment,
    deployment_id, deployment_path, live_deployment, page, project, project_path,
    project_without_a_live_deployment, running_deployment, runtime_line, runtime_page, with,
};
use crate::support::{Reply, Sandbox};

const UNTIL: &str = "2026-12-22T03:10:00.000000Z";

fn runtime() -> String {
    project_path("/runtime-logs")
}

fn messages(ndjson: &str) -> Vec<String> {
    ndjson
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap()["message"].to_string())
        .collect()
}

#[test]
fn runtime_logs_are_printed_oldest_first() {
    let sandbox = Sandbox::new();
    let error = with(
        runtime_line(3, "2026-12-22T03:00:02.000000Z", "ECONNREFUSED"),
        json!({ "stream": "stderr", "process": "worker" }),
    );
    let lines = vec![
        error,
        runtime_line(
            2,
            "2026-12-22T03:00:01.000000Z",
            "\u{1b}[31mGET\u{1b}[0m /\r",
        ),
        runtime_line(1, "2026-12-22T03:00:00.000000Z", "mulai"),
    ];
    sandbox.get(
        &runtime(),
        [Reply::new(200, runtime_page(lines, None, UNTIL))],
    );
    assert_snapshot!(sandbox.run(&["logs", PROJECT]).transcript());
}

#[test]
fn filters_reach_the_api() {
    let sandbox = Sandbox::new();
    sandbox
        .get(
            &runtime(),
            [Reply::new(200, runtime_page(vec![], None, UNTIL))],
        )
        .get(
            &project_path("/deployments"),
            [Reply::new(200, page(vec![deployment(12)], 1, 1))],
        );
    let output = sandbox.run(&[
        "logs",
        PROJECT,
        "--since",
        "1h",
        "--search",
        "100% & _x",
        "--process",
        "web",
        "--stream",
        "stderr",
        "--deployment",
        "12",
        "-n",
        "7",
    ]);
    assert_eq!((output.exit, output.stdout.as_str()), (Some(0), ""));
    let query = &sandbox.seen_on("GET", &runtime())[0].query;
    for (name, value) in [
        ("since", "2026-12-22T02:10:00Z"),
        ("q", "100% & _x"),
        ("process", "web"),
        ("stream", "stderr"),
        ("deployment_id", &deployment_id(12)),
        ("per_page", "7"),
    ] {
        assert_eq!(query[name], value, "{name}");
    }
}

#[test]
fn a_limit_above_one_page_follows_the_cursor() {
    let sandbox = Sandbox::new();
    let batch = |from: i64, to: i64| -> Vec<Value> {
        (from..=to)
            .rev()
            .map(|id| runtime_line(id, "2026-12-22T03:00:00.000000Z", &format!("baris {id}")))
            .collect()
    };
    sandbox.get(
        &runtime(),
        [
            Reply::new(200, runtime_page(batch(201, 400), Some("lama"), UNTIL)),
            Reply::new(200, runtime_page(batch(1, 200), None, UNTIL)),
        ],
    );
    let output = sandbox.run(&["logs", PROJECT, "-n", "250", "--json"]);
    let lines = output.json();
    assert_eq!(lines.as_array().unwrap().len(), 250);
    assert_eq!(
        (&lines[0]["id"], &lines[249]["id"]),
        (&json!(151), &json!(400))
    );
    assert_eq!(sandbox.seen()[1].query["cursor"], "lama");
}

#[test]
fn following_shows_each_line_once_even_when_it_arrives_late() {
    let mut sandbox = Sandbox::new();
    sandbox.stop_after_sleeps = Some(4);
    let one = runtime_line(11, "2026-12-22T03:09:50.000000Z", "satu");
    let two = runtime_line(12, "2026-12-22T03:09:55.000000Z", "dua");
    let four = runtime_line(14, "2026-12-22T03:10:04.000000Z", "empat");
    // Stored after "empat" although it was written before it.
    let three = runtime_line(15, "2026-12-22T03:10:01.000000Z", "tiga");
    let old = runtime_line(10, "2026-12-22T03:09:49.000000Z", "di luar --limit");
    sandbox.get(
        &runtime(),
        [
            Reply::new(
                200,
                runtime_page(vec![two.clone(), one.clone()], Some("lama"), UNTIL),
            ),
            Reply::new(
                200,
                runtime_page(
                    vec![four.clone(), two.clone(), one.clone(), old.clone()],
                    None,
                    "2026-12-22T03:10:05.000000Z",
                ),
            ),
            Reply::new(
                200,
                runtime_page(
                    vec![four, three, two, one, old],
                    None,
                    "2026-12-22T03:10:10.000000Z",
                ),
            ),
        ],
    );
    let output = sandbox.run(&["logs", PROJECT, "--follow", "-n", "2", "--json"]);
    assert_eq!(output.exit, None);
    assert_eq!(
        messages(&output.stdout),
        [r#""satu""#, r#""dua""#, r#""empat""#, r#""tiga""#]
    );
    assert_eq!(output.sleeps, [Duration::from_secs(5); 4]);
    // By the server's clock, a minute before the previous window ended.
    let since: Vec<_> = sandbox.seen()[1..]
        .iter()
        .map(|seen| seen.query["since"].clone())
        .collect();
    assert_eq!(
        since,
        [
            "2026-12-22T03:09:00Z",
            "2026-12-22T03:09:05Z",
            "2026-12-22T03:09:10Z"
        ]
    );
}

#[test]
fn runtime_logs_turned_off_and_too_broad_searches_are_explained() {
    let sandbox = Sandbox::new();
    sandbox.get(&project_path(""), [Reply::ok(project())]).get(
        &runtime(),
        [
            Reply::error(404, "Data tidak ditemukan."),
            Reply::new(
                422,
                json!({
                    "message": "Pencarian terlalu luas.",
                    "code": "LOG_SEARCH_TOO_BROAD",
                    "suggested_window_hours": 6
                }),
            ),
        ],
    );
    let output = sandbox.run(&["logs", PROJECT]);
    assert_eq!(output.exit, Some(5));
    assert!(output.stderr.contains("--build"));
    let output = sandbox.run(&["logs", PROJECT, "--search", "x"]);
    assert_eq!(output.exit, Some(1));
    assert!(output.stderr.contains("--since 6h"), "{}", output.stderr);
}

#[test]
fn build_logs_of_the_latest_deployment() {
    let sandbox = Sandbox::new();
    sandbox.get(&project_path(""), [Reply::ok(project())]).get(
        &deployment_path(12, "/logs"),
        [Reply::new(
            200,
            cursor_page(
                vec![build_line(2, "npm run build"), build_line(1, "npm ci")],
                None,
            ),
        )],
    );
    let output = sandbox.run(&["logs", PROJECT, "--build"]);
    assert_eq!(output.exit, Some(0));
    let (ci, build) = (
        output.stdout.find("npm ci").unwrap(),
        output.stdout.find("npm run build").unwrap(),
    );
    assert!(ci < build);
    assert_eq!(sandbox.seen()[1].query["order"], "desc");
    assert_eq!(sandbox.seen()[1].query["source"], "build");
}

fn printed_by_the_app(sequence: i64) -> Value {
    build_line(sequence, &format!("[runtime] tik {sequence}"))
}

/// An API that does not know `source` answers with everything.
#[test]
fn an_older_api_does_not_bury_the_build_log_under_the_app() {
    let sandbox = Sandbox::new();
    let job = with(build_line(204, "laporan"), json!({ "process": "job" }));
    let worker = with(printed_by_the_app(203), json!({ "process": "worker" }));
    let chatty = |from: i64, to: i64| (from..=to).rev().map(printed_by_the_app);
    sandbox.get(&project_path(""), [Reply::ok(project())]).get(
        &deployment_path(12, "/logs"),
        [
            Reply::new(
                200,
                cursor_page(vec![printed_by_the_app(205), job, worker], Some("a")),
            ),
            Reply::new(200, cursor_page(chatty(5, 202).collect(), Some("b"))),
            Reply::new(
                200,
                cursor_page(
                    vec![
                        printed_by_the_app(4),
                        build_line(3, "[docker-run] 9df2"),
                        build_line(2, "npm run build"),
                        build_line(1, "npm ci"),
                    ],
                    None,
                ),
            ),
        ],
    );
    let output = sandbox.run(&["logs", PROJECT, "--build", "-n", "3", "--json"]);
    let lines = output.json();
    let shown: Vec<_> = lines.as_array().unwrap().iter().collect();
    assert_eq!(shown.len(), 3, "{}", output.transcript());
    assert_eq!(shown[0]["message"], "npm ci");
    assert_eq!(shown[2]["message"], "[docker-run] 9df2");
    // As large as allowed: the build can be far behind the app.
    let sizes: Vec<_> = sandbox
        .seen_on("GET", &deployment_path(12, "/logs"))
        .iter()
        .map(|seen| seen.query["per_page"].clone())
        .collect();
    assert_eq!(sizes, ["200", "200", "200"]);
}

#[test]
fn following_a_build_leaves_out_the_app_on_an_older_api() {
    let sandbox = Sandbox::new();
    sandbox
        .get(&project_path(""), [Reply::ok(project())])
        .get(&deployment_path(12, ""), [Reply::ok(live_deployment(12))])
        .get(
            &deployment_path(12, "/logs"),
            [Reply::new(
                200,
                cursor_page(
                    vec![
                        build_line(1, "npm ci"),
                        printed_by_the_app(2),
                        build_line(3, "selesai"),
                    ],
                    None,
                ),
            )],
        );
    let output = sandbox.run(&["logs", PROJECT, "--build", "-f", "--json"]);
    assert_eq!(messages(&output.stdout), [r#""npm ci""#, r#""selesai""#]);
    let query = &sandbox.seen_on("GET", &deployment_path(12, "/logs"))[0].query;
    assert_eq!(query["source"], "build");
}

/// Asked for by name, a process is what the user wants to read.
#[test]
fn build_logs_of_one_process_are_not_filtered_again() {
    let sandbox = Sandbox::new();
    let job = with(
        build_line(9, "laporan terkirim"),
        json!({ "process": "job" }),
    );
    sandbox.get(&project_path(""), [Reply::ok(project())]).get(
        &deployment_path(12, "/logs"),
        [Reply::new(200, cursor_page(vec![job], None))],
    );
    let output = sandbox.run(&["logs", PROJECT, "--build", "--process", "job"]);
    assert!(output.stdout.contains("laporan terkirim"));
    let query = &sandbox.seen_on("GET", &deployment_path(12, "/logs"))[0].query;
    assert_eq!(query["process"], "job");
    assert!(!query.contains_key("source"));
    sandbox.run(&["logs", PROJECT, "--build", "--process", "web"]);
    let query = &sandbox.seen_on("GET", &deployment_path(12, "/logs"))[1].query;
    assert_eq!(query["source"], "build");
}

#[test]
fn following_a_build_ends_with_it() {
    let sandbox = Sandbox::new();
    sandbox
        .get(
            &project_path("/deployments"),
            [Reply::new(200, page(vec![deployment(12)], 1, 1))],
        )
        .get(
            &deployment_path(12, ""),
            [
                Reply::ok(running_deployment(12, "building")),
                Reply::ok(live_deployment(12)),
            ],
        )
        .get(
            &deployment_path(12, "/logs"),
            [
                Reply::new(200, cursor_page(vec![build_line(1, "npm ci")], None)),
                Reply::new(
                    200,
                    cursor_page(
                        vec![build_line(1, "npm ci"), build_line(2, "selesai")],
                        None,
                    ),
                ),
            ],
        );
    let output = sandbox.run(&[
        "logs",
        PROJECT,
        "--build",
        "--deployment",
        "12",
        "-f",
        "--json",
    ]);
    assert_eq!(output.exit, Some(0));
    assert_eq!(messages(&output.stdout), [r#""npm ci""#, r#""selesai""#]);
    assert_eq!(output.sleeps, [Duration::from_secs(2)]);
}

#[test]
fn runtime_filters_do_not_apply_to_build_logs() {
    let sandbox = Sandbox::new();
    for option in [["--since", "1h"], ["--search", "x"], ["--stream", "stdout"]] {
        let output = sandbox.run(&["logs", PROJECT, "--build", option[0], option[1]]);
        assert_eq!(output.exit, Some(2), "{option:?}");
    }
    assert!(sandbox.seen().is_empty());
}

#[test]
fn following_never_reaches_past_since_and_outlasts_an_outage() {
    let mut sandbox = Sandbox::new();
    sandbox.stop_after_sleeps = Some(6);
    let mut first = runtime_page(vec![], None, UNTIL);
    first["meta"]["window"]["since"] = json!("2026-12-22T03:09:55.000000Z");
    let line = runtime_line(20, "2026-12-22T03:10:03.000000Z", "baru");
    let mut replies = vec![Reply::new(200, first)];
    let down = Reply::error(502, "Bad Gateway").unchecked();
    replies.extend(std::iter::repeat_n(down, 4));
    replies.push(Reply::new(200, runtime_page(vec![line], None, UNTIL)));
    sandbox.get(&runtime(), replies);
    let output = sandbox.run(&["logs", PROJECT, "-f", "--since", "5s"]);
    assert_eq!(output.exit, None, "{}", output.transcript());
    assert_eq!(output.stdout.matches("baru").count(), 1);
    assert!(output.stderr.contains("Server belum menjawab"));
    for seen in &sandbox.seen()[1..] {
        assert_eq!(seen.query["since"], "2026-12-22T03:09:55Z");
    }
}

/// What the API answers to `source=build` (first) and without it (second),
/// newest first.
fn crash_pages() -> [Reply; 2] {
    let newest_first = |lines: Vec<Value>| {
        let lines = lines.into_iter().rev().collect();
        Reply::new(200, cursor_page(lines, None))
    };
    let mut build = crash_log();
    build.retain(|line| *line != crash_reason());
    [newest_first(build), newest_first(crash_log())]
}

/// With the runtime log search off, this is the only place that has it.
#[test]
fn the_build_log_of_a_crashed_start_includes_what_the_app_said() {
    let sandbox = Sandbox::new();
    let logs = deployment_path(1, "/logs");
    sandbox
        .get(
            &project_path(""),
            [Reply::ok(project_without_a_live_deployment(1))],
        )
        .get(
            &logs,
            [crash_pages(), crash_pages(), crash_pages()].concat(),
        );
    assert_snapshot!(sandbox.run(&["logs", PROJECT, "--build"]).transcript());
    let sources: Vec<_> = sandbox
        .seen_on("GET", &logs)
        .iter()
        .map(|seen| seen.query.get("source").cloned())
        .collect();
    assert_eq!(sources, [Some("build".to_owned()), None]);

    let output = sandbox.run(&["logs", PROJECT, "--build", "--json"]);
    assert_eq!(output.json(), Value::from(crash_log()));
    // A limit counts every line that is shown.
    let output = sandbox.run(&["logs", PROJECT, "--build", "--json", "-n", "2"]);
    assert_eq!(output.json(), Value::from(crash_log().split_off(3)));
}

#[test]
fn a_crash_is_explained_by_an_older_api_and_for_a_worker_too() {
    let sandbox = Sandbox::new();
    let worker = |line| with(line, json!({ "process": "queue" }));
    let job = with(build_line(6, "laporan"), json!({ "process": "job" }));
    let mut lines = vec![
        build_line(1, "npm run build"),
        worker(build_line(
            2,
            "Last application output before the failed start was removed:",
        )),
        worker(build_line(3, "[runtime] redis: connection refused")),
        build_line(4, "Deployment failed."),
    ];
    let expected = Value::from(lines.clone());
    lines.push(job);
    lines.reverse();
    sandbox
        .get(
            &project_path("/deployments"),
            [Reply::new(200, page(vec![crashed_deployment(13)], 1, 1))],
        )
        .get(
            &deployment_path(13, "/logs"),
            [Reply::new(200, cursor_page(lines, None))],
        );
    let output = sandbox.run(&["logs", PROJECT, "--build", "--deployment", "13", "--json"]);
    assert_eq!(output.json(), expected);
}

#[test]
fn following_a_build_that_crashes_ends_with_what_the_app_said() {
    let sandbox = Sandbox::new();
    let mut build = crash_log();
    build.retain(|line| *line != crash_reason());
    let mut all = crash_log();
    all.reverse();
    let script = [
        Reply::new(200, cursor_page(build, None)),
        Reply::new(200, cursor_page(all, None)),
    ];
    sandbox
        .get(
            &project_path("/deployments"),
            [Reply::new(200, page(vec![crashed_deployment(13)], 1, 1))],
        )
        .get(
            &deployment_path(13, ""),
            [Reply::ok(crashed_deployment(13))],
        )
        .get(
            &deployment_path(13, "/logs"),
            [script.clone(), script].concat(),
        );
    let args = ["logs", PROJECT, "--build", "--deployment", "13", "-f"];
    let output = sandbox.run(&args);
    assert_eq!(output.exit, Some(0), "{}", output.transcript());
    assert_eq!(output.stdout.matches("DATABASE_URL").count(), 1);
    assert!(output.stderr.contains("Output terakhir aplikasi"));
    let output = sandbox.run(&[&args[..], &["--json"]].concat());
    let lines = messages(&output.stdout);
    assert_eq!(lines.len(), 5);
    assert_eq!(lines[4], crash_reason()["message"].to_string());
}

/// Without the search, the way to the reason of a crash has to be a command
/// that works.
#[test]
fn runtime_logs_turned_off_point_to_the_log_of_the_same_deployment() {
    let sandbox = Sandbox::new();
    sandbox
        .get(&project_path(""), [Reply::ok(project())])
        .get(
            &project_path("/deployments"),
            [Reply::new(200, page(vec![crashed_deployment(13)], 1, 1))],
        )
        .get(&runtime(), [Reply::error(404, "Data tidak ditemukan.")]);
    let output = sandbox.run(&["logs", PROJECT, "--deployment", "13"]);
    let command = format!("`sakala logs {PROJECT} --build --deployment 13`");
    assert!(output.stderr.contains(&command), "{}", output.stderr);
    let output = sandbox.run(&["logs", PROJECT]);
    let command = format!("`sakala logs {PROJECT} --build`");
    assert!(output.stderr.contains(&command), "{}", output.stderr);
}
