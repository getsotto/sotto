use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{json, Value};
use sotto_cli::agent_approvals::{approval_fingerprint, project_root_key, ApprovalStore};
use sotto_cli::agent_tasks::TaskManifest;
use tempfile::{tempdir, TempDir};

const PROJECT_ID: &str = "11111111-1111-1111-1111-111111111111";

fn project_fixture() -> (TempDir, PathBuf, PathBuf) {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let data = temp.path().join("sotto-data");
    fs::create_dir_all(&project).unwrap();
    write_project_config(&project);
    write_task_manifest(&project, "test", "--version");
    (temp, project, data)
}

fn write_project_config(project: &Path) {
    fs::write(
        project.join("sotto.toml"),
        format!("project_id = \"{PROJECT_ID}\"\nproject = \"example\"\nenvironment = \"dev\"\n"),
    )
    .unwrap();
}

fn write_task_manifest(project: &Path, task: &str, arg: &str) {
    fs::write(
        project.join("sotto.tasks.toml"),
        format!(
            "version = 1\n\n[[task]]\nname = \"{task}\"\ndescription = \"Fixture task\"\nexecutable = {:?}\nargs = [\"{arg}\"]\nenvironments = [\"dev\"]\n",
            std::env::current_exe().unwrap().to_string_lossy()
        ),
    )
    .unwrap();
}

fn cli(project: &Path, data: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_sotto"))
        .args(args)
        .current_dir(project)
        .env("SOTTO_DATA_DIR", data)
        .env("CI", "true")
        .output()
        .unwrap()
}

fn json_output(output: Output) -> Value {
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    serde_json::from_slice(&output.stdout).unwrap()
}

fn create_session(project: &Path, data: &Path) -> Value {
    json_output(cli(
        project,
        data,
        &[
            "session",
            "create",
            "--name",
            "ci",
            "--tasks",
            "test",
            "--env",
            "dev",
            "--ttl",
            "30m",
            "--max-runs",
            "2",
            "--json",
        ],
    ))
}

fn task_check(project: &Path, data: &Path, id: &str) -> Output {
    cli(
        project,
        data,
        &[
            "task",
            "check",
            "test",
            "--env",
            "dev",
            "--session",
            id,
            "--json",
        ],
    )
}

#[test]
fn session_create_list_inspect_revoke_is_project_scoped_and_creates_no_vault_or_grant() {
    let (temp, project, data) = project_fixture();
    let created = create_session(&project, &data);
    assert_eq!(created["name"], "ci");
    assert_eq!(created["environment"], "dev");
    assert_eq!(created["tasks"], json!(["test"]));
    assert_eq!(created["runs"], 0);
    assert_eq!(created["max_runs"], 2);
    assert_eq!(created["revoked"], false);
    assert!(created["id"].as_str().is_some_and(|id| !id.is_empty()));
    assert!(created["expires_at_ms"].as_u64().is_some());

    let id = created["id"].as_str().unwrap();
    assert_eq!(
        json_output(cli(&project, &data, &["session", "ls", "--json"])),
        json!([created])
    );
    assert_eq!(
        json_output(cli(&project, &data, &["session", "inspect", id, "--json"])),
        created
    );

    let other = temp.path().join("other-checkout");
    fs::create_dir_all(&other).unwrap();
    write_project_config(&other);
    write_task_manifest(&other, "test", "--version");
    assert_eq!(
        json_output(cli(&other, &data, &["session", "ls", "--json"])),
        json!([])
    );
    let denied = task_check(&other, &data, id);
    assert!(!denied.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&denied.stdout).unwrap()["reason"],
        "agent_session_denied"
    );

    let no_approval = task_check(&project, &data, id);
    assert!(!no_approval.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&no_approval.stdout).unwrap()["reason"],
        "approval_required"
    );

    // Session metadata and approvals must not initialise the secret store or create a grant.
    assert!(!data.join("store.db").exists());
    assert!(ApprovalStore::open(&data)
        .unwrap()
        .list(
            PROJECT_ID,
            &project_root_key(&fs::canonicalize(&project).unwrap())
        )
        .unwrap()
        .is_empty());
    cli(&project, &data, &["session", "revoke", id])
        .status
        .success()
        .then_some(())
        .expect("session revocation should succeed");
    let revoked = json_output(cli(&project, &data, &["session", "inspect", id, "--json"]));
    assert_eq!(revoked["revoked"], true);
    let denied = task_check(&project, &data, id);
    assert_eq!(
        serde_json::from_slice::<Value>(&denied.stdout).unwrap()["reason"],
        "agent_session_denied"
    );
}

fn approve_test(project: &Path, data: &Path) {
    let root = fs::canonicalize(project).unwrap();
    let manifest = TaskManifest::load_from(&root).unwrap();
    let executable = manifest.tasks()[0].resolve_executable(&root).unwrap();
    let fingerprint =
        approval_fingerprint(&manifest.fingerprint_for("test").unwrap(), &executable).unwrap();
    ApprovalStore::open(data)
        .unwrap()
        .approve(
            PROJECT_ID,
            &project_root_key(&root),
            "test",
            "dev",
            &fingerprint,
        )
        .unwrap();
}

#[test]
fn sequence_checks_later_approvals_before_opening_the_vault() {
    let (_temp, project, data) = project_fixture();
    let path = project.join("sotto.tasks.toml");
    let manifest = fs::read_to_string(&path).unwrap();
    let second = manifest
        .split_once("[[task]]")
        .unwrap()
        .1
        .replace("\"test\"", "\"later\"");
    fs::write(path, format!("{manifest}\n[[task]]{second}")).unwrap();
    approve_test(&project, &data);

    let output = cli(
        &project,
        &data,
        &[
            "session",
            "run",
            "--name",
            "ci",
            "--tasks",
            "test,later",
            "--env",
            "dev",
            "--json",
        ],
    );
    assert!(!output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        report["results"],
        json!([{
            "task": "later", "status": "blocked", "exit_code": null, "reason": "approval_required"
        }])
    );
    let id = report["session_id"].as_str().unwrap();
    let session = json_output(cli(&project, &data, &["session", "inspect", id, "--json"]));
    assert_eq!(session["max_runs"], 2);
    assert_eq!(session["runs"], 0);
    assert_eq!(session["revoked"], true);
    assert!(!data.join("store.db").exists());
}

#[test]
fn task_check_with_session_uses_session_bound_approval_without_consuming_it() {
    let (_temp, project, data) = project_fixture();
    let created = create_session(&project, &data);
    let id = created["id"].as_str().unwrap();
    approve_test(&project, &data);

    for _ in 0..2 {
        let output = task_check(&project, &data, id);
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            serde_json::from_slice::<Value>(&output.stdout).unwrap()["status"],
            "ready"
        );
    }

    write_task_manifest(&project, "test", "--help");
    let changed = task_check(&project, &data, id);
    assert!(!changed.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&changed.stdout).unwrap()["reason"],
        "agent_session_denied"
    );
}

#[test]
fn session_creation_rejects_invalid_ttl_and_unknown_tasks() {
    let (_temp, project, data) = project_fixture();
    for args in [
        vec![
            "session",
            "create",
            "--name",
            "ci",
            "--tasks",
            "test",
            "--env",
            "dev",
            "--ttl",
            "0s",
            "--max-runs",
            "2",
            "--json",
        ],
        vec![
            "session",
            "create",
            "--name",
            "ci",
            "--tasks",
            "missing",
            "--env",
            "dev",
            "--ttl",
            "30m",
            "--max-runs",
            "2",
            "--json",
        ],
    ] {
        let output = cli(&project, &data, &args);
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
    }
    assert!(!data.join("store.db").exists());
}

fn delegate(project: &Path, data: &Path, parent: &str) -> Output {
    cli(
        project,
        data,
        &[
            "session",
            "delegate",
            parent,
            "--name",
            "worker",
            "--tasks",
            "test",
            "--env",
            "dev",
            "--ttl",
            "5m",
            "--max-runs",
            "2",
            "--json",
        ],
    )
}

#[test]
fn delegation_rejects_stale_revoked_and_out_of_scope_parents() {
    let (temp, project, data) = project_fixture();
    let parent = create_session(&project, &data);
    let id = parent["id"].as_str().unwrap();
    assert!(parent.get("parent_id").is_none());

    let other = temp.path().join("other-checkout");
    fs::create_dir_all(&other).unwrap();
    write_project_config(&other);
    write_task_manifest(&other, "test", "--version");
    assert!(!delegate(&other, &data, id).status.success());

    write_task_manifest(&project, "test", "--help");
    assert!(!delegate(&project, &data, id).status.success());
    assert_eq!(
        json_output(cli(&project, &data, &["session", "ls", "--json"])),
        json!([parent])
    );

    write_task_manifest(&project, "test", "--version");
    let child = json_output(delegate(&project, &data, id));
    assert_eq!(child["parent_id"], id);
    assert_eq!(child["name"], "worker");
    assert_eq!(child["tasks"], json!(["test"]));
    assert_eq!(child["environment"], "dev");
    assert_eq!(child["max_runs"], 2);
    assert_eq!(child["runs"], 0);
    assert!(child["expires_at_ms"].as_u64().unwrap() < parent["expires_at_ms"].as_u64().unwrap());
    let child_id = child["id"].as_str().unwrap();
    assert!(!delegate(&project, &data, child_id).status.success());

    for (session_id, is_child) in [(id, false), (child_id, true)] {
        let output = cli(&project, &data, &["session", "inspect", session_id]);
        assert!(output.status.success());
        assert_eq!(
            String::from_utf8(output.stdout)
                .unwrap()
                .contains(&format!("parent {id}")),
            is_child
        );
    }

    let denied = task_check(&project, &data, child_id);
    assert!(!denied.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&denied.stdout).unwrap()["reason"],
        "approval_required"
    );
    assert!(!data.join("store.db").exists());

    assert!(cli(&project, &data, &["session", "revoke", id])
        .status
        .success());
    assert!(!delegate(&project, &data, id).status.success());
    let denied = task_check(&project, &data, child_id);
    assert!(!denied.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&denied.stdout).unwrap()["reason"],
        "agent_session_denied"
    );
}

#[test]
fn delegation_requires_explicit_scope_and_budget() {
    let (_temp, project, data) = project_fixture();
    let parent = create_session(&project, &data);
    let id = parent["id"].as_str().unwrap();
    let options = [
        ["--name", "worker"],
        ["--tasks", "test"],
        ["--env", "dev"],
        ["--max-runs", "2"],
    ];
    for omitted in 0..options.len() {
        let mut args = vec!["session", "delegate", id, "--json"];
        for (index, option) in options.iter().enumerate() {
            if index != omitted {
                args.extend(option);
            }
        }
        let output = cli(&project, &data, &args);
        assert!(
            !output.status.success(),
            "accepted missing {}",
            options[omitted][0]
        );
        assert!(output.stdout.is_empty());
    }
    let mut args = vec!["session", "delegate", id, "--json"];
    args.extend(options.into_iter().flatten());
    let child = json_output(cli(&project, &data, &args));
    assert_eq!(child["expires_at_ms"], parent["expires_at_ms"]);
}

#[test]
fn session_audit_reports_only_scoped_event_metadata() {
    let (temp, project, data) = project_fixture();
    write_task_manifest(&project, "test", "--fixture-secret-argument");
    let parent = create_session(&project, &data);
    let parent_id = parent["id"].as_str().unwrap();
    let worker = json_output(cli(
        &project,
        &data,
        &[
            "session",
            "delegate",
            parent_id,
            "--name",
            "fixture-secret-label",
            "--max-runs",
            "1",
            "--tasks",
            "test",
            "--env",
            "dev",
            "--json",
        ],
    ));
    let worker_id = worker["id"].as_str().unwrap();
    assert!(cli(&project, &data, &["session", "revoke", parent_id])
        .status
        .success());
    assert!(cli(&project, &data, &["session", "revoke", parent_id])
        .status
        .success());

    let audit = json_output(cli(&project, &data, &["session", "audit", "--json"]));
    let entries = audit.as_array().unwrap();
    assert_eq!(entries.len(), 3);
    for (entry, (kind, session, parent)) in entries.iter().zip([
        ("revoked", parent_id, None),
        ("delegated", worker_id, Some(parent_id)),
        ("created", parent_id, None),
    ]) {
        assert_eq!(
            *entry,
            json!({
                "id": entry["id"].as_i64().unwrap(),
                "at_ms": entry["at_ms"].as_i64().unwrap(),
                "kind": kind,
                "session_id": session,
                "parent_id": parent,
                "task": null,
            })
        );
    }
    assert!(entries
        .windows(2)
        .all(|pair| pair[0]["id"].as_i64().unwrap() > pair[1]["id"].as_i64().unwrap()));

    for (session, index) in [(parent_id, 0), (worker_id, 1)] {
        assert_eq!(
            json_output(cli(
                &project,
                &data,
                &[
                    "session",
                    "audit",
                    "--session",
                    session,
                    "--limit",
                    "1",
                    "--json"
                ],
            )),
            json!([entries[index]])
        );
    }
    assert_eq!(
        json_output(cli(
            &project,
            &data,
            &[
                "session",
                "audit",
                "--session",
                parent_id,
                "--limit",
                "1000",
                "--json"
            ],
        )),
        json!([entries[0], entries[2]])
    );

    let other_checkout = temp.path().join("other");
    fs::create_dir(&other_checkout).unwrap();
    write_project_config(&other_checkout);
    assert_eq!(
        json_output(cli(&other_checkout, &data, &["session", "audit", "--json"])),
        json!([])
    );

    let human = cli(&project, &data, &["session", "audit"]);
    assert!(human.status.success(), "{human:?}");
    assert!(!String::from_utf8(human.stdout)
        .unwrap()
        .contains("fixture-secret"));
}

#[test]
fn session_audit_defaults_to_twenty_and_validates_options() {
    let (_temp, project, data) = project_fixture();
    for _ in 0..21 {
        create_session(&project, &data);
    }
    let audit = json_output(cli(&project, &data, &["session", "audit", "--json"]));
    let all = json_output(cli(
        &project,
        &data,
        &["session", "audit", "--limit", "21", "--json"],
    ));
    assert_eq!(all.as_array().unwrap().len(), 21);
    assert_eq!(audit.as_array().unwrap(), &all.as_array().unwrap()[..20]);

    for (option, value) in [
        ("--limit", "0"),
        ("--limit", "1001"),
        ("--session", "invalid"),
        ("--session", "AAAAAAAA-AAAA-AAAA-AAAA-AAAAAAAAAAAA"),
    ] {
        let output = cli(&project, &data, &["session", "audit", option, value]);
        assert_eq!(output.status.code(), Some(2), "{output:?}");
    }
}
