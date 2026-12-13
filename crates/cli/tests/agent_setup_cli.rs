use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::{json, Value};
use tempfile::tempdir;

fn setup(cwd: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_sotto"));
    command
        .args(["agent", "setup"])
        .current_dir(cwd)
        .env_remove("SOTTO_DATA_DIR")
        .env("HOME", cwd.join("unused-home"))
        .env("APPDATA", cwd.join("unused-home"))
        .env("XDG_DATA_HOME", cwd.join("unused-home"))
        .env("SOTTO_TOKEN", "token-canary")
        .env("SOTTO_PASSWORD", "password-canary")
        .env("SOTTO_SECRET_KEY", "key-canary");
    command
}

fn write_project(root: &Path) {
    fs::write(
        root.join("sotto.toml"),
        "project_id = \"11111111-1111-1111-1111-111111111111\"\nproject = \"example\"\nenvironment = \"dev\"\n",
    )
    .unwrap();
}

#[test]
fn config_uses_the_nearest_project_and_emits_only_the_required_fields() {
    let scratch = tempdir().unwrap();
    let outer = &scratch.path().join("outer");
    let root = outer.join("project's root");
    let child = root.join("child");
    fs::create_dir_all(&child).unwrap();
    write_project(outer);
    write_project(&root);
    let cwd = std::path::absolute(&child).unwrap();
    let data_name = if cfg!(windows) {
        "data's $ [local]"
    } else {
        r#"data's "local" \ $ store"#
    };
    let executable = Path::new(env!("CARGO_BIN_EXE_sotto")).to_str().unwrap();

    for (host, override_store) in [
        ("codex", true),
        ("vscode", true),
        ("codex", false),
        ("vscode", false),
    ] {
        let mut command = setup(&cwd);
        command.arg(host);
        if override_store {
            command.env("SOTTO_DATA_DIR", scratch.path().join(data_name));
        }
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8(output.stdout).unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(!stdout.contains("-canary"));
        assert!(!stderr.contains("-canary"));
        let mut expected = json!({ "command": executable, "args": ["mcp"] });
        if override_store {
            let expected_data = scratch.path().join(data_name);
            let expected_data = expected_data.to_str().unwrap();
            let expected_data = expected_data.strip_prefix(r"\\?\").unwrap_or(expected_data);
            expected["env"] = json!({ "SOTTO_DATA_DIR": expected_data });
        }
        if host == "codex" {
            // Windows keeps the short spelling of the runner's temporary directory
            // in the child process. Canonicalising it would expand that alias.
            #[cfg(windows)]
            let expected_root = cwd.parent().unwrap();
            #[cfg(not(windows))]
            let expected_root = fs::canonicalize(&root).unwrap();
            let expected_root = expected_root.to_str().unwrap();
            expected["cwd"] = json!(expected_root);
            let parsed: toml::Value = toml::from_str(&stdout).unwrap();
            assert_eq!(
                serde_json::to_value(parsed).unwrap(),
                json!({ "mcp_servers": { "sotto": expected } })
            );
            assert!(stderr.is_empty());
        } else {
            expected["type"] = json!("stdio");
            expected["cwd"] = json!("${workspaceFolder}");
            assert_eq!(
                serde_json::from_str::<Value>(&stdout).unwrap(),
                json!({ "servers": { "sotto": expected } })
            );
            assert!(stderr.contains("project's root"), "{stderr}");
        }
    }

    assert_eq!(fs::read_dir(&child).unwrap().count(), 0);
    assert_eq!(fs::read_dir(&root).unwrap().count(), 2);
    assert_eq!(fs::read_dir(outer).unwrap().count(), 2);
}

#[cfg(unix)]
#[test]
fn claude_command_passes_literal_paths_to_a_stub_from_the_project_root() {
    let scratch = tempdir().unwrap();
    let root = scratch.path().join(r#"project's "\$(false)""#);
    let child = root.join("child");
    fs::create_dir_all(&child).unwrap();
    write_project(&root);
    let data_name = r#"../../data's "\$(false)""#;

    for override_store in [false, true] {
        let mut command = setup(&child);
        command.arg("claude");
        if override_store {
            command.env("SOTTO_DATA_DIR", data_name);
        }
        let output = command.output().unwrap();
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
        let snippet = String::from_utf8(output.stdout).unwrap();
        let stub = "claude() { printf '%s\\0' \"$PWD\" \"$@\"; }";
        let result = Command::new("sh")
            .arg("-c")
            .arg(format!("{stub}\n{snippet}"))
            .current_dir(&child)
            .output()
            .unwrap();
        assert!(result.status.success());
        let cwd = fs::canonicalize(&root).unwrap();
        let env_arg = format!(
            "SOTTO_DATA_DIR={}",
            cwd.join("child").join(data_name).display()
        );
        let mut expected = vec![
            cwd.to_str().unwrap(),
            "mcp",
            "add",
            "--scope",
            "local",
            "--transport",
            "stdio",
            "sotto",
        ];
        if override_store {
            expected.extend(["--env", &env_arg]);
        }
        expected.extend(["--", env!("CARGO_BIN_EXE_sotto"), "mcp", ""]);
        assert_eq!(
            String::from_utf8(result.stdout).unwrap(),
            expected.join("\0")
        );
    }
    assert_eq!(fs::read_dir(&child).unwrap().count(), 0);
    assert_eq!(fs::read_dir(&root).unwrap().count(), 2);
    assert_eq!(fs::read_dir(scratch.path()).unwrap().count(), 1);
}

#[test]
fn setup_errors_leave_stdout_and_local_state_untouched() {
    let scratch = tempdir().unwrap();
    let root = scratch.path();
    let data = root.join("unused-data");

    let missing = setup(root)
        .arg("codex")
        .env("SOTTO_DATA_DIR", &data)
        .output()
        .unwrap();
    assert!(!missing.status.success());
    assert!(missing.stdout.is_empty());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("run `sotto init`"));
    assert!(!data.exists());

    fs::write(root.join("sotto.toml"), "password = unquoted-canary").unwrap();
    let malformed = setup(root).arg("codex").output().unwrap();
    assert!(!malformed.status.success());
    assert!(malformed.stdout.is_empty());
    let stderr = String::from_utf8(malformed.stderr).unwrap();
    assert!(stderr.contains("invalid project configuration"), "{stderr}");
    assert!(!stderr.contains("canary"), "{stderr}");

    write_project(root);
    for host in ["codex", "claude", "vscode"] {
        let output = setup(root)
            .arg(host)
            .env("SOTTO_DATA_DIR", "unused-data")
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).contains("outside the project checkout"));
        assert!(!data.exists());
    }
    for (host, override_dir, diagnostic) in [
        (
            "other",
            "unused-data",
            "possible values: codex, claude, vscode",
        ),
        ("codex", "", "SOTTO_DATA_DIR is set but empty"),
        (
            "vscode",
            "../${env:SOME_VARIABLE}",
            "VS Code may expand variable references",
        ),
    ] {
        let output = setup(root)
            .arg(host)
            .env("SOTTO_DATA_DIR", override_dir)
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains(diagnostic), "{stderr}");
    }
    assert_eq!(fs::read_dir(root).unwrap().count(), 1);
}

#[test]
fn setup_rejects_an_existing_file_outside_the_project() {
    let scratch = tempdir().unwrap();
    let root = scratch.path().join("project");
    fs::create_dir(&root).unwrap();
    write_project(&root);
    let file = scratch.path().join("data");
    fs::write(&file, "unchanged").unwrap();
    for host in ["codex", "claude", "vscode"] {
        let output = setup(&root)
            .arg(host)
            .env("SOTTO_DATA_DIR", &file)
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).contains("must name a directory"));
    }
    assert_eq!(fs::read_to_string(file).unwrap(), "unchanged");
}

#[test]
fn setup_help_describes_how_to_apply_each_output() {
    let scratch = tempdir().unwrap();
    let output = setup(scratch.path()).arg("--help").output().unwrap();
    assert!(output.status.success());
    let help = String::from_utf8(output.stdout).unwrap();
    for guidance in [
        "codex, claude, vscode",
        ".codex/config.toml",
        "POSIX-compatible shell",
        ".vscode/mcp.json",
    ] {
        assert!(help.contains(guidance), "{help}");
    }
    assert_eq!(fs::read_dir(scratch.path()).unwrap().count(), 0);
}
