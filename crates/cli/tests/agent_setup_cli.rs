use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use serde_json::{json, Value};
use tempfile::tempdir;

const SESSION_ID: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";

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

fn assert_config_args(output: &Output, host: &str, expected_args: Value) {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let config = if host == "codex" {
        let parsed: toml::Value = toml::from_str(&stdout).unwrap();
        serde_json::to_value(parsed).unwrap()
    } else {
        serde_json::from_str::<Value>(&stdout).unwrap()
    };
    let servers_key = if host == "codex" {
        "mcp_servers"
    } else {
        "servers"
    };
    assert_eq!(
        config[servers_key]["sotto"]["args"], expected_args,
        "{stdout}"
    );
}

#[cfg(unix)]
fn assert_claude_argv(root: &Path, snippet: &str, expected_args: &[&str]) {
    let stub = "claude() { printf '%s' \"$PWD\"; for arg do printf '\\0%s' \"$arg\"; done; }";
    let result = Command::new("sh")
        .arg("-c")
        .arg(format!("{stub}\n{snippet}"))
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );

    let cwd = fs::canonicalize(root).unwrap();
    let mut expected = vec![cwd.to_str().unwrap().to_owned()];
    expected.extend(expected_args.iter().map(|arg| (*arg).to_owned()));
    assert_eq!(
        String::from_utf8(result.stdout).unwrap(),
        expected.join("\0")
    );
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

#[test]
fn setup_passes_literal_scope_without_opening_a_vault_or_embedding_worker_contents() {
    let scratch = tempdir().unwrap();
    let root = scratch.path().join("project");
    fs::create_dir(&root).unwrap();
    write_project(&root);
    let worker_id = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
    let assignment = scratch
        .path()
        .join("worker file's $(literal) [outside].txt");
    fs::write(&assignment, worker_id).unwrap();
    for (flag, value) in [
        ("--session", SESSION_ID),
        ("--worker-file", assignment.to_str().unwrap()),
    ] {
        for host in ["codex", "claude", "vscode"] {
            let output = setup(&root).args([host, flag, value]).output().unwrap();
            assert!(output.status.success(), "{output:?}");
            for stream in [&output.stdout, &output.stderr] {
                let text = String::from_utf8_lossy(stream);
                assert!(!text.contains(worker_id) && !text.contains("-canary"));
            }
            if host == "claude" {
                let snippet = String::from_utf8(output.stdout).unwrap();
                #[cfg(unix)]
                assert_claude_argv(
                    &root,
                    &snippet,
                    &[
                        "mcp",
                        "add",
                        "--scope",
                        "local",
                        "--transport",
                        "stdio",
                        "sotto",
                        "--",
                        env!("CARGO_BIN_EXE_sotto"),
                        "mcp",
                        flag,
                        value,
                    ],
                );
                #[cfg(not(unix))]
                assert!(
                    snippet.contains(flag)
                        && snippet.contains(&value.replace(char::from(39), "'\\''"))
                );
            } else {
                assert_config_args(&output, host, json!(["mcp", flag, value]));
            }
        }
    }
    assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
}

#[test]
fn setup_rejects_noncanonical_session_ids_and_invalid_worker_file_contents() {
    let scratch = tempdir().unwrap();
    let root = scratch.path().join("project");
    fs::create_dir(&root).unwrap();
    write_project(&root);
    let invalid_sessions = [
        "not-a-uuid",
        "AAAAAAAA-AAAA-4AAA-8AAA-AAAAAAAAAAAA",
        "aaaaaaaaaaaa4aaa8aaaaaaaaaaaaaaa",
    ];

    for host in ["codex", "claude", "vscode"] {
        for id in invalid_sessions {
            let output = setup(&root).args([host, "--session", id]).output().unwrap();
            assert!(!output.status.success(), "{host} accepted {id}");
            assert!(output.stdout.is_empty());
            assert!(!output.stderr.is_empty());
        }
    }

    let worker_file = scratch.path().join("invalid-worker-id");
    for invalid_id in [
        "not-a-uuid",
        "BBBBBBBB-BBBB-4BBB-8BBB-BBBBBBBBBBBB",
        "bbbbbbbbbbbb4bbb8bbbbbbbbbbbbbb",
    ] {
        fs::write(&worker_file, invalid_id).unwrap();
        for host in ["codex", "claude", "vscode"] {
            let output = setup(&root)
                .args([host, "--worker-file", worker_file.to_str().unwrap()])
                .output()
                .unwrap();
            assert!(!output.status.success(), "{host} accepted {invalid_id}");
            assert!(output.stdout.is_empty());
            assert!(!output.stderr.is_empty());
        }
    }
}

#[test]
fn setup_rejects_conflicting_session_and_worker_file_options() {
    let scratch = tempdir().unwrap();
    let root = scratch.path().join("project");
    fs::create_dir(&root).unwrap();
    write_project(&root);
    let worker_file = scratch.path().join("worker-id");
    fs::write(&worker_file, "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb").unwrap();

    for host in ["codex", "claude", "vscode"] {
        let output = setup(&root)
            .args([
                host,
                "--session",
                SESSION_ID,
                "--worker-file",
                worker_file.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert!(!output.stderr.is_empty());
    }
}

#[test]
fn setup_rejects_worker_file_paths_that_hosts_would_expand() {
    let scratch = tempdir().unwrap();
    let root = scratch.path().join("project");
    fs::create_dir(&root).unwrap();
    write_project(&root);
    let variable_dir = scratch.path().join("${workspaceFolder}");
    fs::create_dir(&variable_dir).unwrap();
    let worker_file = variable_dir.join("worker-id");
    fs::write(&worker_file, "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb").unwrap();

    for host in ["vscode", "claude"] {
        let output = setup(&root)
            .args([host, "--worker-file", worker_file.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(!output.status.success(), "{host}");
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).contains("may expand variable references"));
    }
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
