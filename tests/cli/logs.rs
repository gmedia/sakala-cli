use std::time::Duration;

use insta::assert_snapshot;
use serde_json::{Value, json};

use crate::support::fixtures::{
    PROJECT, build_line, cursor_page, deployment, deployment_id, deployment_path, live_deployment,
    page, project, project_path, running_deployment, runtime_line, runtime_page, with,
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
    sandbox.get(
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
