use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::{json, Value};
use tempfile::{tempdir, TempDir};

const PROJECT_ID: &str = "11111111-1111-1111-1111-111111111111";

fn project_fixture() -> (TempDir, PathBuf, PathBuf) {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let data = temp.path().join("sotto-data");
    fs::create_dir_all(&project).unwrap();
    write_project_config(&project);
    fs::create_dir_all(&data).unwrap();
    let store = sotto_cli::store::Store::open(&data.join("store.db")).unwrap();
    store
        .create_project_with_id(PROJECT_ID, "broker fixture")
        .unwrap();
    store
        .create_environment("fixture-env", PROJECT_ID, "dev", b"fixture")
        .unwrap();
    (temp, project, data)
}

fn write_project_config(project: &Path) {
    fs::write(
        project.join("sotto.toml"),
        format!(
            "project_id = \"{PROJECT_ID}\"\nproject = \"broker fixture\"\nenvironment = \"dev\"\n"
        ),
    )
    .unwrap();
}

fn broker(project: &Path, data: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_sotto"))
        .arg("--env")
        .arg("dev")
        .args(args)
        .current_dir(project)
        .env("SOTTO_DATA_DIR", data)
        .env("CI", "true")
        .env_remove("SOTTO_TOKEN")
        .env_remove("SOTTO_PASSWORD")
        .env_remove("SOTTO_SECRET_KEY")
        .output()
        .unwrap()
}

fn broker_with_input(project: &Path, data: &Path, args: &[&str], input: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_sotto"))
        .arg("--env")
        .arg("dev")
        .args(args)
        .current_dir(project)
        .env("SOTTO_DATA_DIR", data)
        .env("CI", "true")
        .env_remove("SOTTO_TOKEN")
        .env_remove("SOTTO_PASSWORD")
        .env_remove("SOTTO_SECRET_KEY")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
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

fn create_grant(project: &Path, data: &Path) -> Value {
    let result = json_output(broker(project, data, &valid_grant_args()));
    // Keep subprocess tests independent of the host keychain.
    fs::rename(data.join("store.db"), data.join("offline.db")).unwrap();
    result
}

fn valid_grant_args() -> Vec<&'static str> {
    vec![
        "broker",
        "grant",
        "--provider",
        "openai",
        "--credential",
        "OPENAI_API_KEY",
        "--models",
        "gpt-4.1-mini",
        "--ttl",
        "30m",
        "--max-requests",
        "2",
        "--max-output-tokens",
        "64",
        "--total-output-tokens",
        "100",
    ]
}

fn serve(project: &Path, data: &Path, id: &str, model: &str) -> Value {
    let input = format!(
        "{}\n",
        json!({
            "model": model,
            "input": "synthetic broker request",
            "max_output_tokens": 8,
        })
    );
    let output = broker_with_input(project, data, &["broker", "serve", "--grant", id], &input);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn usage_is_checkout_scoped_and_omits_grant_metadata() {
    let (temp, project, data) = project_fixture();
    let grant = create_grant(&project, &data);
    let usage = |root: &Path| json_output(broker(root, &data, &["broker", "usage"]));
    let report = usage(&project);
    assert_eq!(report["version"], 1);
    assert_eq!(report["totals"]["grants"], 1);
    assert_eq!(report["totals"]["remaining_requests"], 2);
    assert_eq!(report["providers"][0]["provider"], "openai");
    assert_eq!(report["providers"][0]["remaining_output_tokens"], 100);
    let text = report.to_string();
    for field in ["id", "credential", "environment"] {
        assert!(!text.contains(grant[field].as_str().unwrap()));
    }
    assert!(!text.contains("gpt-4.1-mini"));

    let id = grant["id"].as_str().unwrap();
    let reduced = broker(
        &project,
        &data,
        &["broker", "tighten", id, "--total-output-tokens", "40"],
    );
    assert!(reduced.status.success());
    let updated = usage(&project);
    assert_eq!(updated["totals"]["remaining_output_tokens"], 40);
    assert_eq!(updated["providers"][0]["remaining_output_tokens"], 40);
    assert_eq!(updated["totals"]["remaining_requests"], 2);

    let other = temp.path().join("other");
    fs::create_dir(&other).unwrap();
    write_project_config(&other);
    assert_eq!(usage(&other)["providers"], json!([]));
}

#[test]
fn grants_are_project_scoped_persist_revocation_and_serve_without_unlocking() {
    let (temp, project, data) = project_fixture();
    let created = create_grant(&project, &data);
    let id = created["id"].as_str().expect("grant id");
    assert!(!id.is_empty());

    let listed = json_output(broker(&project, &data, &["broker", "ls"]));
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["id"], id);
    assert_eq!(listed[0]["provider"], "openai");
    assert_eq!(listed[0]["credential"], "OPENAI_API_KEY");
    assert_eq!(listed[0]["models"], json!(["gpt-4.1-mini"]));
    assert_eq!(listed[0]["requests"], 0);
    assert_eq!(listed[0]["revoked"], false);

    let other = temp.path().join("other-project");
    fs::create_dir_all(&other).unwrap();
    write_project_config(&other);
    assert_eq!(
        json_output(broker(&other, &data, &["broker", "ls"])),
        json!([])
    );

    assert_eq!(serve(&project, &data, id, "gpt-4.1")["error"], "denied");
    assert_eq!(
        serve(&project, &data, id, "gpt-4.1-mini")["error"],
        "unavailable"
    );

    let revoked = broker(&project, &data, &["broker", "revoke", id]);
    assert!(
        revoked.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&revoked.stderr)
    );
    assert_eq!(
        json_output(broker(&project, &data, &["broker", "ls"]))[0]["revoked"],
        true
    );
    assert_eq!(
        serve(&project, &data, id, "gpt-4.1-mini")["error"],
        "denied"
    );

    assert!(
        !data.join("store.db").exists(),
        "grant management and locked serving must not initialise a vault"
    );
}

#[test]
fn grants_reject_invalid_limits_without_persisting() {
    let (_temp, project, data) = project_fixture();
    for (field, invalid) in [
        ("--ttl", "0s"),
        ("--max-requests", "0"),
        ("--max-output-tokens", "0"),
        ("--total-output-tokens", "0"),
    ] {
        let mut args = valid_grant_args();
        let field_index = args.iter().position(|argument| *argument == field).unwrap();
        args[field_index + 1] = invalid;
        let output = broker(&project, &data, &args);
        assert!(!output.status.success(), "accepted invalid {field}");
        assert!(output.stdout.is_empty());
    }
    assert_eq!(
        json_output(broker(&project, &data, &["broker", "ls"])),
        json!([])
    );
}

#[cfg(unix)]
#[test]
fn live_broker_rejects_redirected_data_directory() {
    check_relocation(true);
}

#[cfg(unix)]
#[test]
fn live_broker_rejects_moved_checkout_and_operator_can_revoke() {
    check_relocation(false);
}

#[cfg(unix)]
fn check_relocation(redirect: bool) {
    use std::io::{BufRead, BufReader};
    use std::os::unix::fs::symlink;
    let (temp, project, data) = project_fixture();
    let grant = create_grant(&project, &data);
    let id = grant["id"].as_str().unwrap();
    let link = temp.path().join("active");
    symlink(&data, &link).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_sotto"))
        .args(["broker", "serve", "--grant", id])
        .env("SOTTO_DATA_DIR", &link)
        .env("CI", "true")
        .current_dir(&project)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut replies = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut input = child.stdin.take().unwrap();
    let mut request = || {
        writeln!(
            input,
            "{}",
            json!({"model":"gpt-4.1-mini","input":"test","max_output_tokens":32})
        )
        .unwrap();
        serde_json::from_str::<Value>(&replies.next().unwrap().unwrap()).unwrap()
    };
    assert_eq!(request()["error"], "unavailable");
    let moved = temp.path().join("moved");
    if redirect {
        fs::create_dir(&moved).unwrap();
        fs::remove_file(&link).unwrap();
        symlink(&moved, &link).unwrap();
    } else {
        fs::rename(&project, &moved).unwrap();
    }
    let reply = request();
    drop(input);
    assert!(child.wait().unwrap().success());
    assert_eq!(reply["error"], "denied");
    if !redirect {
        assert!(!broker(&moved, &data, &["broker", "revoke", id])
            .status
            .success());
        assert!(broker(&moved, &data, &["broker", "revoke", id, "--moved"])
            .status
            .success());
        fs::rename(&moved, &project).unwrap();
        assert_eq!(
            json_output(broker(&project, &data, &["broker", "ls"]))[0]["revoked"],
            true
        );
    }
}

#[test]
fn accepts_named_vault_entries_without_exporting_environment_variables() {
    let (_temp, project, data) = project_fixture();
    let mut args = valid_grant_args();
    let index = args.iter().position(|arg| *arg == "--credential").unwrap() + 1;
    args[index] = "evaluation-key";
    assert_eq!(
        json_output(broker(&project, &data, &args))["credential"],
        "evaluation-key"
    );
}

#[test]
fn tightening_preserves_the_other_limit_and_rejects_increases() {
    let (_temp, project, data) = project_fixture();
    let grant = create_grant(&project, &data);
    let id = grant["id"].as_str().unwrap();
    let tighten = |limits: &[&str]| {
        let mut args = vec!["broker", "tighten", id];
        args.extend_from_slice(limits);
        broker(&project, &data, &args)
    };
    assert!(!tighten(&[]).status.success());
    assert!(tighten(&["--total-output-tokens", "80"]).status.success());
    let list = || json_output(broker(&project, &data, &["broker", "ls"]));
    assert_eq!(list()[0]["max_requests"], 2);
    assert!(
        !tighten(&["--max-requests", "1", "--total-output-tokens", "81"])
            .status
            .success()
    );
    assert_eq!(list()[0]["max_requests"], 2);
    assert!(tighten(&["--max-requests", "1"]).status.success());
    assert_eq!(list()[0]["max_requests"], 1);
    assert_eq!(list()[0]["total_output_tokens"], 80);
}
