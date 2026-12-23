use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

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

fn session_status(project: &Path, data: &Path, id: &str, extra: &[&str]) -> Value {
    let mut args = vec!["session", "status", id];
    args.extend_from_slice(extra);
    json_output(cli(project, data, &args))
}

fn update_session_runs(data: &Path, id: &str, runs: u32, expires_at_ms: Option<i64>) {
    let connection = rusqlite::Connection::open(data.join("task-approvals/approvals.db")).unwrap();
    let updated = connection
        .execute(
            "UPDATE agent_sessions
             SET runs = ?1, expires_at_ms = COALESCE(?2, expires_at_ms)
             WHERE id = ?3",
            rusqlite::params![runs, expires_at_ms, id],
        )
        .unwrap();
    assert_eq!(updated, 1);
}

#[test]
fn session_fleet_reports_scoped_inventory_lifecycle_and_environment_filter() {
    let (temp, project, data) = project_fixture();
    let parent = create_session(&project, &data);
    let id = parent["id"].as_str().unwrap();
    let fleet = |root: &Path, env: &str| {
        json_output(cli(
            root,
            &data,
            &["session", "fleet", "--env", env, "--json"],
        ))
    };
    assert_eq!(
        fleet(&project, "dev"),
        json!({
            "version": 1, "project_id": PROJECT_ID, "environment": "dev",
            "counts": {"active": 1, "revoked": 0, "expired": 0, "exhausted": 0},
            "sessions": [{
                "session_id": id, "parent_id": null, "environment": "dev",
                "state": "active", "remaining_runs": 2, "expires_at_ms": parent["expires_at_ms"]
            }]
        })
    );
    assert_eq!(fleet(&project, "other")["sessions"], json!([]));
    let rejected = cli(
        &project,
        &data,
        &["session", "fleet", "--env", "", "--json"],
    );
    assert!(!rejected.status.success());
    assert!(rejected.stdout.is_empty());

    let other = temp.path().join("other-checkout");
    fs::create_dir_all(&other).unwrap();
    write_project_config(&other);
    assert_eq!(fleet(&other, "dev")["sessions"], json!([]));

    json_output(delegate(&project, &data, id));
    assert!(cli(&project, &data, &["session", "revoke", id])
        .status
        .success());
    let human = cli(&project, &data, &["session", "fleet"]);
    assert!(human.status.success(), "{human:?}");
    let human = String::from_utf8(human.stdout).unwrap();
    assert!(human.contains("2 revoked"));
    assert!(human.contains(&format!("parent {id}")));
    assert!(!data.join("store.db").exists());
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

#[test]
fn session_status_reports_metadata_lifecycle_precedence_and_parent_budget() {
    let (_temp, project, data) = project_fixture();
    let parent = create_session(&project, &data);
    let parent_id = parent["id"].as_str().unwrap();
    assert_eq!(
        session_status(&project, &data, parent_id, &["--json"]),
        json!({
            "session_id": parent_id,
            "parent_id": null,
            "state": "active",
            "remaining_runs": 2,
            "expires_at_ms": parent["expires_at_ms"],
        })
    );

    let child = json_output(delegate(&project, &data, parent_id));
    let child_id = child["id"].as_str().unwrap();
    assert_eq!(
        session_status(&project, &data, child_id, &["--json"]),
        json!({
            "session_id": child_id,
            "parent_id": parent_id,
            "state": "active",
            "remaining_runs": 2,
            "expires_at_ms": child["expires_at_ms"],
        })
    );

    update_session_runs(&data, parent_id, 1, None);
    assert_eq!(
        session_status(&project, &data, child_id, &["--json"])["remaining_runs"],
        1,
        "child budget must be capped by the parent's remaining runs"
    );

    let exhausted = create_session(&project, &data);
    let exhausted_id = exhausted["id"].as_str().unwrap();
    update_session_runs(&data, exhausted_id, 2, None);
    assert_eq!(
        session_status(&project, &data, exhausted_id, &["--json"]),
        json!({
            "session_id": exhausted_id,
            "parent_id": null,
            "state": "exhausted",
            "remaining_runs": 0,
            "expires_at_ms": exhausted["expires_at_ms"],
        })
    );

    let expired = create_session(&project, &data);
    let expired_id = expired["id"].as_str().unwrap();
    update_session_runs(&data, expired_id, 2, Some(0));
    assert_eq!(
        session_status(&project, &data, expired_id, &["--json"]),
        json!({
            "session_id": expired_id,
            "parent_id": null,
            "state": "expired",
            "remaining_runs": 0,
            "expires_at_ms": 0,
        }),
        "expiry takes precedence over exhaustion"
    );
    assert!(cli(&project, &data, &["session", "revoke", expired_id])
        .status
        .success());
    assert_eq!(
        session_status(&project, &data, expired_id, &["--json"])["state"],
        "revoked",
        "revocation takes precedence over expiry and exhaustion"
    );
    assert!(!data.join("store.db").exists());
}

#[test]
fn session_status_validates_ids_options_and_checkout_scope() {
    let (temp, project, data) = project_fixture();
    let created = create_session(&project, &data);
    let id = created["id"].as_str().unwrap();
    for args in [
        vec![
            "session",
            "status",
            "AAAAAAAA-AAAA-4AAA-8AAA-AAAAAAAAAAAA",
            "--json",
        ],
        vec!["session", "status", "not-a-uuid", "--json"],
        vec!["session", "status", id, "--wait", "0"],
        vec!["session", "status", id, "--wait", "301"],
        vec!["session", "status", id, "--wait", "invalid"],
    ] {
        let output = cli(&project, &data, &args);
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(output.stdout.is_empty());
    }

    let other = temp.path().join("other-checkout");
    fs::create_dir_all(&other).unwrap();
    write_project_config(&other);
    write_task_manifest(&other, "test", "--version");
    let isolated = cli(&other, &data, &["session", "status", id, "--json"]);
    assert!(!isolated.status.success());
    assert!(!data.join("store.db").exists());
}

#[test]
fn session_status_waits_to_deadline_and_returns_a_revoked_snapshot() {
    let (_temp, project, data) = project_fixture();
    let created = create_session(&project, &data);
    let id = created["id"].as_str().unwrap();
    let expires_at_ms = created["expires_at_ms"].as_i64().unwrap();

    let started = Instant::now();
    assert_eq!(
        session_status(&project, &data, id, &["--wait", "1", "--json"]),
        json!({
            "session_id": id,
            "parent_id": null,
            "state": "active",
            "remaining_runs": 2,
            "expires_at_ms": expires_at_ms,
        })
    );
    assert!(started.elapsed() >= Duration::from_millis(900));

    let waiting = Command::new(env!("CARGO_BIN_EXE_sotto"))
        .args(["session", "status", id, "--wait", "2", "--json"])
        .current_dir(&project)
        .env("SOTTO_DATA_DIR", &data)
        .env("CI", "true")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(cli(&project, &data, &["session", "revoke", id])
        .status
        .success());
    let output = waiting.wait_with_output().unwrap();
    assert_eq!(
        json_output(output),
        json!({
            "session_id": id,
            "parent_id": null,
            "state": "revoked",
            "remaining_runs": 0,
            "expires_at_ms": expires_at_ms,
        })
    );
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

#[test]
fn sequence_keeps_results_when_revocation_fails() {
    let (_temp, project, data) = project_fixture();
    create_session(&project, &data);
    rusqlite::Connection::open(data.join("task-approvals/approvals.db"))
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER refuse_cleanup BEFORE UPDATE OF revoked ON agent_sessions
             BEGIN SELECT RAISE(ABORT, 'fixture cleanup failure'); END;",
        )
        .unwrap();
    let output = cli(
        &project,
        &data,
        &[
            "session", "run", "--name", "cleanup", "--tasks", "test", "--env", "dev", "--json",
        ],
    );
    assert!(!output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["revoked"], false);
    assert_eq!(report["status"], "blocked");
    assert_eq!(report["results"][0]["reason"], "approval_required");
    let id = report["session_id"].as_str().unwrap();
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("could not revoke") && error.contains(id));
    assert_eq!(
        session_status(&project, &data, id, &["--json"])["state"],
        "active"
    );
}

fn revoke_many(project: &Path, data: &Path, ids: &[&str], options: &[&str]) -> Output {
    let mut args = vec!["session", "revoke-many"];
    args.extend_from_slice(ids);
    args.extend_from_slice(options);
    cli(project, data, &args)
}

fn revoked_audit_ids(project: &Path, data: &Path) -> Vec<String> {
    let audit = json_output(cli(project, data, &["session", "audit", "--json"]));
    let mut ids = audit
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["kind"] == "revoked")
        .map(|entry| entry["session_id"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    ids.sort();
    ids
}

#[test]
fn revoke_many_previews_and_applies_in_input_order_with_idempotent_audit() {
    let (_temp, project, data) = project_fixture();
    let parent = create_session(&project, &data);
    let id = parent["id"].as_str().unwrap();
    let worker = json_output(delegate(&project, &data, id));
    let child = worker["id"].as_str().unwrap();
    let ids = [child, id];
    let mut expected = json!({
        "version": 1, "environment": "dev", "applied": false,
        "targets": [
            {"session_id": child, "already_revoked": false},
            {"session_id": id, "already_revoked": false}
        ]
    });
    let preview = json_output(revoke_many(
        &project,
        &data,
        &ids,
        &["--env", "dev", "--json"],
    ));
    assert_eq!(preview, expected);
    assert!(revoked_audit_ids(&project, &data).is_empty());
    let apply = || {
        json_output(revoke_many(
            &project,
            &data,
            &ids,
            &["--env", "dev", "--json", "--apply"],
        ))
    };
    expected["applied"] = json!(true);
    assert_eq!(apply(), expected);
    for target in expected["targets"].as_array_mut().unwrap() {
        target["already_revoked"] = json!(true);
    }
    assert_eq!(apply(), expected);
    let mut events = ids;
    events.sort();
    assert_eq!(revoked_audit_ids(&project, &data), events);
    assert!(!data.join("store.db").exists());
}

#[test]
fn revoke_many_rejects_invalid_and_mixed_scope_batches_before_writes() {
    let (_temp, project, data) = project_fixture();
    let first = create_session(&project, &data);
    let id = first["id"].as_str().unwrap();
    let apply = ["--env", "dev", "--apply"];
    for invalid in [
        revoke_many(&project, &data, &[id], &["--apply"]),
        revoke_many(&project, &data, &[id, id], &apply),
        revoke_many(&project, &data, &[], &apply),
        revoke_many(
            &project,
            &data,
            &[id, "AAAAAAAA-AAAA-4AAA-8AAA-AAAAAAAAAAAA"],
            &apply,
        ),
    ] {
        assert!(!invalid.status.success(), "{invalid:?}");
    }
    let db = rusqlite::Connection::open(data.join("task-approvals/approvals.db")).unwrap();
    for field in ["environment", "project_id", "project_root"] {
        let other = create_session(&project, &data);
        let other_id = other["id"].as_str().unwrap();
        db.execute(
            &format!("UPDATE agent_sessions SET {field} = 'other' WHERE id = ?1"),
            [other_id],
        )
        .unwrap();
        let refused = revoke_many(&project, &data, &[id, other_id], &apply);
        assert!(!refused.status.success(), "{field}: {refused:?}");
    }
    assert_eq!(
        session_status(&project, &data, id, &["--json"])["state"],
        "active"
    );
    assert!(revoked_audit_ids(&project, &data).is_empty());
    assert!(!data.join("store.db").exists());
}
