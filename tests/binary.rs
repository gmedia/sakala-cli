//! The real executable: process environment, streams, and exit codes.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Output, Stdio};

fn sakala(args: &[&str], env: &[(&str, &str)], stdin: &str) -> Output {
    let dir = tempfile::tempdir().unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_sakala"));
    command
        .args(args)
        .env_remove("SAKALA_TOKEN")
        .env_remove("SAKALA_API_URL")
        .env_remove("SAKALA_PROFILE")
        .env_remove("SAKALA_PROJECT")
        .env("SAKALA_CONFIG_DIR", dir.path().join("config"))
        .envs(env.iter().copied())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().unwrap();
    // The command may have ended without reading it.
    let _ = child.stdin.take().unwrap().write_all(stdin.as_bytes());
    child.wait_with_output().unwrap()
}

#[test]
fn version_prints_to_stdout() {
    let output = sakala(&["version"], &[], "");
    assert!(output.status.success());
    let expected = format!("sakala {}", env!("CARGO_PKG_VERSION"));
    assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), expected);
}

#[test]
fn exit_codes_reach_the_shell() {
    assert_eq!(sakala(&["terbang"], &[], "").status.code(), Some(2));
    assert_eq!(sakala(&["projects"], &[], "").status.code(), Some(3));
    let output = sakala(&["login"], &[], "bukan-token\n");
    assert_eq!(output.status.code(), Some(3));
    assert!(output.stdout.is_empty());
}

#[test]
fn the_environment_is_read() {
    let env = [
        ("SAKALA_TOKEN", "bukan-token"),
        ("SAKALA_API_URL", "https://api.sakala.example"),
    ];
    let output = sakala(&["projects", "--json"], &env, "");
    assert_eq!(output.status.code(), Some(3));
    let error: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["error"]["code"], "TOKEN_FORMAT");
}

/// `CONNECT proxy failed` used to be final, so a proxy that went away for a
/// second ended `deploy` while an API that did was waited for.
#[test]
fn a_proxy_that_hangs_up_is_tried_again() {
    let proxy = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", proxy.local_addr().unwrap());
    let attempts = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = std::sync::Arc::clone(&attempts);
    std::thread::spawn(move || {
        for connection in proxy.incoming() {
            // Before it is closed, or the CLI could be done first.
            counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            // The whole CONNECT, which comes in pieces: closing with unread data
            // is a reset instead of a proxy that hangs up.
            BufReader::new(connection.unwrap())
                .lines()
                .take_while(|line| line.as_ref().is_ok_and(|line| !line.is_empty()))
                .for_each(drop);
        }
    });
    let token = format!("skl_pat_{}{}", "Contoh0123".repeat(4), "0badcafe");
    let env = [
        ("SAKALA_TOKEN", token.as_str()),
        ("SAKALA_API_URL", "https://127.0.0.1:9"),
        ("HTTPS_PROXY", address.as_str()),
        ("NO_PROXY", ""),
        ("no_proxy", ""),
    ];
    let output = sakala(&["projects", "--json"], &env, "");
    assert_eq!(output.status.code(), Some(1));
    let error: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["error"]["code"], "NETWORK");
    assert_eq!(
        error["error"]["message"],
        "Tidak bisa terhubung ke server lewat proxy: proxy tidak menjawab."
    );
    assert_eq!(attempts.load(std::sync::atomic::Ordering::SeqCst), 4);
}

#[cfg(unix)]
#[test]
fn a_closed_pipe_is_not_an_error() {
    let script = format!(
        "'{}' completion zsh | true; exit ${{PIPESTATUS[0]}}",
        env!("CARGO_BIN_EXE_sakala")
    );
    let output = Command::new("bash").args(["-c", &script]).output().unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stderr.is_empty());
}
