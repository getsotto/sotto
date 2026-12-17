use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use serde_json::{json, Value};

const MANIFEST: &str = r#"
version = 2
[[task]]
name = "lint"
description = "Check permissions"
executable = "uninstalled-canary"
args = ["argument-canary"]
environments = ["dev"]
[task.permissions]
secrets = ["SECRET_CANARY"]
"#;

fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("sotto.toml"),
        include_str!("../../../examples/agent-onboarding/rehearsal.sotto.toml"),
    )
    .unwrap();
    fs::write(dir.path().join("sotto.tasks.toml"), MANIFEST).unwrap();
    fs::create_dir(dir.path().join("nested")).unwrap();
    dir
}

fn check(root: &Path, args: &[&str]) -> Output {
    let data = root.join("unused-data");
    let output = Command::new(env!("CARGO_BIN_EXE_sotto"))
        .args(["task", "policy"])
        .args(args)
        .current_dir(root.join("nested"))
        .env("SOTTO_DATA_DIR", &data)
        .output()
        .unwrap();
    assert!(!data.exists());
    for bytes in [&output.stdout, &output.stderr] {
        assert!(!String::from_utf8_lossy(bytes)
            .to_lowercase()
            .contains("canary"));
    }
    output
}

#[test]
fn nested_invocation_reports_project_violations_and_accepts_a_separate_baseline() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("sotto.policy.toml"),
        "version = 1\nallowed_secrets = []",
    )
    .unwrap();
    fs::write(
        root.join("nested/sotto.policy.toml"),
        "version = 1\nallowed_secrets = ['SECRET_CANARY']",
    )
    .unwrap();

    let denied = check(root, &["--json"]);
    assert_eq!(denied.status.code(), Some(1));
    assert_eq!(
        serde_json::from_slice::<Value>(&denied.stdout).unwrap(),
        json!({"version":1,"passed":false,"violations":[{"task":"lint","rule":"allowed_secrets"}]})
    );
    let human = check(root, &[]);
    assert!(!human.status.success());
    assert!(String::from_utf8_lossy(&human.stdout).contains("lint violates allowed_secrets"));

    let allowed = check(root, &["--policy", "sotto.policy.toml", "--json"]);
    assert!(allowed.status.success(), "{allowed:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&allowed.stdout).unwrap(),
        json!({"version":1,"passed":true,"violations":[]})
    );
    let missing = check(root, &["--policy", "missing.toml", "--json"]);
    assert!(!missing.status.success() && missing.stdout.is_empty());
}

#[test]
fn invalid_inputs_fail_without_echoing_toml_or_emitting_a_report() {
    let dir = project();
    let root = dir.path();
    let assert_invalid = || {
        let output = check(root, &["--json"]);
        assert!(!output.status.success());
        assert!(output.stdout.is_empty() && !output.stderr.is_empty());
    };
    assert_invalid();
    for file in ["sotto.policy.toml", "sotto.tasks.toml", "sotto.toml"] {
        let path = root.join(file);
        fs::write(&path, "invalid = sensitive-canary").unwrap();
        assert_invalid();
        if file == "sotto.policy.toml" {
            fs::write(path, "version = 1\nallowed_environments = ['dev']").unwrap();
        }
    }
}
