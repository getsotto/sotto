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
