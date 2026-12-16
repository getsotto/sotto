use std::process::Command;

fn cli(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_sotto"))
        .args(args)
        .output()
        .expect("sotto binary")
}

#[test]
fn help_lists_workflow_reads_and_interactive_actions() {
    let output = cli(&["access", "--help"]);
    assert!(output.status.success());
    let help = String::from_utf8_lossy(&output.stdout);
    for command in [
        "environments",
        "my-requests",
        "reviews",
        "show",
        "request",
        "withdraw",
        "approve",
        "decline",
        "delegate",
        "--org",
        "--json",
    ] {
        assert!(help.contains(command), "missing help for {command}");
    }
}

#[test]
fn rejects_missing_or_ambiguous_route_identifiers_before_discovery() {
    let missing = cli(&["access", "environments"]);
    assert_eq!(missing.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&missing.stderr).contains("--org"));
    let invalid = cli(&["access", "--org", "team/other", "environments"]);
    assert_eq!(invalid.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("exact organisation ID"));
}

#[test]
fn explicit_issuer_bypasses_local_configuration() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("config.toml"), "[broken\n").unwrap();
    for (override_url, env_url, data_dir) in [
        (
            Some("http://example.invalid"),
            "https://ignored.invalid",
            dir.path().as_os_str(),
        ),
        (None, "http://example.invalid", dir.path().as_os_str()),
        (Some("http://example.invalid"), "", std::ffi::OsStr::new("")),
    ] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_sotto"));
        command.args(["access", "--org", "team-a"]);
        if let Some(server) = override_url {
            command.args(["--server", server]);
        }
        let output = command
            .arg("environments")
            .env("SOTTO_SERVER", env_url)
            .env("SOTTO_DATA_DIR", data_dir)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&output.stderr).contains("requires an HTTPS Sotto origin"));
    }
}

#[test]
fn actions_require_a_terminal_before_discovery() {
    let id = "550e8400-e29b-41d4-a716-446655440000";
    for (action, selector) in [
        ("request", "environment-id"),
        ("withdraw", id),
        ("approve", id),
        ("decline", id),
    ] {
        let output = cli(&[
            "access",
            "--server",
            "http://example.invalid",
            "--org",
            "team",
            action,
            selector,
        ]);
        assert_eq!(output.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&output.stderr).contains("require an interactive terminal"));
    }
}

#[test]
fn actions_reject_ambiguous_names_and_free_text_arguments() {
    let id = "550e8400-e29b-41d4-a716-446655440000";
    for args in [
        vec!["request", "Environment label"],
        vec!["approve", "not-a-uuid"],
        vec!["request", "environment-id", "--reason", "reason"],
        vec!["decline", id, "--note", "note"],
    ] {
        let mut command = vec!["access", "--org", "team"];
        command.extend(args);
        assert_eq!(cli(&command).status.code(), Some(2), "{command:?}");
    }
}

#[test]
fn delegation_requires_a_terminal_even_for_json_output() {
    let id = "550e8400-e29b-41d4-a716-446655440000";
    let output = cli(&[
        "access",
        "--org",
        "team",
        "--server",
        "http://example.invalid",
        "--json",
        "delegate",
        id,
        "--grant",
        id,
        "--model",
        "fixture",
        "--ttl",
        "5m",
        "--max-requests",
        "2",
        "--max-output-tokens",
        "8",
        "--total-output-tokens",
        "16",
    ]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("require an interactive terminal"));
}
