use insta::assert_snapshot;

use crate::support::fixtures::{current_token, failed_deployment, page, project, project_path};
use crate::support::{Reply, Sandbox, token};

#[test]
fn help_is_in_indonesian() {
    let sandbox = Sandbox::logged_out();
    assert_snapshot!(sandbox.run(&["--help"]).stdout);
    assert_snapshot!(sandbox.run(&["env", "set", "-h"]).stdout);
    for command in [
        "login",
        "logout",
        "whoami",
        "projects",
        "status",
        "deploy",
        "redeploy",
        "deployments",
        "rollback",
        "logs",
        "env",
        "version",
        "completion",
    ] {
        let help = sandbox.run(&[command, "--help"]);
        assert_eq!(help.exit, Some(0));
        for english in [
            "Usage",
            "OPTIONS",
            "Options",
            "Print help",
            "Arguments",
            "Commands:",
            "default",
            "possible",
        ] {
            assert!(!help.stdout.contains(english), "{command}: {}", help.stdout);
        }
    }
}

#[test]
fn usage_errors_exit_2_in_indonesian() {
    let sandbox = Sandbox::logged_out();
    let errors: Vec<_> = [
        &["--no-color"][..],
        &["terbang"],
        &["deploy", "x", "--cepat"],
        &["deploy", "x", "--commit", "zzz"],
        &["logs", "x", "--build", "--since", "1h"],
        &["logs", "x", "--stream", "stdin"],
        &["env", "set"],
        &["deployments", "x", "-n", "0"],
        &["status"],
    ]
    .iter()
    .map(|args| {
        let output = sandbox.run(args);
        assert_eq!(output.exit, Some(2), "{args:?}");
        output.stderr.lines().next().unwrap().to_owned()
    })
    .collect();
    assert_snapshot!(errors.join("\n"));
}

#[test]
fn without_a_command_the_help_is_shown() {
    let sandbox = Sandbox::logged_out();
    for (args, help) in [(&[][..], &["--help"][..]), (&["env"], &["env", "--help"])] {
        let output = sandbox.run(args);
        assert_eq!((output.exit, output.stderr.as_str()), (Some(0), ""));
        assert_eq!(output.stdout, sandbox.run(help).stdout);
    }
}

#[test]
fn a_token_pasted_as_an_argument_is_not_repeated() {
    let sandbox = Sandbox::logged_out();
    let token = token();
    // `Sandbox::run` checks the output for the token.
    for args in [
        &["login", token.as_str()][..],
        &["login", "--token", &token],
        &["login", &format!("--token={token}")],
        &[token.as_str()],
        &["deploy", "x", "--commit", &token],
        &["whoami", "--json", &token],
    ] {
        assert_eq!(sandbox.run(args).exit, Some(2));
    }
}

#[test]
fn usage_errors_follow_json_too() {
    let sandbox = Sandbox::logged_out();
    let output = sandbox.run(&["terbang", "--json"]);
    assert_eq!(output.error_json()["error"]["code"], "USAGE");
}

#[test]
fn version_and_completion() {
    let sandbox = Sandbox::logged_out();
    let version = env!("CARGO_PKG_VERSION");
    assert_eq!(
        sandbox.run(&["version"]).stdout,
        format!("sakala {version}\n")
    );
    for flag in ["--version", "-V"] {
        assert_eq!(sandbox.run(&[flag]).stdout, format!("sakala {version}\n"));
    }
    assert_eq!(
        sandbox.run(&["version", "--json"]).json()["version"],
        version
    );
    for shell in ["bash", "zsh", "fish", "powershell", "elvish"] {
        let script = sandbox.run(&["completion", shell]).stdout;
        assert!(script.contains("redeploy"), "{shell}");
    }
}

#[test]
fn color_is_ours_alone_and_can_be_turned_off() {
    let mut sandbox = Sandbox::new();
    sandbox.color = true;
    sandbox
        .get(&project_path(""), [Reply::ok(project())])
        .get("/token", [Reply::ok(current_token())])
        .get(
            &project_path("/deployments"),
            [Reply::new(200, page(vec![failed_deployment(3)], 1, 1))],
        );
    let id = crate::support::fixtures::PROJECT;
    let colored = sandbox.run(&["deployments", id]).stdout;
    assert!(colored.contains('\u{1b}'));
    let plain = sandbox.run(&["deployments", id, "--no-color"]).stdout;
    assert!(!plain.contains('\u{1b}'));
    let json = sandbox.run(&["whoami", "--json"]);
    assert_eq!(json.json(), current_token());
}
