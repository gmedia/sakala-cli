//! What every request has in common.

use std::collections::BTreeSet;
use std::time::Duration;

use serde_json::json;

use crate::support::contract::Contract;
use crate::support::fixtures::{PROJECT, current_token, page, project_path, with};
use crate::support::{Reply, Sandbox, token};

fn too_many(retry_after: &str) -> Reply {
    Reply::error(429, "Too Many Attempts.").header("Retry-After", retry_after)
}

#[test]
fn requests_identify_the_cli() {
    let sandbox = Sandbox::new();
    sandbox.get("/token", [Reply::ok(current_token())]);
    sandbox.run(&["whoami"]);
    let headers = &sandbox.seen()[0].headers;
    assert_eq!(headers["accept"], "application/json");
    assert_eq!(
        headers["user-agent"],
        format!(
            "sakala-cli/{} ({}; {})",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH
        )
    );
    assert!(!headers.contains_key("idempotency-key"));
}

#[test]
fn a_get_waits_for_retry_after() {
    let sandbox = Sandbox::new();
    sandbox.get(
        "/token",
        [
            too_many("7"),
            // Ten seconds after the fake clock's 03:10:07.
            too_many("Tue, 22 Dec 2026 03:10:17 GMT"),
            Reply::ok(current_token()),
        ],
    );
    let output = sandbox.run(&["whoami"]);
    assert_eq!(output.exit, Some(0), "{}", output.transcript());
    assert_eq!(
        output.sleeps,
        [Duration::from_secs(7), Duration::from_secs(10)]
    );
    for wait in ["dalam 7 detik", "dalam 10 detik"] {
        assert!(output.stderr.contains(wait), "{}", output.stderr);
    }
    for silent in ["--quiet", "--json"] {
        let sandbox = Sandbox::new();
        sandbox.get("/token", [too_many("7"), Reply::ok(current_token())]);
        assert_eq!(sandbox.run(&["whoami", silent]).stderr, "");
    }
}

#[test]
fn a_long_wait_the_server_asks_for_is_announced() {
    let sandbox = Sandbox::new();
    let down = || Reply::error(503, "Service Unavailable").unchecked();
    sandbox.get(
        "/token",
        [
            down(),
            down().header("Retry-After", 30),
            Reply::ok(current_token()),
        ],
    );
    let output = sandbox.run(&["whoami"]);
    assert_eq!(output.stderr.matches("Dicoba lagi").count(), 1);
    assert!(output.stderr.contains("30 detik"), "{}", output.stderr);
}

#[test]
fn a_slow_request_says_that_it_is_still_waiting() {
    let slow = || Reply::ok(current_token()).after(Duration::from_millis(1500));
    for (args, notices) in [
        (&["whoami"][..], 1),
        (&["whoami", "--quiet"], 0),
        (&["whoami", "--json"], 0),
    ] {
        let mut sandbox = Sandbox::new();
        sandbox.slow_after = Duration::from_millis(100);
        sandbox.get("/token", [slow()]);
        let output = sandbox.run(args);
        assert_eq!(output.exit, Some(0), "{}", output.transcript());
        let found = output.stderr.matches("masih ditunggu").count();
        assert_eq!(found, notices, "{}", output.stderr);
    }
}

/// `projects` reads three pages here: slow, fast, slow.
#[test]
fn a_server_that_stays_slow_is_mentioned_once() {
    let mut sandbox = Sandbox::new();
    sandbox.slow_after = Duration::from_millis(100);
    let fast = Reply::new(200, page(vec![], 1, 3));
    let slow = fast.clone().after(Duration::from_millis(1000));
    sandbox.get("/projects", [slow.clone(), fast, slow]);
    let output = sandbox.run(&["projects"]);
    assert_eq!(sandbox.seen().len(), 3);
    assert_eq!(output.stderr.matches("masih ditunggu").count(), 1);
}

#[test]
fn a_name_that_does_not_resolve_is_explained() {
    let mut sandbox = Sandbox::new();
    // `.invalid` never resolves (RFC 6761).
    let url = "https://api.sakala.invalid";
    sandbox.env.insert("SAKALA_API_URL".into(), url.into());
    let output = sandbox.run(&["projects"]);
    assert_eq!(output.exit, Some(1));
    assert!(
        output.stderr.contains("Alamat server tidak ditemukan"),
        "{}",
        output.stderr
    );
}

#[test]
fn retries_end_and_the_rate_limit_has_its_own_exit_code() {
    let sandbox = Sandbox::new();
    sandbox.get("/token", [too_many("1")]);
    let output = sandbox.run(&["whoami", "--json"]);
    assert_eq!(output.exit, Some(6));
    assert_eq!(sandbox.seen().len(), 4);
    let error = &output.error_json()["error"];
    assert_eq!(error["http_status"], 429);
    assert_eq!(error["details"], json!({ "retry_after": 1 }));
}

#[test]
fn a_long_retry_after_is_reported_instead_of_waited_for() {
    let sandbox = Sandbox::new();
    sandbox.get("/token", [too_many("900")]);
    let output = sandbox.run(&["whoami"]);
    assert_eq!((output.exit, output.sleeps.len()), (Some(6), 0));
    assert!(output.stderr.contains("900 detik"));
}

#[test]
fn other_client_errors_are_not_repeated() {
    for (status, exit) in [(401, 3), (403, 4), (404, 5), (409, 1), (422, 1)] {
        let sandbox = Sandbox::new();
        sandbox.get("/projects", [Reply::error(status, "Ditolak.").unchecked()]);
        let output = sandbox.run(&["projects"]);
        assert_eq!(output.exit, Some(exit), "{status}");
        assert_eq!(sandbox.seen().len(), 1);
    }
}

/// Laravel's own sentence, for a viewer or a project of another workspace.
#[test]
fn a_refusal_without_a_code_is_explained_in_indonesian() {
    let sandbox = Sandbox::new();
    sandbox.on(
        "POST",
        &project_path("/environment-variables"),
        [Reply::error(403, "This action is unauthorized.")],
    );
    sandbox.get(
        &project_path("/environment-variables"),
        [Reply::new(200, json!({ "data": [] }))],
    );
    let output = sandbox.run(&["env", "set", PROJECT, "A=1"]);
    assert_eq!(output.exit, Some(4));
    assert!(!output.stderr.contains("unauthorized"), "{}", output.stderr);
    assert!(output.stderr.contains("Peran"), "{}", output.stderr);
    assert!(output.stderr.contains("workspace lain"));
    assert!(output.stderr.contains("sakala whoami"));

    let output = sandbox.run(&["env", "set", PROJECT, "A=1", "--json"]);
    let error = &output.error_json()["error"];
    assert_eq!(error["http_status"], 403);
    assert_eq!(error["code"], json!(null));

    // One that says something of its own stays.
    let sandbox = Sandbox::new();
    let reason = "Repository GitHub ini tidak tersedia untuk akunmu.";
    sandbox.get("/projects", [Reply::error(403, reason)]);
    assert!(sandbox.run(&["projects"]).stderr.contains(reason));
}

#[test]
fn redirects_are_not_followed() {
    let sandbox = Sandbox::new();
    let elsewhere = Sandbox::new();
    for status in [301, 302, 303, 307, 308] {
        sandbox.get(
            "/projects",
            [Reply::error(status, "Pindah")
                .header(
                    "Location",
                    format!("{}/api/token/v1/projects", elsewhere.url()),
                )
                .unchecked()],
        );
        let output = sandbox.run(&["projects"]);
        assert_eq!(output.exit, Some(1), "{}", output.transcript());
        assert!(output.stderr.contains("mengalihkan"));
    }
    assert!(elsewhere.seen().is_empty());
}

#[test]
fn a_body_that_is_not_from_the_api_is_named_as_such() {
    let sandbox = Sandbox::new();
    sandbox.get("/token", [Reply::new(200, json!("<html>")).unchecked()]);
    let output = sandbox.run(&["whoami"]);
    assert_eq!(output.exit, Some(1));
    assert!(output.stderr.contains("bukan jawaban API Sakala"));
}

/// `Sandbox::run` also fails any test whose output holds the token.
#[test]
fn a_server_that_echoes_the_token_does_not_get_it_printed() {
    let echo = token();
    // Control characters inside it, which cleaning removes again.
    let split = format!("{}\u{1b}[0m{}", &echo[..20], &echo[20..]);
    let sandbox = Sandbox::new();
    let named = with(
        current_token(),
        json!({ "name": echo, "scopes": [split], echo.as_str(): 1 }),
    );
    sandbox.get("/token", [Reply::ok(named).unchecked()]);
    for args in [&["whoami"][..], &["whoami", "--json"]] {
        let output = sandbox.run(args);
        assert_eq!(output.exit, Some(0));
        assert!(output.stdout.contains("[disamarkan]"));
    }

    let sandbox = Sandbox::new();
    sandbox.get(
        "/token",
        [
            Reply::error(403, &format!("Token {echo} ditolak")).unchecked(),
            Reply::error(403, &format!("Token {split} ditolak")).unchecked(),
            Reply::error(302, "x")
                .header("Location", format!("/?t={echo}"))
                .unchecked(),
        ],
    );
    for _ in 0..3 {
        assert!(sandbox.run(&["whoami"]).stderr.contains("[disamarkan]"));
    }
}

#[test]
fn a_dead_server_is_retried_and_then_reported() {
    let mut sandbox = Sandbox::new();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let url = format!("http://127.0.0.1:{port}");
    sandbox.env.insert("SAKALA_API_URL".into(), url);
    let output = sandbox.run(&["projects", "--json"]);
    assert_eq!((output.exit, output.sleeps.len()), (Some(1), 3));
    let error = &output.error_json()["error"];
    assert_eq!(error["code"], "NETWORK");
    assert_eq!(
        error["message"],
        "Tidak bisa terhubung ke server: koneksi ditolak."
    );
}

#[test]
fn a_server_that_hangs_up_is_explained_in_indonesian() {
    let mut sandbox = Sandbox::new();
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", server.local_addr().unwrap());
    std::thread::spawn(move || {
        use std::io::BufRead;
        for connection in server.incoming() {
            // The whole request first: closing with unread data is a reset.
            std::io::BufReader::new(connection.unwrap())
                .lines()
                .take_while(|line| line.as_ref().is_ok_and(|line| !line.is_empty()))
                .for_each(drop);
        }
    });
    sandbox.env.insert("SAKALA_API_URL".into(), url);
    let output = sandbox.run(&["projects"]);
    assert_eq!(
        output.stderr,
        "Gagal: Tidak bisa terhubung ke server: koneksi terputus.\n"
    );
}

#[test]
fn plain_http_to_another_machine_is_refused_before_anything_is_sent() {
    let mut sandbox = Sandbox::new();
    sandbox
        .env
        .insert("SAKALA_API_URL".into(), "http://api.sakala.example".into());
    let output = sandbox.run(&["projects"]);
    assert_eq!(output.exit, Some(2));
    assert!(output.stderr.contains("https://"));
}

#[test]
fn a_repeated_cursor_or_page_cannot_loop_forever() {
    let sandbox = Sandbox::new();
    sandbox.get("/projects", [Reply::new(200, page(vec![], 1, 3))]);
    assert_eq!(sandbox.run(&["projects"]).exit, Some(0));
    assert_eq!(sandbox.seen().len(), 3);
}

/// The other tests lean on this checker, so it has to be able to fail.
#[test]
fn the_contract_checker_catches_both_directions() {
    let contract = Contract::load();
    let request = |method: &str, path: &str, query: &[(&str, &str)], body: &str| {
        let query: Vec<_> = query
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        contract.check_request(method, path, &query, &BTreeSet::new(), body.as_bytes())
    };
    let deployments = project_path("/deployments");
    assert!(request("GET", "/projects", &[("per_page", "50")], "").is_empty());
    assert!(request("POST", &deployments, &[], r#"{"branch":"main"}"#).is_empty());
    for problems in [
        request("GET", "/tidak-ada", &[], ""),
        request("GET", "/projects/bukan-uuid", &[], ""),
        request("GET", "/projects", &[("per_page", "51")], ""),
        request("GET", "/projects", &[("halaman", "1")], ""),
        request("POST", &deployments, &[], ""),
        request("POST", &deployments, &[], r#"{"branch":1}"#),
        request(
            "POST",
            &deployments,
            &[],
            r#"{"branch":"main","commit":"x"}"#,
        ),
        contract.check_response("GET", "/token", 200, &json!({ "data": {} })),
        contract.check_response("GET", "/token", 418, &json!({})),
    ] {
        assert!(!problems.is_empty());
    }
}
