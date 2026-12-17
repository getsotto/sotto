use std::fs;
use std::process::Command;

use serde_json::{json, Value};

#[test]
fn json_profiles_keep_scope_and_do_not_export_ambient_credentials() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    let child = root.join("nested");
    fs::create_dir_all(&child).unwrap();
    fs::write(
        root.join("sotto.toml"),
        include_str!("../../../examples/agent-onboarding/rehearsal.sotto.toml"),
    )
    .unwrap();
    let id = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
    for host in ["gemini", "claude-project", "stdio"] {
        let output = Command::new(env!("CARGO_BIN_EXE_sotto"))
            .current_dir(&child)
            .env_remove("SOTTO_DATA_DIR")
            .env("SOTTO_TOKEN", "token-canary")
            .args(["agent", "setup", host, "--session", id])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let mut launch = json!({
            "args": ["mcp", "--session", id],
        });
        let actual: Value = serde_json::from_slice(&output.stdout).unwrap();
        let server = if host == "stdio" {
            &actual
        } else {
            &actual["mcpServers"]["sotto"]
        };
        let exe = server["command"].as_str().unwrap();
        assert_eq!(
            fs::canonicalize(exe).unwrap(),
            fs::canonicalize(env!("CARGO_BIN_EXE_sotto")).unwrap()
        );
        launch["command"] = json!(exe);
        if host == "claude-project" {
            launch["type"] = json!("stdio");
        } else {
            let cwd = server["cwd"].as_str().unwrap();
            assert_eq!(
                fs::canonicalize(cwd).unwrap(),
                fs::canonicalize(&root).unwrap()
            );
            launch["cwd"] = json!(cwd);
        }
        let expected = if host == "stdio" {
            launch
        } else {
            json!({"mcpServers": {"sotto": launch}})
        };
        assert_eq!(actual, expected);
    }
    assert_eq!(fs::read_dir(root).unwrap().count(), 2);
}

#[test]
fn host_interpolation_cannot_redirect_a_worker_assignment() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("sotto.toml"),
        include_str!("../../../examples/agent-onboarding/rehearsal.sotto.toml"),
    )
    .unwrap();
    for (host, filename) in [("gemini", "$WORKER"), ("claude-project", "${WORKER}")] {
        let path = temp.path().join(filename);
        fs::write(&path, "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa").unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_sotto"))
            .current_dir(&root)
            .env_remove("SOTTO_DATA_DIR")
            .args(["agent", "setup", host, "--worker-file"])
            .arg(path)
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).contains("may expand"));
    }
}
