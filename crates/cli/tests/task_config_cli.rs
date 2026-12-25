use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::{json, Value};
use sotto_cli::agent_approvals::{approval_fingerprint, project_root_key, ApprovalStore};
use sotto_cli::agent_tasks::TaskManifest;
use tempfile::tempdir;

const PROJECT_ID: &str = "11111111-1111-1111-1111-111111111111";

fn write_project_config(project: &Path) {
    fs::create_dir_all(project).unwrap();
    fs::write(
        project.join("sotto.toml"),
        format!("project_id = \"{PROJECT_ID}\"\nproject = \"example\"\nenvironment = \"dev\"\n"),
    )
    .unwrap();
}

fn task_command(project: &Path, data: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_sotto"));
    command
        .arg("task")
        .current_dir(project)
        .env("SOTTO_DATA_DIR", data);
    command
}

fn task_cli(project: &Path, data: &Path, args: &[&str]) -> std::process::Output {
    task_command(project, data).args(args).output().unwrap()
}

fn write_v2_approval_task(project: &Path, mode: &str) {
    write_project_config(project);
    fs::write(
        project.join("sotto.tasks.toml"),
        format!(
            r#"version = 2

[[task]]
name = "test"
description = "Review the fixture task"
executable = "cargo"
args = ["--version"]
environments = ["dev"]

[task.permissions]
secrets = []
approval = "{mode}"
"#
        ),
    )
    .unwrap();
}

#[test]
fn project_policy_blocks_the_manifest_but_preserves_revocation() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let data = temp.path().join("data");
    write_v2_approval_task(&project, "persistent");
    let policy = project.join("sotto.policy.toml");
    let validate = || task_cli(&project, &data, &["validate"]);
    assert!(validate().status.success());
    fs::write(&policy, "version = 1\nallowed_approvals = ['once']").unwrap();
    let blocked = validate();
    assert!(!blocked.status.success());
    assert!(String::from_utf8_lossy(&blocked.stderr).contains("sotto task policy"));
    let report = task_cli(&project, &data, &["policy", "--json"]);
    assert!(!report.status.success());
    assert!(String::from_utf8_lossy(&report.stdout).contains("allowed_approvals"));
    assert!(!task_cli(&project, &data, &["ls", "--json"])
        .status
        .success());
    assert!(!data.exists());

    fs::write(&policy, "invalid = sensitive-canary").unwrap();
    let malformed = validate();
    assert!(!malformed.status.success());
    assert!(!String::from_utf8_lossy(&malformed.stderr).contains("sensitive-canary"));
    let revoke = task_cli(&project, &data, &["revoke", "test", "--env", "dev"]);
    assert!(revoke.status.success(), "{revoke:?}");

    fs::write(&policy, "version = 1\nallowed_approvals = ['persistent']").unwrap();
    assert!(validate().status.success());
}

#[test]
fn task_ls_json_lists_sorted_declarations_from_the_nearest_project_without_local_state() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let data = temp.path().join("sotto-data");
    let nested = project.join("deep/nested");
    fs::create_dir_all(&nested).unwrap();
    write_project_config(temp.path());
    write_project_config(&project);
    fs::write(
        project.join("sotto.tasks.toml"),
        r#"version = 1

[[task]]
name = "test"
description = "Run the suite"
executable = "cargo"
environments = ["dev"]

[[task]]
name = "build"
description = 'Build "ação" in C:\work'
executable = "this-binary-definitely-does-not-exist-12345"
environments = ["staging", "dev"]
"#,
    )
    .unwrap();

    let output = task_cli(&nested, &data, &["ls", "--json"]);
    assert!(output.status.success(), "{:?}", output.stderr);
    assert!(output.stderr.is_empty());
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        json!([
            {"name": "build", "description": r#"Build "ação" in C:\work"#, "environments": ["staging", "dev"]},
            {"name": "test", "description": "Run the suite", "environments": ["dev"]},
        ])
    );
    assert!(!data.exists());
}

#[test]
fn task_ls_json_lists_v2_tasks_without_permissions() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let data = temp.path().join("sotto-data");
    write_project_config(&project);
    fs::write(
        project.join("sotto.tasks.toml"),
        r#"version = 2

[[task]]
name = "test"
description = "Run the suite"
executable = "cargo"
environments = ["dev"]

[task.permissions]
secrets = ["SYNTHETIC_KEY"]
inherit_environment = false

[[task]]
name = "build"
description = "Build the project"
executable = "cargo"
environments = ["dev"]

[task.permissions]
secrets = ["SYNTHETIC_KEY"]
inherit_environment = false
"#,
    )
    .unwrap();

    let output = task_cli(&project, &data, &["ls", "--json"]);
    assert!(output.status.success(), "{:?}", output.stderr);
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&stdout).unwrap(),
        json!([
            {"name": "build", "description": "Build the project", "environments": ["dev"]},
            {"name": "test", "description": "Run the suite", "environments": ["dev"]},
        ])
    );
    assert!(!stdout.contains("permissions"));
    assert!(!stdout.contains("SYNTHETIC_KEY"));
    assert!(!stdout.contains("inherit_environment"));
    assert!(!data.exists());
}

#[test]
fn task_ls_json_keeps_manifest_errors_on_stderr() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let data = temp.path().join("sotto-data");
    write_project_config(&project);
    for contents in [None, Some("version = 3"), Some("version = 1\ntask = []")] {
        if let Some(contents) = contents {
            fs::write(project.join("sotto.tasks.toml"), contents).unwrap();
        }
        let output = task_cli(&project, &data, &["ls", "--json"]);
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).contains("sotto.tasks.toml"));
        assert!(!data.exists());
    }
}

#[test]
fn task_run_and_check_json_report_typed_blockers() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let data = temp.path().join("sotto-data");
    write_project_config(&project);
    fs::write(
        project.join("sotto.tasks.toml"),
        r#"version = 1
[[task]]
name = "test"
description = "Run tests"
executable = "cargo"
environments = ["dev"]
"#,
    )
    .unwrap();

    for command in ["check", "run"] {
        for (task, environment, code, reason) in [
            ("test", None, 2, "environment_required"),
            ("missing", Some("dev"), 3, "task_not_found"),
            ("test", Some("prod"), 1, "environment_not_allowed"),
            ("test", Some("dev"), 1, "approval_required"),
        ] {
            let mut args = vec![command, task, "--json"];
            if let Some(environment) = environment {
                args.extend(["--env", environment]);
            }
            let output = task_cli(&project, &data, &args);
            assert_eq!(output.status.code(), Some(code), "{output:?}");
            assert!(!output.stderr.is_empty());
            assert_eq!(
                serde_json::from_slice::<Value>(&output.stdout).unwrap(),
                json!({
                    "task": task,
                    "environment": environment,
                    "status": "blocked",
                    "reason": reason,
                    "exit_code": null,
                }),
            );
            if command == "check" {
                assert!(!data.join("store.db").exists());
            }
        }
    }
}

#[test]
fn always_ask_run_and_check_json_return_approval_required_without_prompting() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let data = temp.path().join("sotto-data");
    write_v2_approval_task(&project, "always-ask");

    for subcommand in ["check", "run"] {
        let output = task_cli(
            &project,
            &data,
            &[subcommand, "test", "--env", "dev", "--json"],
        );
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("confirmation on each run"), "{stderr}");
        assert!(!stderr.contains("Run this task now?"), "{stderr}");
        assert_eq!(
            serde_json::from_slice::<Value>(&output.stdout).unwrap(),
            json!({
                "task": "test",
                "environment": "dev",
                "status": "blocked",
                "reason": "approval_required",
                "exit_code": null,
            }),
        );
        if subcommand == "check" {
            assert!(!data.join("store.db").exists());
        }
    }
}

#[test]
fn task_check_json_detects_stale_approval_without_opening_the_secret_store() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let data = temp.path().join("sotto-data");
    write_project_config(&project);
    let declaration = r#"version = 1
[[task]]
name = "test"
description = "Run tests"
executable = "cargo"
args = ["test"]
environments = ["dev"]
"#;
    let path = project.join("sotto.tasks.toml");
    fs::write(&path, declaration).unwrap();
    let root = project.canonicalize().unwrap();
    let manifest = TaskManifest::load_from(&root).unwrap();
    let executable = manifest.tasks()[0].resolve_executable(&root).unwrap();
    let fingerprint =
        approval_fingerprint(&manifest.fingerprint_for("test").unwrap(), &executable).unwrap();
    ApprovalStore::open(&data)
        .unwrap()
        .approve(
            PROJECT_ID,
            &project_root_key(&root),
            "test",
            "dev",
            &fingerprint,
        )
        .unwrap();

    let args = ["check", "test", "--env", "dev", "--json"];
    let output = task_cli(&project, &data, &args);
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty());
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        json!({"task": "test", "environment": "dev", "status": "ready", "reason": null, "exit_code": null}),
    );
    assert!(!data.join("store.db").exists());

    fs::write(
        &path,
        declaration.replace("args = [\"test\"]", "args = [\"check\"]"),
    )
    .unwrap();
    let output = task_cli(&project, &data, &args);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap()["reason"],
        "approval_required",
    );
    assert!(!data.join("store.db").exists());
}

#[test]
fn valid_project_task_file_can_be_validated_without_opening_the_store() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let data = temp.path().join("sotto-data");
    fs::create_dir_all(&project).unwrap();
    fs::write(
        project.join("sotto.toml"),
        "project_id = \"11111111-1111-1111-1111-111111111111\"\nproject = \"example\"\nenvironment = \"dev\"\n",
    )
    .unwrap();
    fs::write(
        project.join("sotto.tasks.toml"),
        r#"version = 1

[[task]]
name = "test"
description = "Run the test suite"
executable = "cargo"
args = ["test"]
environments = ["dev"]
"#,
    )
    .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_sotto"))
        .arg("task")
        .arg("validate")
        .current_dir(&project)
        .env("SOTTO_DATA_DIR", &data)
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8(output.stdout).unwrap(), "valid: 1 task\n");
    assert!(
        !data.exists(),
        "validation must not initialise local secret state"
    );
}

#[test]
fn task_validate_can_show_the_discovered_manifest_from_a_nested_directory() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let nested = project.join("src");
    let data = temp.path().join("sotto-data");
    write_project_config(&project);
    fs::create_dir_all(&nested).unwrap();
    fs::write(
        project.join("sotto.tasks.toml"),
        "version = 1\n\n[[task]]\nname = \"test\"\ndescription = \"Run tests\"\nexecutable = \"cargo\"\nargs = [\"test\"]\nenvironments = [\"dev\"]\n",
    )
    .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_sotto"))
        .args(["task", "validate", "--show-path"])
        .current_dir(&nested)
        .env("SOTTO_DATA_DIR", &data)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!(
            "valid: 1 task ({})\n",
            displayed_project_root(&project)
                .join("sotto.tasks.toml")
                .display()
        )
    );
    assert!(!data.exists());
}

#[test]
fn v2_project_task_file_with_permissions_can_be_validated_without_opening_the_store() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let data = temp.path().join("sotto-data");
    write_project_config(&project);
    fs::write(
        project.join("sotto.tasks.toml"),
        r#"version = 2

[[task]]
name = "test"
description = "Run the test suite"
executable = "cargo"
args = ["test"]
environments = ["dev"]

[task.permissions]
secrets = ["SYNTHETIC_KEY"]
inherit_environment = false
"#,
    )
    .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_sotto"))
        .args(["task", "validate"])
        .current_dir(&project)
        .env("SOTTO_DATA_DIR", &data)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8(output.stdout).unwrap(), "valid: 1 task\n");
    assert!(!data.exists());
}

#[test]
fn invalid_task_file_reports_its_path_without_opening_the_store() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let data = temp.path().join("sotto-data");
    fs::create_dir_all(&project).unwrap();
    fs::write(
        project.join("sotto.toml"),
        "project_id = \"11111111-1111-1111-1111-111111111111\"\nproject = \"example\"\nenvironment = \"dev\"\n",
    )
    .unwrap();
    let manifest = project.join("sotto.tasks.toml");
    fs::write(
        &manifest,
        "version = 3\n\n[[task]]\nname = \"test\"\ndescription = \"Run tests\"\nexecutable = \"cargo\"\nenvironments = [\"dev\"]\n",
    )
    .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_sotto"))
        .args(["task", "validate"])
        .current_dir(&project)
        .env("SOTTO_DATA_DIR", &data)
        .output()
        .unwrap();

    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains(&manifest.display().to_string()), "{stderr}");
    assert!(
        stderr.contains("unsupported task file version 3"),
        "{stderr}"
    );
    assert!(
        !data.exists(),
        "validation must not initialise local secret state"
    );
}

#[test]
fn malformed_task_file_does_not_echo_source_text() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    fs::create_dir_all(&project).unwrap();
    fs::write(
        project.join("sotto.toml"),
        "project_id = \"11111111-1111-1111-1111-111111111111\"\nproject = \"example\"\nenvironment = \"dev\"\n",
    )
    .unwrap();
    fs::write(
        project.join("sotto.tasks.toml"),
        "version = 1\n\n[[task]]\nname = \"test\"\ndescription = \"do_not_echo_this_secret\n",
    )
    .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_sotto"))
        .args(["task", "validate"])
        .current_dir(&project)
        .output()
        .unwrap();

    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("sotto.tasks.toml:"), "{stderr}");
    assert!(!stderr.contains("do_not_echo_this_secret"), "{stderr}");
}

#[test]
fn missing_task_file_has_creation_guidance_without_opening_the_store() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let data = temp.path().join("sotto-data");
    fs::create_dir_all(&project).unwrap();
    fs::write(
        project.join("sotto.toml"),
        "project_id = \"11111111-1111-1111-1111-111111111111\"\nproject = \"example\"\nenvironment = \"dev\"\n",
    )
    .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_sotto"))
        .args(["task", "validate"])
        .current_dir(&project)
        .env("SOTTO_DATA_DIR", &data)
        .output()
        .unwrap();

    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("sotto.tasks.toml"), "{stderr}");
    assert!(stderr.contains("create this file"), "{stderr}");
    assert!(
        !data.exists(),
        "validation must not initialise local secret state"
    );
}

#[test]
fn task_approval_refuses_non_interactive_confirmation_before_creating_local_state() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let data = temp.path().join("sotto-data");
    fs::create_dir_all(&project).unwrap();
    fs::write(
        project.join("sotto.toml"),
        "project_id = \"11111111-1111-1111-1111-111111111111\"\nproject = \"example\"\nenvironment = \"dev\"\n",
    )
    .unwrap();
    fs::write(
        project.join("sotto.tasks.toml"),
        "version = 1\n\n[[task]]\nname = \"test\"\ndescription = \"Run tests\"\nexecutable = \"cargo\"\nargs = [\"test\"]\nenvironments = [\"dev\"]\n",
    )
    .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_sotto"))
        .args(["task", "approve", "test", "--env", "dev"])
        .current_dir(&project)
        .env("SOTTO_DATA_DIR", &data)
        .output()
        .unwrap();

    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("interactive terminal"), "{stderr}");
    assert!(
        !data.exists(),
        "approval must not create local state before terminal confirmation"
    );
}

#[test]
fn task_ls_lists_multiple_declared_tasks_in_deterministic_order() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let data = temp.path().join("sotto-data");
    fs::create_dir_all(&project).unwrap();
    fs::write(
        project.join("sotto.toml"),
        "project_id = \"11111111-1111-1111-1111-111111111111\"\nproject = \"example\"\nenvironment = \"dev\"\n",
    )
    .unwrap();
    fs::write(
        project.join("sotto.tasks.toml"),
        r#"version = 1

[[task]]
name = "test"
description = "Run the test suite"
executable = "cargo"
args = ["test"]
environments = ["dev"]

[[task]]
name = "build"
description = "Build the project"
executable = "cargo"
args = ["build"]
environments = ["dev", "prod"]
"#,
    )
    .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_sotto"))
        .args(["task", "ls"])
        .current_dir(&project)
        .env("SOTTO_DATA_DIR", &data)
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let expected = "\
build: Build the project\n  environments: dev, prod\ntest: Run the test suite\n  environments: dev\n";
    assert_eq!(stdout, expected);
    assert!(
        !data.exists(),
        "task ls must not initialise local secret state"
    );
}

#[test]
fn task_ls_works_from_nested_directory() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let data = temp.path().join("sotto-data");
    let nested = project.join("deep/nested/subdir");
    fs::create_dir_all(&nested).unwrap();
    fs::write(
        project.join("sotto.toml"),
        "project_id = \"11111111-1111-1111-1111-111111111111\"\nproject = \"example\"\nenvironment = \"dev\"\n",
    )
    .unwrap();
    fs::write(
        project.join("sotto.tasks.toml"),
        r#"version = 1

[[task]]
name = "lint"
description = "Run linter"
executable = "cargo"
args = ["clippy"]
environments = ["dev"]
"#,
    )
    .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_sotto"))
        .args(["task", "ls"])
        .current_dir(&nested)
        .env("SOTTO_DATA_DIR", &data)
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("lint: Run linter"), "{stdout}");
    assert!(stdout.contains("environments: dev"), "{stdout}");
    assert!(!data.exists());
}

#[test]
fn task_ls_search_filters_name_and_description_case_insensitively() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let data = temp.path().join("sotto-data");
    write_project_config(&project);
    fs::write(
        project.join("sotto.tasks.toml"),
        r#"version = 1

[[task]]
name = "workspace-sync"
description = "Sync the workspace"
executable = "cargo"
args = ["--version"]
environments = ["dev"]

[[task]]
name = "db-verify"
description = "Check pending migration status"
executable = "cargo"
args = ["--version"]
environments = ["dev"]

[[task]]
name = "migration-check"
description = "Run migration checks"
executable = "cargo"
args = ["--version"]
environments = ["dev"]

[[task]]
name = "schema-dot"
description = "Inspect migration.check overrides"
executable = "cargo"
args = ["--version"]
environments = ["dev"]

[[task]]
name = "deploy"
description = "Deploy the service"
executable = "cargo"
args = ["migration"]
environments = ["migration"]
"#,
    )
    .unwrap();

    let output = task_cli(&project, &data, &["ls", "--search", "MIGRATION"]);
    assert!(output.status.success(), "{:?}", output.stderr);
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        stdout,
        [
            "db-verify: Check pending migration status",
            "  environments: dev",
            "migration-check: Run migration checks",
            "  environments: dev",
            "schema-dot: Inspect migration.check overrides",
            "  environments: dev",
            "",
        ]
        .join("\n")
    );
    assert!(stdout.matches("migration-check:").count() == 1);
    assert!(!stdout.contains("deploy:"));
    assert!(!data.exists());

    let output = task_cli(&project, &data, &["ls", "--search", "WorkSpace", "--json"]);
    assert!(output.status.success(), "{:?}", output.stderr);
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        json!([
            {"name": "workspace-sync", "description": "Sync the workspace", "environments": ["dev"]},
        ])
    );

    let output = task_cli(&project, &data, &["ls", "--search", "migration.check"]);
    assert!(output.status.success(), "{:?}", output.stderr);
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "schema-dot: Inspect migration.check overrides\n  environments: dev\n"
    );

    let output = task_cli(&project, &data, &["ls", "--search", "no-such-task"]);
    assert!(output.status.success(), "{:?}", output.stderr);
    assert!(output.stdout.is_empty());
    let output = task_cli(
        &project,
        &data,
        &["ls", "--search", "no-such-task", "--json"],
    );
    assert!(output.status.success(), "{:?}", output.stderr);
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        json!([])
    );

    let help = task_cli(&project, &data, &["ls", "--help"]);
    assert!(help.status.success(), "{:?}", help.stderr);
    let help = String::from_utf8(help.stdout).unwrap();
    assert!(help.contains("--search"));
    assert!(help.contains("sotto task ls --search migration"));
    assert!(!data.exists());
}

#[test]
fn task_ls_lists_tasks_even_when_executable_is_unavailable() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let data = temp.path().join("sotto-data");
    fs::create_dir_all(&project).unwrap();
    fs::write(
        project.join("sotto.toml"),
        "project_id = \"11111111-1111-1111-1111-111111111111\"\nproject = \"example\"\nenvironment = \"dev\"\n",
    )
    .unwrap();
    fs::write(
        project.join("sotto.tasks.toml"),
        r#"version = 1

[[task]]
name = "custom"
description = "A custom task with missing binary"
executable = "this-binary-definitely-does-not-exist-12345"
environments = ["dev"]
"#,
    )
    .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_sotto"))
        .args(["task", "ls"])
        .current_dir(&project)
        .env("SOTTO_DATA_DIR", &data)
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.contains("custom: A custom task with missing binary"),
        "{stdout}"
    );
    assert!(stdout.contains("environments: dev"), "{stdout}");
    assert!(!data.exists());
}

#[test]
fn task_ls_fails_when_manifest_is_missing() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let data = temp.path().join("sotto-data");
    fs::create_dir_all(&project).unwrap();
    fs::write(
        project.join("sotto.toml"),
        "project_id = \"11111111-1111-1111-1111-111111111111\"\nproject = \"example\"\nenvironment = \"dev\"\n",
    )
    .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_sotto"))
        .args(["task", "ls"])
        .current_dir(&project)
        .env("SOTTO_DATA_DIR", &data)
        .output()
        .unwrap();

    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("sotto.tasks.toml"), "{stderr}");
    assert!(!data.exists());
}

#[test]
fn task_ls_fails_when_manifest_is_invalid_without_partial_output_or_source_echo() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let data = temp.path().join("sotto-data");
    fs::create_dir_all(&project).unwrap();
    fs::write(
        project.join("sotto.toml"),
        "project_id = \"11111111-1111-1111-1111-111111111111\"\nproject = \"example\"\nenvironment = \"dev\"\n",
    )
    .unwrap();
    let malformed_toml = "version = 1\n\n[[task]]\nname = \"valid_prefix\"\nmalformed = true\n";
    fs::write(project.join("sotto.tasks.toml"), malformed_toml).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_sotto"))
        .args(["task", "ls"])
        .current_dir(&project)
        .env("SOTTO_DATA_DIR", &data)
        .output()
        .unwrap();

    assert!(!output.status.success());
    assert!(
        output.stdout.is_empty(),
        "no partial output should be printed on invalid manifest"
    );
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        !stderr.contains("malformed = true"),
        "source TOML text must not be echoed in stderr"
    );
    assert!(!data.exists());
}

// The CLI discovers the project from the child's current directory. Unix resolves
// symlinks such as /var, while Windows preserves the spelling passed to current_dir.
// Canonicalising on Windows would introduce a verbatim prefix and expand short names.
fn displayed_project_root(project: &Path) -> std::path::PathBuf {
    if cfg!(windows) {
        project.to_path_buf()
    } else {
        project.canonicalize().unwrap()
    }
}

#[test]
fn task_show_prints_the_full_declaration_from_a_nested_directory_without_local_state() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let data = temp.path().join("sotto-data");
    let nested = project.join("deep/nested/subdir");
    fs::create_dir_all(&nested).unwrap();
    fs::write(
        project.join("sotto.toml"),
        "project_id = \"11111111-1111-1111-1111-111111111111\"\nproject = \"example\"\nenvironment = \"dev\"\n",
    )
    .unwrap();
    fs::write(
        project.join("sotto.tasks.toml"),
        r#"version = 1

[[task]]
name = "build-docs"
description = "Build the documentation"
executable = "sample-doc-builder"
args = ["build", "getting started.md"]
environments = ["dev", "staging"]
working_directory = "docs"
timeout_seconds = 45
"#,
    )
    .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_sotto"))
        .args(["task", "show", "build-docs"])
        .current_dir(&nested)
        .env("SOTTO_DATA_DIR", &data)
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let root = displayed_project_root(&project);
    let expected = format!(
        "Task: \"build-docs\"\nDescription: Build the documentation\nExecutable: \"sample-doc-builder\"\nArgument 0: \"build\"\nArgument 1: \"getting started.md\"\nWorking directory: {:?}\nExecution timeout: 45 seconds\nEnvironments: dev, staging\nApproval mode: persistent\n",
        root.join("docs")
    );
    assert_eq!(String::from_utf8(output.stdout).unwrap(), expected);
    assert!(!data.exists(), "task show must not initialise local state");
}

#[test]
fn task_show_uses_defaults_and_fails_clearly_for_an_unknown_task() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let data = temp.path().join("sotto-data");
    fs::create_dir_all(&project).unwrap();
    fs::write(
        project.join("sotto.toml"),
        "project_id = \"11111111-1111-1111-1111-111111111111\"\nproject = \"example\"\nenvironment = \"dev\"\n",
    )
    .unwrap();
    fs::write(
        project.join("sotto.tasks.toml"),
        "version = 1\n\n[[task]]\nname = \"test\"\ndescription = \"Run the test suite\"\nexecutable = \"missing-tool-12345\"\nenvironments = [\"dev\"]\n",
    )
    .unwrap();

    let shown = Command::new(env!("CARGO_BIN_EXE_sotto"))
        .args(["task", "show", "test"])
        .current_dir(&project)
        .env("SOTTO_DATA_DIR", &data)
        .output()
        .unwrap();
    assert!(
        shown.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&shown.stderr)
    );
    let root = displayed_project_root(&project);
    let expected = format!(
        "Task: \"test\"\nDescription: Run the test suite\nExecutable: \"missing-tool-12345\"\nArguments: (none)\nWorking directory: {:?}\nExecution timeout: 600 seconds\nEnvironments: dev\nApproval mode: persistent\n",
        root
    );
    assert_eq!(String::from_utf8(shown.stdout).unwrap(), expected);

    let unknown = Command::new(env!("CARGO_BIN_EXE_sotto"))
        .args(["task", "show", "absent"])
        .current_dir(&project)
        .env("SOTTO_DATA_DIR", &data)
        .output()
        .unwrap();
    assert!(!unknown.status.success());
    let stderr = String::from_utf8(unknown.stderr).unwrap();
    assert!(stderr.contains("agent task `absent`"), "{stderr}");
    assert!(!data.exists(), "task show must not initialise local state");
}

#[test]
fn task_show_prints_default_and_explicit_approval_modes_without_local_state() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let data = temp.path().join("sotto-data");
    write_project_config(&project);
    fs::write(
        project.join("sotto.tasks.toml"),
        r#"version = 2

[[task]]
name = "default-mode"
description = "Task omitting approval mode"
executable = "cargo"
environments = ["dev"]

[task.permissions]
secrets = []

[[task]]
name = "once-mode"
description = "Task with explicit once approval"
executable = "cargo"
environments = ["dev"]

[task.permissions]
secrets = []
approval = "once"

[[task]]
name = "session-mode"
description = "Task with explicit session approval"
executable = "cargo"
environments = ["dev"]

[task.permissions]
secrets = []
approval = "session"
"#,
    )
    .unwrap();

    for (name, expected_mode) in [
        ("default-mode", "persistent"),
        ("once-mode", "once"),
        ("session-mode", "session"),
    ] {
        let output = task_cli(&project, &data, &["show", name]);
        assert!(
            output.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(
            stdout.ends_with(&format!("Approval mode: {expected_mode}\n")),
            "{stdout}"
        );
        assert!(!data.exists(), "task show must not initialise local state");
    }
}

#[cfg(unix)]
mod interactive_approval_tests {
    use super::*;
    use std::fs::File;
    use std::io::{Read, Write};
    use std::os::fd::OwnedFd;
    use std::process::{Child, Stdio};
    use std::time::{Duration, Instant};

    use nix::errno::Errno;
    use nix::pty::{openpty, Winsize};
    use nix::sys::termios::{tcgetattr, tcsetattr, LocalFlags, OutputFlags, SetArg};

    struct PtyRun {
        status: std::process::ExitStatus,
        stdout: Vec<u8>,
        stderr: Vec<u8>,
    }

    fn run_on_pty(command: &mut Command, input: &[u8]) -> PtyRun {
        let ws = Winsize {
            ws_row: 24,
            ws_col: 100,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        let stdout_pty = openpty(Some(&ws), None).unwrap();
        let stderr_pty = openpty(Some(&ws), None).unwrap();
        no_echo_no_opost(&stdout_pty.slave);
        no_echo_no_opost(&stderr_pty.slave);
        command
            .stdin(Stdio::from(File::from(
                stdout_pty.slave.try_clone().unwrap(),
            )))
            .stdout(Stdio::from(File::from(
                stdout_pty.slave.try_clone().unwrap(),
            )))
            .stderr(Stdio::from(File::from(
                stderr_pty.slave.try_clone().unwrap(),
            )));
        if !input.is_empty() {
            File::from(stdout_pty.master.try_clone().unwrap())
                .write_all(input)
                .unwrap();
        }
        let mut child = command.spawn().unwrap();
        drop(stdout_pty.slave);
        drop(stderr_pty.slave);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let stdout_reader = read_master(stdout_pty.master);
        let stderr_reader = read_master(stderr_pty.master);
        let status = wait_bounded(&mut child);
        PtyRun {
            status,
            stdout: stdout_reader.join().unwrap(),
            stderr: stderr_reader.join().unwrap(),
        }
    }

    fn no_echo_no_opost(slave: &OwnedFd) {
        let mut termios = tcgetattr(slave).unwrap();
        termios.local_flags.remove(LocalFlags::ECHO);
        termios.local_flags.remove(LocalFlags::ISIG);
        termios.output_flags.remove(OutputFlags::OPOST);
        tcsetattr(slave, SetArg::TCSANOW, &termios).unwrap();
    }

    fn read_master(master: OwnedFd) -> std::thread::JoinHandle<Vec<u8>> {
        std::thread::spawn(move || {
            let mut file = File::from(master);
            let mut collected = Vec::new();
            let mut buffer = [0u8; 2048];
            loop {
                match file.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(read) => collected.extend_from_slice(&buffer[..read]),
                    Err(error) if error.raw_os_error() == Some(Errno::EIO as i32) => break,
                    Err(error) => panic!("reading pseudo terminal: {error}"),
                }
            }
            collected
        })
    }

    fn wait_bounded(child: &mut Child) -> std::process::ExitStatus {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                return status;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("task approval did not finish within 30 seconds");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn project_fixture() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
        let temp = tempdir().unwrap();
        let project = temp.path().join("project");
        let data = temp.path().join("sotto-data");
        fs::create_dir_all(&project).unwrap();
        fs::write(
            project.join("sotto.toml"),
            "project_id = \"11111111-1111-1111-1111-111111111111\"\nproject = \"example\"\nenvironment = \"dev\"\n",
        )
        .unwrap();
        fs::write(
            project.join("sotto.tasks.toml"),
            "version = 1\n\n[[task]]\nname = \"test\"\ndescription = \"Run tests\"\nexecutable = \"cargo\"\nargs = [\"test\", \"--no-fail-fast\"]\nenvironments = [\"dev\", \"stage\"]\nworking_directory = \"crates/cli\"\ntimeout_seconds = 120\n",
        )
        .unwrap();
        (temp, project, data)
    }

    fn task_on_pty(project: &Path, data: &Path, subcommand: &str, input: &[u8]) -> PtyRun {
        run_on_pty(
            task_command(project, data)
                .args([subcommand, "test", "--env", "dev"])
                .env_remove("CI")
                .env("TERM", "xterm-256color"),
            input,
        )
    }

    #[test]
    fn interactive_task_approve_refuses_always_ask() {
        let temp = tempdir().unwrap();
        let project = temp.path().join("project");
        let data = temp.path().join("sotto-data");
        write_v2_approval_task(&project, "always-ask");

        let refused = task_on_pty(&project, &data, "approve", b"y\n");
        let stderr = String::from_utf8_lossy(&refused.stderr);
        assert_eq!(refused.status.code(), Some(1), "{stderr}");
        assert!(
            stderr.contains("confirmation during `sotto task run`"),
            "{stderr}"
        );
        assert!(refused.stdout.is_empty(), "{:?}", refused.stdout);
        assert!(!data.exists());
    }

    #[test]
    fn interactive_always_ask_run_reviews_the_task_and_stores_no_grant_when_declined() {
        let temp = tempdir().unwrap();
        let project = temp.path().join("project");
        let data = temp.path().join("sotto-data");
        write_v2_approval_task(&project, "always-ask");

        let path = project.join("sotto.tasks.toml");
        let text = fs::read_to_string(&path).unwrap();
        fs::write(path, format!("{text}\nephemeral_home = true\n")).unwrap();
        let shown = task_cli(&project, &data, &["show", "test"]);
        assert!(shown.status.success(), "{shown:?}");
        assert!(String::from_utf8_lossy(&shown.stdout).contains("Ephemeral home: fresh"));

        let declined = task_on_pty(&project, &data, "run", b"n\n");
        let stderr = String::from_utf8_lossy(&declined.stderr);
        assert_eq!(declined.status.code(), Some(1), "{stderr}");
        assert!(stderr.contains("Run this task now?"), "{stderr}");
        assert!(stderr.contains("task execution cancelled"), "{stderr}");
        let stdout = String::from_utf8_lossy(&declined.stdout);
        for expected in [
            "Review this task",
            "Approval mode: always-ask",
            "Ephemeral home: fresh",
            "Selected secret names: []",
        ] {
            assert!(stdout.contains(expected), "{stdout}");
        }

        let listed = task_cli(&project, &data, &["approvals", "--json"]);
        assert!(listed.status.success(), "{listed:?}");
        assert_eq!(
            serde_json::from_slice::<Value>(&listed.stdout).unwrap(),
            json!([])
        );
    }

    #[test]
    fn task_check_does_not_consume_a_one_time_approval() {
        let temp = tempdir().unwrap();
        let project = temp.path().join("project");
        let data = temp.path().join("sotto-data");
        write_v2_approval_task(&project, "once");

        let approved = task_on_pty(&project, &data, "approve", b"y\n");
        let stderr = String::from_utf8_lossy(&approved.stderr);
        assert!(approved.status.success(), "{stderr}");
        assert!(stderr.contains("approved task"), "{stderr}");
        let stdout = String::from_utf8_lossy(&approved.stdout);
        assert!(stdout.contains("Approval mode: once"), "{stdout}");

        for _ in 0..2 {
            let checked = task_cli(
                &project,
                &data,
                &["check", "test", "--env", "dev", "--json"],
            );
            assert!(checked.status.success(), "{checked:?}");
            assert_eq!(
                serde_json::from_slice::<Value>(&checked.stdout).unwrap(),
                json!({
                    "task": "test",
                    "environment": "dev",
                    "status": "ready",
                    "reason": null,
                    "exit_code": null,
                }),
            );
        }
        let listed = task_cli(&project, &data, &["approvals", "--json"]);
        assert!(listed.status.success(), "{listed:?}");
        assert_eq!(
            serde_json::from_slice::<Value>(&listed.stdout).unwrap(),
            json!([{"task": "test", "environment": "dev"}]),
        );
        assert!(!data.join("store.db").exists());
    }

    #[test]
    fn approval_shows_the_execution_trust_boundary_then_can_be_listed_and_revoked() {
        let (_temp, project, data) = project_fixture();
        let approved = run_on_pty(
            Command::new(env!("CARGO_BIN_EXE_sotto"))
                .args(["task", "approve", "test", "--env", "dev"])
                .current_dir(&project)
                .env("SOTTO_DATA_DIR", &data)
                .env_remove("CI")
                .env("TERM", "xterm-256color"),
            b"y\n",
        );
        assert!(
            approved.status.success(),
            "stdout: {}\nstderr: {}",
            String::from_utf8_lossy(&approved.stdout),
            String::from_utf8_lossy(&approved.stderr)
        );
        let stdout = String::from_utf8_lossy(&approved.stdout);
        assert!(stdout.contains("Project identity:"), "{stdout}");
        assert!(stdout.contains("Project root:"), "{stdout}");
        assert!(stdout.contains("Description: Run tests"), "{stdout}");
        assert!(stdout.contains("Resolved executable: "), "{stdout}");
        assert!(stdout.contains("cargo"), "{stdout}");
        assert!(stdout.contains("Argument 0: \"test\""), "{stdout}");
        assert!(
            stdout.contains("Argument 1: \"--no-fail-fast\""),
            "{stdout}"
        );
        assert!(stdout.contains("/crates/cli"), "{stdout}");
        assert!(stdout.contains("120 seconds"), "{stdout}");
        assert!(stdout.contains("not a sandbox"), "{stdout}");
        assert!(
            String::from_utf8_lossy(&approved.stderr).contains("approved task"),
            "{}",
            String::from_utf8_lossy(&approved.stderr)
        );
        assert!(!data.join("store.db").exists());

        let listed = Command::new(env!("CARGO_BIN_EXE_sotto"))
            .args(["task", "approvals"])
            .current_dir(&project)
            .env("SOTTO_DATA_DIR", &data)
            .output()
            .unwrap();
        assert!(listed.status.success());
        assert_eq!(
            String::from_utf8(listed.stdout).unwrap(),
            "\"test\" --env \"dev\"\n"
        );

        let revoked = Command::new(env!("CARGO_BIN_EXE_sotto"))
            .args(["task", "revoke", "test", "--env", "dev"])
            .current_dir(&project)
            .env("SOTTO_DATA_DIR", &data)
            .output()
            .unwrap();
        assert!(revoked.status.success());
        let listed = Command::new(env!("CARGO_BIN_EXE_sotto"))
            .args(["task", "approvals"])
            .current_dir(&project)
            .env("SOTTO_DATA_DIR", &data)
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8(listed.stdout).unwrap(),
            "no task approvals for this project\n"
        );
    }

    #[test]
    fn declining_task_approval_does_not_create_a_grant() {
        let (_temp, project, data) = project_fixture();
        let declined = run_on_pty(
            Command::new(env!("CARGO_BIN_EXE_sotto"))
                .args(["task", "approve", "test", "--env", "dev"])
                .current_dir(&project)
                .env("SOTTO_DATA_DIR", &data)
                .env_remove("CI")
                .env("TERM", "xterm-256color"),
            b"n\n",
        );
        assert!(
            declined.status.success(),
            "stdout: {}\nstderr: {}",
            String::from_utf8_lossy(&declined.stdout),
            String::from_utf8_lossy(&declined.stderr)
        );
        assert!(!data.join("task-approvals/approvals.db").exists());
    }

    #[test]
    fn approval_data_cannot_be_written_inside_the_project_checkout() {
        let (_temp, project, _data) = project_fixture();
        let data = project.join(".sotto-data/nested");
        let denied = run_on_pty(
            Command::new(env!("CARGO_BIN_EXE_sotto"))
                .args(["task", "approve", "test", "--env", "dev"])
                .current_dir(&project)
                .env("SOTTO_DATA_DIR", &data)
                .env_remove("CI")
                .env("TERM", "xterm-256color"),
            b"y\n",
        );
        assert!(!denied.status.success());
        assert!(
            String::from_utf8_lossy(&denied.stderr).contains("outside the project checkout"),
            "{}",
            String::from_utf8_lossy(&denied.stderr)
        );
        assert!(
            !project.join(".sotto-data").exists(),
            "containment rejection must happen before creating any project-local state"
        );
    }

    #[cfg(unix)]
    #[test]
    fn approval_data_containment_resolves_existing_symlink_ancestors_before_creation() {
        use std::os::unix::fs::symlink;

        let (temp, project, _data) = project_fixture();
        let project_alias = temp.path().join("project-alias");
        symlink(&project, &project_alias).unwrap();
        let data = temp
            .path()
            .join("missing/../project-alias/.sotto-data/nested");
        let denied = run_on_pty(
            Command::new(env!("CARGO_BIN_EXE_sotto"))
                .args(["task", "approve", "test", "--env", "dev"])
                .current_dir(&project)
                .env("SOTTO_DATA_DIR", &data)
                .env_remove("CI")
                .env("TERM", "xterm-256color"),
            b"y\n",
        );

        assert!(!denied.status.success());
        assert!(
            String::from_utf8_lossy(&denied.stderr).contains("outside the project checkout"),
            "{}",
            String::from_utf8_lossy(&denied.stderr)
        );
        assert!(!project.join(".sotto-data").exists());
    }
}

fn assert_empty_task_history(project: &Path, data: &Path, args: &[&str]) {
    let plain = task_cli(project, data, args);
    let json = task_cli(project, data, &[args, &["--json"]].concat());

    assert!(json.status.success(), "{args:?}: {json:?}");
    assert_eq!(json.stdout, b"[]\n", "{args:?}");
    assert!(json.stderr.is_empty(), "{args:?}: {json:?}");
    assert!(plain.status.success(), "{args:?}: {plain:?}");
    assert!(plain.stdout.is_empty(), "{args:?}: {plain:?}");
    assert_eq!(plain.stderr, b"No matching task runs.\n", "{args:?}");
}

#[test]
fn task_history_explains_empty_history_in_a_fresh_project() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let data = temp.path().join("data");
    write_project_config(&project);

    assert_empty_task_history(&project, &data, &["history"]);
}

#[test]
fn task_history_filters_before_limiting_without_opening_the_vault() {
    use sotto_cli::agent_runner::{TaskRunOutcome, TaskRunStatus};
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let data = temp.path().join("data");
    write_project_config(&project);
    let root = project_root_key(&project.canonicalize().unwrap());
    for (name, env) in [("test", "dev"), ("test", "prod"), ("build", "dev")] {
        let outcome = TaskRunOutcome {
            task_name: name.into(),
            environment: env.into(),
            status: TaskRunStatus::Completed,
            test_summary: None,
            exit_code: Some(0),
        };
        sotto_cli::agent_history::record(&data, PROJECT_ID, &root, &outcome, 23).unwrap();
    }
    let output = task_cli(
        &project,
        &data,
        &["history", "test", "--env", "dev", "--limit", "1", "--json"],
    );
    assert!(output.status.success(), "{:?}", output.stderr);
    let rows: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["task_name"], "test");
    assert_eq!(rows[0]["environment"], "dev");
    assert_eq!(rows[0]["duration_ms"], 23);
    assert_eq!(rows[0].get("source"), Some(&Value::Null));
    assert_eq!(rows[0].get("session_id"), Some(&Value::Null));
    assert!(output.stderr.is_empty(), "{:?}", output.stderr);
    assert_empty_task_history(&project, &data, &["history", "missing"]);
    assert_empty_task_history(&project, &data, &["history", "test", "--env", "staging"]);
    for (flag, valid, invalid) in [
        ("--source", "mcp", "unknown"),
        ("--session", PROJECT_ID, "not-a-session"),
    ] {
        let filtered = task_cli(&project, &data, &["history", flag, valid, "--json"]);
        assert!(filtered.status.success(), "{filtered:?}");
        assert_eq!(
            serde_json::from_slice::<Value>(&filtered.stdout).unwrap(),
            json!([])
        );
        assert!(!task_cli(&project, &data, &["history", flag, invalid])
            .status
            .success());
    }
    assert!(!data.join("store.db").exists());
    for limit in ["0", "1001"] {
        assert!(!task_cli(&project, &data, &["history", "--limit", limit])
            .status
            .success());
    }
}

#[test]
fn task_history_formats_utc_timestamp_without_changing_json_or_order() {
    use sotto_cli::agent_runner::{TaskRunOutcome, TaskRunStatus};

    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let data = temp.path().join("data");
    write_project_config(&project);
    let root = project_root_key(&project.canonicalize().unwrap());

    for (task_name, duration_ms) in [("test", 100), ("older", 1000)] {
        let outcome = TaskRunOutcome {
            task_name: task_name.into(),
            environment: "dev".into(),
            status: TaskRunStatus::Completed,
            test_summary: None,
            exit_code: Some(0),
        };
        sotto_cli::agent_history::record(&data, PROJECT_ID, &root, &outcome, duration_ms).unwrap();
    }

    let history_db = open_test_history(&data);
    history_db
        .execute(
            "UPDATE history SET finished_at_ms = CASE task_name
                WHEN 'test' THEN ?1
                WHEN 'older' THEN ?2
            END",
            [1_704_067_200_123_i64, 1_704_067_199_000_i64],
        )
        .unwrap();
    history_db
        .execute(
            "UPDATE history SET source = 'mcp', session_id = ?1 WHERE task_name = 'older'",
            [PROJECT_ID],
        )
        .unwrap();
    drop(history_db);

    let output = task_cli(&project, &data, &["history"]);
    assert!(output.status.success(), "{:?}", output.stderr);
    assert!(output.stderr.is_empty(), "{:?}", output.stderr);
    let plain = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<_> = plain.lines().collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[0].starts_with(r#"2024-01-01T00:00:00.123Z  "test""#));
    assert!(
        lines[0].ends_with(r#""completed"  100 ms  exit 0  source "unknown"  session "unknown""#)
    );
    assert!(lines[1].starts_with(r#"2023-12-31T23:59:59.000Z  "older""#));

    let output = task_cli(&project, &data, &["history", "--json"]);
    assert!(output.status.success(), "{:?}", output.stderr);
    let rows: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(rows[0]["finished_at_ms"], json!(1_704_067_200_123_i64));
    assert_eq!(rows[0]["duration_ms"], json!(100));
    assert_eq!(rows[0]["task_name"], json!("test"));
    assert_eq!(rows[1]["finished_at_ms"], json!(1_704_067_199_000_i64));
    assert_eq!(rows[1]["duration_ms"], json!(1000));
    assert_eq!(rows[1]["task_name"], json!("older"));

    let duration_args = ["history", "--min-duration-ms", "1000", "--limit", "1"];
    let output = task_cli(&project, &data, &duration_args);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().trim_end(),
        lines[1]
    );

    let output = task_cli(
        &project,
        &data,
        &[duration_args.as_slice(), &["--json"]].concat(),
    );
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        json!([rows[1]])
    );

    for (name, minimum, expected) in [
        ("older", "1000", json!([rows[1]])),
        ("older", "1001", json!([])),
        ("test", "1000", json!([])),
    ] {
        let output = task_cli(
            &project,
            &data,
            &[
                "history",
                name,
                "--env",
                "dev",
                "--source",
                "mcp",
                "--session",
                PROJECT_ID,
                "--min-duration-ms",
                minimum,
                "--limit",
                "1",
                "--json",
            ],
        );
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            serde_json::from_slice::<Value>(&output.stdout).unwrap(),
            expected
        );
    }

    for (minimum, expected) in [
        ("0", json!(rows)),
        ("1001", json!([])),
        ("9223372036854775807", json!([])),
    ] {
        let output = task_cli(
            &project,
            &data,
            &["history", "--min-duration-ms", minimum, "--json"],
        );
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            serde_json::from_slice::<Value>(&output.stdout).unwrap(),
            expected
        );
    }
    for invalid in ["-1", "slow", "9223372036854775808"] {
        let output = task_cli(
            &project,
            &data,
            &["history", &format!("--min-duration-ms={invalid}")],
        );
        assert_eq!(output.status.code(), Some(2), "{output:?}");
    }
    assert!(!data.join("store.db").exists());
}

#[test]
fn task_history_help_examples_run() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let data = temp.path().join("data");
    write_project_config(&project);

    let output = task_cli(&project, &data, &["history", "--help"]);
    assert!(output.status.success(), "{output:?}");
    let help = String::from_utf8(output.stdout).unwrap();
    for example in ["--min-duration-ms 60000 --limit 5", "--session "] {
        let args = help
            .lines()
            .filter_map(|line| line.trim().strip_prefix("sotto task "))
            .find(|line| line.starts_with(&format!("history {example}")))
            .unwrap_or_else(|| panic!("missing example for {example} in {help}"));
        let output = task_cli(
            &project,
            &data,
            &args.split_whitespace().collect::<Vec<_>>(),
        );
        assert!(output.status.success(), "{output:?}");
        if example == "--session " {
            assert_eq!(
                serde_json::from_slice::<Value>(&output.stdout).unwrap(),
                json!([])
            );
        }
    }
}

fn open_test_history(data: &Path) -> rusqlite::Connection {
    #[cfg(windows)]
    let history_root = {
        use sha2::{Digest, Sha256};

        // Match the per-store partition used by agent_history::record on Windows.
        let key = project_root_key(&data.canonicalize().unwrap());
        let partition = format!("{:x}", Sha256::digest(key.as_bytes()));
        std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap())
            .join("sotto")
            .join("history-stores")
            .join(partition)
    };
    #[cfg(not(windows))]
    let history_root = data;
    rusqlite::Connection::open_with_flags(
        history_root.join("task-history/history.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
    )
    .unwrap()
}

#[test]
fn task_history_failure_summary_groups_and_limits_filtered_runs() {
    use sotto_cli::agent_runner::{TaskRunOutcome, TaskRunStatus};

    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let data = temp.path().join("data");
    write_project_config(&project);
    let root = project_root_key(&project.canonicalize().unwrap());
    let seed = TaskRunOutcome {
        task_name: "seed".into(),
        environment: "dev".into(),
        status: TaskRunStatus::Completed,
        test_summary: None,
        exit_code: Some(0),
    };
    sotto_cli::agent_history::record(&data, PROJECT_ID, &root, &seed, 0).unwrap();

    let other_session = "22222222-2222-2222-2222-222222222222";
    let database = open_test_history(&data);
    database.execute("DELETE FROM history", []).unwrap();
    let insert = |time, name, env, status, (id, checkout, source, session)| {
        database
            .execute(
                "INSERT INTO history
                    (finished_at_ms, task_name, environment, status, project_id, project_root, source, session_id, duration_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?1)",
                rusqlite::params![time, name, env, status, id, checkout, source, session],
            )
            .unwrap();
    };
    for (time, name, env, status) in [
        (1, "test", "staging", "failed"),
        (2, "test", "staging", "failed"),
        (3, "test", "prod", "timed_out"),
        (4, "test", "staging", "completed"),
        (5, "build", "staging", "could_not_start"),
        (6, "build", "staging", "wait_failed"),
        (7, "lint", "dev", "cancelled"),
    ] {
        insert(
            time,
            name,
            env,
            status,
            (PROJECT_ID, root.as_str(), "mcp", PROJECT_ID),
        );
    }
    for (time, scope) in [
        (8, (other_session, root.as_str(), "mcp", PROJECT_ID)),
        (9, (PROJECT_ID, "different checkout", "mcp", PROJECT_ID)),
        (10, (PROJECT_ID, root.as_str(), "cli", PROJECT_ID)),
        (11, (PROJECT_ID, root.as_str(), "mcp", other_session)),
    ] {
        insert(time, "test", "staging", "failed", scope);
    }
    drop(database);

    let run = |args: &[&str]| {
        let output = task_cli(&project, &data, args);
        assert!(output.status.success(), "{output:?}");
        assert!(output.stderr.is_empty(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let filters = [
        "history",
        "--failure-summary",
        "--source",
        "mcp",
        "--session",
        PROJECT_ID,
    ];
    let summary_json = |args: &[&str]| -> Value {
        serde_json::from_str(&run(&[&filters, args, &["--json"]].concat())).unwrap()
    };
    assert_eq!(
        summary_json(&[]),
        json!({"examined": 7, "groups": [
            {"task_name": "build", "environment": "staging", "failed": 0, "timed_out": 0,
                "could_not_start": 1, "wait_failed": 1, "latest_failure_at_ms": 6},
            {"task_name": "test", "environment": "prod", "failed": 0, "timed_out": 1,
                "could_not_start": 0, "wait_failed": 0, "latest_failure_at_ms": 3},
            {"task_name": "test", "environment": "staging", "failed": 2, "timed_out": 0,
                "could_not_start": 0, "wait_failed": 0, "latest_failure_at_ms": 2}
        ]})
    );
    assert_eq!(
        summary_json(&["test", "--env", "staging", "--limit", "2"]),
        json!({"examined": 2, "groups": [
            {"task_name": "test", "environment": "staging", "failed": 1, "timed_out": 0,
                "could_not_start": 0, "wait_failed": 0, "latest_failure_at_ms": 2}
        ]})
    );
    assert_eq!(
        summary_json(&["test", "--env", "staging", "--min-duration-ms", "3"]),
        json!({"examined": 1, "groups": []})
    );
    let human = run(&filters);
    assert_eq!(human.lines().collect::<Vec<_>>(), [
        "Examined 7 runs.",
        "\"build\"  \"staging\"  failed 0  timed out 0  could not start 1  wait failed 1  latest failure 1970-01-01T00:00:00.006Z",
        "\"test\"  \"prod\"  failed 0  timed out 1  could not start 0  wait failed 0  latest failure 1970-01-01T00:00:00.003Z",
        "\"test\"  \"staging\"  failed 2  timed out 0  could not start 0  wait failed 0  latest failure 1970-01-01T00:00:00.002Z",
    ]);
    assert_eq!(
        summary_json(&["missing"]),
        json!({"examined": 0, "groups": []})
    );
    assert_eq!(
        summary_json(&["lint"]),
        json!({"examined": 1, "groups": []})
    );
    assert_eq!(
        run(&["history", "--failure-summary", "missing"]),
        "Examined 0 runs.\nNo matching task runs.\n"
    );
    assert_eq!(
        run(&["history", "--failure-summary", "lint"]),
        "Examined 1 run.\nNo failures in the examined task runs.\n"
    );
    assert!(!data.join("store.db").exists());
}
