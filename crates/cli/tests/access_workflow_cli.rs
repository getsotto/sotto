use std::process::Command;

fn cli(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_sotto"))
        .args(args)
        .output()
        .expect("sotto binary")
}

#[test]
fn help_lists_only_workflow_reads() {
    let output = cli(&["access", "--help"]);
    assert!(output.status.success());
    let help = String::from_utf8_lossy(&output.stdout);
    for command in [
        "environments",
        "my-requests",
        "reviews",
        "show",
        "--org",
        "--json",
    ] {
        assert!(help.contains(command), "missing help for {command}");
    }
    for command in ["approve", "withdraw", "decline"] {
        assert!(
            !help.contains(command),
            "unexpected action in help: {command}"
        );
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
