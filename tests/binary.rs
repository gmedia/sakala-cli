//! The real executable: process environment, streams, and exit codes.

use std::io::Write;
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
