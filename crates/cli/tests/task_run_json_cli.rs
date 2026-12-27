use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use serde_json::{json, Value};
use sotto_cli::agent_approvals::{approval_fingerprint, project_root_key, ApprovalStore};
use sotto_cli::agent_tasks::TaskManifest;
use sotto_cli::commands::App;
use sotto_cli::config::{Config, CONFIG_FILE};
use sotto_cli::keychain::{Keychain, MemoryKeychain, OsKeychain};
use sotto_cli::session;
use sotto_cli::store::Store;
use sotto_cli::vault::Vault;

const FIXTURE_VALUE: &str = "synthetic-task-json-value";
const SESSION_ENTRY: &str = "session";
const TASK: &str = "verify";

#[cfg(unix)]
const FIXTURE: (&str, &[&str], &str) = (
    "/bin/sh",
    &["task-fixture.sh"],
    r#"
[ "$SOTTO_TASK_JSON_FIXTURE" = synthetic-task-json-value ] || exit 99
[ -z "$PARENT_CANARY" ] || exit 98
printf 'child stdout: %s\n' "$SOTTO_TASK_JSON_FIXTURE"
printf 'child stderr: %s\n' "$SOTTO_TASK_JSON_FIXTURE" >&2
echo 'Tests: 2 passed, 2 total'
read -r code < fixture-exit-code || exit 99
printf '%s\n' "$code" > fixture-ran
exit "$code"
"#,
);

#[cfg(windows)]
const FIXTURE: (&str, &[&str], &str) = (
    "cmd.exe",
    &["/d", "/c", "task-fixture.cmd"],
    "@echo off\r\n\
     if not \"%SOTTO_TASK_JSON_FIXTURE%\"==\"synthetic-task-json-value\" exit /b 99\r\n\
     if defined PARENT_CANARY exit /b 98\r\n\
     echo Tests: 2 passed, 2 total\r\n\
     echo child stdout: %SOTTO_TASK_JSON_FIXTURE%\r\n\
     echo child stderr: %SOTTO_TASK_JSON_FIXTURE% 1>&2\r\n\
     set /p code=<fixture-exit-code\r\n\
     >fixture-ran echo %code%\r\n\
     exit /b %code%\r\n",
);

struct FixtureSession {
    keychain: OsKeychain,
    value: Vec<u8>,
}

impl FixtureSession {
    fn install(memory: &MemoryKeychain) -> Self {
        let session = Self {
            keychain: OsKeychain::default(),
            value: memory.get(SESSION_ENTRY).unwrap().unwrap(),
        };
        assert!(
            session.keychain.get(SESSION_ENTRY).unwrap().is_none(),
            "run this test with a disposable OS keychain and no existing Sotto session"
        );
        session.keychain.set(SESSION_ENTRY, &session.value).unwrap();
        session
    }
}

impl Drop for FixtureSession {
    fn drop(&mut self) {
        match self.keychain.get(SESSION_ENTRY) {
            Ok(Some(value)) if value == self.value => {
                if let Err(error) = self.keychain.delete(SESSION_ENTRY) {
                    eprintln!("could not remove the test session: {error}");
                }
            }
            Err(error) => eprintln!("could not check the test session for removal: {error}"),
            _ => {}
        }
    }
}

fn assert_env_diff_summary(app: &App<'_>, config: &Config, project: &Path, data: &Path) {
    let secrets = [
        ("dev", "SUMMARY_CANARY_EQUAL", "synthetic-summary-equal"),
        ("staging", "SUMMARY_CANARY_EQUAL", "synthetic-summary-equal"),
        ("dev", "SUMMARY_CANARY_CHANGED", "synthetic-summary-before"),
        (
            "staging",
            "SUMMARY_CANARY_CHANGED",
            "synthetic-summary-after",
        ),
        (
            "dev",
            "SUMMARY_CANARY_DEV_FIRST",
            "synthetic-summary-dev-first",
        ),
        (
            "dev",
            "SUMMARY_CANARY_DEV_SECOND",
            "synthetic-summary-dev-second",
        ),
        (
            "staging",
            "SUMMARY_CANARY_STAGING",
            "synthetic-summary-staging",
        ),
    ];
    let assert_summary = |left, right, expected: [&str; 4]| {
        let output = Command::new(env!("CARGO_BIN_EXE_sotto"))
            .args(["env", "diff", left, right, "--summary-only"])
            .current_dir(project)
            .env("SOTTO_DATA_DIR", data)
            .output()
            .unwrap();
        let stdout = String::from_utf8(output.stdout).unwrap();
        let stderr = String::from_utf8(output.stderr).unwrap();
        for (stream_name, stream) in [("stdout", &stdout), ("stderr", &stderr)] {
            for (_, name, value) in secrets {
                assert!(
                    !stream.contains(name) && !stream.contains(value),
                    "{left} vs {right}: fixture secret leaked to {stream_name}"
                );
            }
        }
        assert!(output.status.success(), "{left} vs {right}: {stderr}");
        assert_eq!(stdout.lines().collect::<Vec<_>>(), expected);
    };

    assert_summary(
        "dev",
        "staging",
        [
            "Equal: 0",
            "Different: 0",
            "Only in dev: 0",
            "Only in staging: 0",
        ],
    );

    let staging = Config {
        environment: "staging".into(),
        ..config.clone()
    };
    for (environment, name, value) in secrets {
        let target = if environment == "dev" {
            config
        } else {
            &staging
        };
        app.set(target, name, value.as_bytes()).unwrap();
    }

    assert_summary(
        "dev",
        "staging",
        [
            "Equal: 1",
            "Different: 1",
            "Only in dev: 2",
            "Only in staging: 1",
        ],
    );
    assert_summary(
        "staging",
        "dev",
        [
            "Equal: 1",
            "Different: 1",
            "Only in staging: 1",
            "Only in dev: 2",
        ],
    );
}

fn assert_env_locate(app: &App<'_>, config: &Config, project: &Path, data: &Path) {
    let name = "PAYMENTS_URL";
    let prod = Config {
        environment: "prod".into(),
        ..config.clone()
    };
    let staging = Config {
        environment: "staging".into(),
        ..config.clone()
    };
    app.set(config, name, b"").unwrap();
    app.set(&prod, name, b"synthetic-deleted-payments-url")
        .unwrap();
    app.remove(&prod, name).unwrap();
    app.set(&staging, name, b"\x00\xffsynthetic-binary-payments-url")
        .unwrap();
    for target in [config, &prod, &staging] {
        app.set(
            target,
            "PAYMENTS_URL_BACKUP",
            b"synthetic-backup-payments-url",
        )
        .unwrap();
    }

    let config_path = project.join(CONFIG_FILE);
    let config_before = fs::read(&config_path).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_sotto"))
        .args(["env", "locate", name])
        .current_dir(project)
        .env("SOTTO_DATA_DIR", data)
        .output()
        .unwrap();

    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .collect::<Vec<_>>(),
        ["dev      present", "prod     missing", "staging  present"]
    );
    assert!(output.stderr.is_empty());
    assert_eq!(fs::read(&config_path).unwrap(), config_before);
}

fn assert_env_template(app: &App<'_>, config: &Config, project: &Path, data: &Path) {
    const VALUE: &str = "synthetic-template-value";
    let staging = Config {
        environment: "staging".into(),
        ..config.clone()
    };
    for name in [
        "WEB_PORT",
        "web_lower",
        "XWEB_PREFIX",
        "WEBX_OTHER",
        "BAD NAME",
        "WEB_ORIGIN",
    ] {
        app.set(config, name, VALUE.as_bytes()).unwrap();
    }
    app.set(&staging, "WEB_STAGING", VALUE.as_bytes()).unwrap();

    let template = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_sotto"))
            .args(["env", "template"])
            .args(args)
            .current_dir(project)
            .env("SOTTO_DATA_DIR", data)
            .env_remove("SOTTO_TOKEN")
            .output()
            .unwrap();
        for stream in [&output.stdout, &output.stderr] {
            assert!(
                !String::from_utf8_lossy(stream).contains(VALUE),
                "{output:?}"
            );
        }
        output
    };

    for (args, expected) in [
        (&["--prefix", "WEB_"][..], "WEB_ORIGIN=\nWEB_PORT=\n"),
        (&["--prefix", "WEB*"][..], ""),
        (
            &["--prefix", "WEB_", "--env", "staging"][..],
            "WEB_STAGING=\n",
        ),
    ] {
        let output = template(args);
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stdout, expected.as_bytes());
        assert!(output.stderr.is_empty(), "{output:?}");
    }

    // Sorts after both valid names, so streaming output before validation would be visible.
    let invalid_name = "WEB_Z INVALID";
    app.set(config, invalid_name, VALUE.as_bytes()).unwrap();
    let output = template(&["--prefix", "WEB_"]);
    assert!(!output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(invalid_name), "{output:?}");
}

#[test]
#[ignore = "requires a disposable OS keychain for the real CLI session"]
fn approved_task_run_json_reports_child_outcomes_without_leaking_output() {
    assert_eq!(
        std::env::var("SOTTO_TEST_DISPOSABLE_KEYRING").as_deref(),
        Ok("1"),
        "run only with a disposable keyring as in the CI server job"
    );
    let temp = tempfile::tempdir().unwrap();
    let project = temp.path().join("project");
    let data = temp.path().join("data");
    fs::create_dir(&project).unwrap();
    fs::create_dir(&data).unwrap();

    let store = Store::open(&data.join("store.db")).unwrap();
    let memory = MemoryKeychain::default();
    session::init(
        &store,
        &memory,
        b"task fixture password",
        Duration::from_secs(300),
    )
    .unwrap();
    let master = session::current_master_key(&memory).unwrap().unwrap();
    let keypair = session::account_keypair(&store, &master).unwrap();
    let config = Config {
        project_id: Vault::create_project(&store, &keypair, "task fixture")
            .unwrap()
            .id,
        project: "task fixture".into(),
        environment: "dev".into(),
        org_id: None,
    };
    config.save_to(&project).unwrap();
    let _session = FixtureSession::install(&memory);
    let app = App::new(&store, &memory);
    assert_env_diff_summary(&app, &config, &project, &data);
    assert_env_locate(&app, &config, &project, &data);
    let template_project = temp.path().join("template-project");
    fs::create_dir(&template_project).unwrap();
    let template_config = Config {
        project_id: Vault::create_project(&store, &keypair, "template fixture")
            .unwrap()
            .id,
        project: "template fixture".into(),
        environment: "dev".into(),
        org_id: None,
    };
    template_config.save_to(&template_project).unwrap();
    assert_env_template(&app, &template_config, &template_project, &data);
    app.set(&config, "SOTTO_TASK_JSON_FIXTURE", FIXTURE_VALUE.as_bytes())
        .unwrap();
    drop(store);

    let (executable, args, script) = FIXTURE;
    let script_path = if cfg!(windows) {
        "task-fixture.cmd"
    } else {
        "task-fixture.sh"
    };
    fs::write(project.join(script_path), script).unwrap();
    let write_manifest = |executable: &str, args: &[&str], timeout_seconds: u64| {
        fs::write(
            project.join("sotto.tasks.toml"),
            format!(
                r#"version = 2

[[task]]
name = "{TASK}"
description = "Run the JSON fixture"
executable = {executable:?}
args = {args:?}
environments = ["dev"]
timeout_seconds = {timeout_seconds}

[task.permissions]
secrets = ["SOTTO_TASK_JSON_FIXTURE"]
"#,
            ),
        )
        .unwrap();
    };
    write_manifest(executable, args, 10);

    let approve = || {
        let root = project.canonicalize().unwrap();
        let manifest = TaskManifest::load_from(&root).unwrap();
        let executable = manifest.tasks()[0].resolve_executable(&root).unwrap();
        let fingerprint =
            approval_fingerprint(&manifest.fingerprint_for(TASK).unwrap(), &executable).unwrap();
        ApprovalStore::open(&data)
            .unwrap()
            .approve(
                &config.project_id,
                &project_root_key(&root),
                TASK,
                "dev",
                &fingerprint,
            )
            .unwrap();
    };
    let run_json = |status: &str, cli_code: i32| {
        let output = Command::new(env!("CARGO_BIN_EXE_sotto"))
            .args(["task", "run", TASK, "--env", "dev", "--json"])
            .current_dir(&project)
            .env("SOTTO_DATA_DIR", &data)
            .env("PARENT_CANARY", "must-not-inherit")
            .env_remove("SOTTO_TASK_JSON_FIXTURE")
            .output()
            .unwrap();
        for stream in [&output.stdout, &output.stderr] {
            let stream = String::from_utf8_lossy(stream);
            for canary in [FIXTURE_VALUE, "child stdout:", "child stderr:"] {
                assert!(!stream.contains(canary), "{status}: child output leaked");
            }
        }
        assert_eq!(output.status.code(), Some(cli_code), "{status}: {output:?}");
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };

    for enabled in [false, true] {
        if enabled {
            let path = project.join("sotto.tasks.toml");
            let declaration = fs::read_to_string(&path).unwrap();
            fs::write(
                path,
                declaration + "\n[task.result]\nformat = \"test-summary\"\n",
            )
            .unwrap();
        }
        approve();

        let marker = project.join("fixture-ran");
        let newline = if cfg!(windows) { "\r\n" } else { "\n" };
        for (status, reason, child_code, cli_code) in
            [("completed", None, 0, 0), ("failed", Some("failed"), 17, 1)]
        {
            fs::write(
                project.join("fixture-exit-code"),
                format!("{child_code}{newline}"),
            )
            .unwrap();
            let mut payload = run_json(status, cli_code);
            assert_eq!(
                fs::read_to_string(&marker).unwrap().trim(),
                child_code.to_string()
            );
            fs::remove_file(&marker).unwrap();
            if enabled {
                let mut report = payload
                    .as_object_mut()
                    .unwrap()
                    .remove("test_summary")
                    .unwrap();
                assert!(report
                    .as_object_mut()
                    .unwrap()
                    .remove("duration_ms")
                    .unwrap()
                    .is_u64());
                assert_eq!(report, json!({"passed":2,"failed":0,"skipped":0}));
            }
            assert_eq!(
                payload,
                json!({
                    "task": TASK,
                    "environment": "dev",
                    "status": status,
                    "reason": reason,
                    "exit_code": child_code,
                }),
            );
        }
        if enabled {
            // Exercise the real keychain path with a shared one-launch budget.
            let invoke = |args: &[&str]| {
                Command::new(env!("CARGO_BIN_EXE_sotto"))
                    .args(args)
                    .current_dir(&project)
                    .env("SOTTO_DATA_DIR", &data)
                    .env_remove("PARENT_CANARY")
                    .env_remove("SOTTO_TASK_JSON_FIXTURE")
                    .output()
                    .unwrap()
            };
            let created = invoke(&[
                "session",
                "create",
                "--name",
                "fixture",
                "--tasks",
                TASK,
                "--env",
                "dev",
                "--max-runs",
                "1",
                "--json",
            ]);
            assert!(created.status.success(), "{created:?}");
            let record: Value = serde_json::from_slice(&created.stdout).unwrap();
            let args = [
                "task",
                "run",
                TASK,
                "--session",
                record["id"].as_str().unwrap(),
                "--env",
                "dev",
                "--json",
            ];
            fs::write(project.join("fixture-exit-code"), format!("0{newline}")).unwrap();
            assert!(invoke(&args).status.success());
            fs::remove_file(&marker).unwrap();
            let denied = invoke(&args);
            assert!(!denied.status.success());
            assert_eq!(
                serde_json::from_slice::<Value>(&denied.stdout).unwrap()["reason"],
                "agent_session_denied"
            );
            assert!(!marker.exists());
        }
    }

    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;

        fs::write(
            project.join("timeout-fixture.sh"),
            r#"
[ "$SOTTO_TASK_JSON_FIXTURE" = synthetic-task-json-value ] || exit 99
printf 'child stdout: %s\n' "$SOTTO_TASK_JSON_FIXTURE"
printf 'child stderr: %s\n' "$SOTTO_TASK_JSON_FIXTURE" >&2
exec /bin/sleep 10
"#,
        )
        .unwrap();
        let unlaunchable = project.join("unlaunchable-fixture");
        let missing_interpreter = project.join("missing-interpreter");
        fs::write(
            &unlaunchable,
            format!("#!{}\n", missing_interpreter.display()),
        )
        .unwrap();
        fs::set_permissions(&unlaunchable, fs::Permissions::from_mode(0o755)).unwrap();

        for (status, executable, args) in [
            ("timed_out", "/bin/sh", &["timeout-fixture.sh"][..]),
            ("could_not_start", "./unlaunchable-fixture", &[][..]),
        ] {
            write_manifest(executable, args, 1);
            approve();
            assert_eq!(
                run_json(status, 1),
                json!({
                    "task": TASK,
                    "environment": "dev",
                    "status": status,
                    "reason": status,
                    "exit_code": null,
                }),
            );
        }
    }
}
