use std::path::Path;

use serde::Serialize;
use sotto_cli::agent_approvals::ApprovalStore;
use sotto_cli::agent_runner::{self, TaskRunStatus};
use sotto_cli::agent_sessions::NewSession;
use sotto_cli::error::{Error, Result};
use sotto_cli::keychain::OsKeychain;
use sotto_cli::store::Store;
use tokio::sync::watch;

use crate::App;

#[derive(Serialize)]
struct TaskResult<'a> {
    task: &'a str,
    status: &'static str,
    exit_code: Option<i32>,
    reason: Option<&'static str>,
}

impl<'a> TaskResult<'a> {
    fn stopped(task: &'a str, status: &'static str, reason: &'static str) -> Self {
        Self {
            task,
            status,
            exit_code: None,
            reason: Some(reason),
        }
    }

    fn failure(&self) -> Error {
        Error::Input(format!(
            "task {:?}: {} ({})",
            self.task,
            self.status,
            self.reason.unwrap_or(self.status)
        ))
    }
}

// Register before persisting a session. The listener needs its own worker because
// keychain access and launch preparation can block the supervising thread.
fn sequence_runtime() -> Result<(tokio::runtime::Runtime, watch::Receiver<bool>)> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()?;
    let (sender, receiver) = watch::channel(false);
    {
        let _guard = runtime.enter();
        #[cfg(unix)]
        let mut interrupt =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())?;
        #[cfg(windows)]
        let mut interrupt = tokio::signal::windows::ctrl_c()?;
        runtime.spawn(async move {
            interrupt.recv().await;
            let _ = sender.send(true);
        });
    }
    Ok((runtime, receiver))
}

pub(super) fn run(
    root: &Path,
    store: ApprovalStore,
    spec: NewSession,
    tasks: &[String],
    project: &str,
    key: &str,
    json: bool,
) -> Result<()> {
    let (runtime, cancellation) = sequence_runtime()?;
    let created = store.create_session(project, key, spec)?;
    let approvals = store.with_agent_session(created.id.clone());
    let mut results = Vec::new();
    let execution = (|| {
        for task in tasks {
            if *cancellation.borrow() {
                let result = TaskResult::stopped(task, "cancelled", "cancelled");
                let error = result.failure();
                results.push(result);
                return Err(error);
            }
            if let Err(failure) =
                agent_runner::preflight(&approvals, root, task, &created.environment)
            {
                let result = TaskResult::stopped(task, "blocked", failure.reason.as_str());
                let error = result.failure();
                results.push(result);
                return Err(error);
            }
        }

        let path = sotto_cli::paths::store_path()?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let store = Store::open(&path)?;
        let keychain = OsKeychain::new(crate::KEYCHAIN_SERVICE);
        let app = App::new(&store, &keychain);
        runtime.block_on(execute(
            &app,
            &approvals,
            root,
            tasks,
            &created.environment,
            cancellation,
            &mut results,
        ))
    })();

    let cleanup = approvals
        .revoke_session(project, key, &created.id)
        .map_err(|error| {
            Error::Store(format!(
                "could not revoke execution session {}: {error}. Revoke it manually using this UUID",
                created.id
            ))
        });

    let status = if execution.is_ok() {
        "completed"
    } else {
        results.last().map_or("blocked", |result| result.status)
    };
    if json {
        println!(
            "{}",
            crate::to_json(&serde_json::json!({
                "session_id": created.id,
                "revoked": cleanup.is_ok(),
                "status": status,
                "results": results,
            }))?
        );
    } else {
        let revocation = if cleanup.is_ok() {
            "revoked"
        } else {
            "revocation failed"
        };
        println!("Execution session {}: {status} ({revocation})", created.id);
        for result in &results {
            print!("  {:?}: {}", result.task, result.status);
            if let Some(code) = result.exit_code {
                print!(" (exit code {code})");
            }
            if let Some(reason) = result.reason.filter(|reason| *reason != result.status) {
                print!(" ({reason})");
            }
            println!();
        }
    }
    cleanup.and(execution)
}

async fn execute<'a>(
    app: &App<'_>,
    approvals: &ApprovalStore,
    root: &Path,
    tasks: &'a [String],
    environment: &str,
    cancellation: watch::Receiver<bool>,
    results: &mut Vec<TaskResult<'a>>,
) -> Result<()> {
    for task in tasks {
        let cancelled = *cancellation.borrow();
        let result = if cancelled {
            TaskResult::stopped(task, "cancelled", "cancelled")
        } else {
            match agent_runner::run_approved_task_typed(
                app,
                approvals,
                root,
                task,
                environment,
                cancellation.clone(),
            ) {
                Ok(run) => match run.await {
                    Ok(outcome) => TaskResult {
                        task,
                        status: outcome.status.as_str(),
                        exit_code: outcome.exit_code,
                        reason: (outcome.status != TaskRunStatus::Completed)
                            .then_some(outcome.status.as_str()),
                    },
                    Err(_) => TaskResult::stopped(task, "blocked", "execution_failed"),
                },
                Err(failure) => TaskResult::stopped(task, "blocked", failure.reason.as_str()),
            }
        };
        let failure = (result.status != "completed").then(|| result.failure());
        results.push(result);
        if let Some(error) = failure {
            return Err(error);
        }
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use std::time::Duration;

    use sotto_cli::agent_approvals::project_root_key;
    use sotto_cli::config::Config;
    use sotto_cli::keychain::MemoryKeychain;

    use super::*;

    async fn assert_sequence(
        first: &str,
        cancelled: bool,
        expected: &[(&str, &str, Option<i32>)],
        runs: u32,
    ) {
        let project_dir = tempfile::tempdir().unwrap();
        let data_dir = tempfile::tempdir().unwrap();
        let root = project_dir.path().canonicalize().unwrap();
        let key = project_root_key(&root);
        let store = Store::open_in_memory().unwrap();
        let keychain = MemoryKeychain::default();
        sotto_cli::session::init(
            &store,
            &keychain,
            b"test password",
            Duration::from_secs(3600),
        )
        .unwrap();
        let master = sotto_cli::session::current_master_key(&keychain)
            .unwrap()
            .unwrap();
        let keypair = sotto_cli::session::account_keypair(&store, &master).unwrap();
        let project =
            sotto_cli::vault::Vault::create_project(&store, &keypair, "sequence test").unwrap();
        Config {
            project_id: project.id.clone(),
            project: "sequence test".into(),
            environment: "dev".into(),
            org_id: None,
        }
        .save_to(&root)
        .unwrap();

        // The manifest and session sort tasks differently from the requested launch order.
        std::fs::write(
            root.join("sotto.tasks.toml"),
            format!(
                r#"version = 1
[[task]]
name = "alpha"
description = "Second"
executable = "/bin/sh"
args = ["-c", "test -f first"]
environments = ["dev"]
[[task]]
name = "zulu"
description = "First"
executable = "/bin/sh"
args = ["-c", {first:?}]
environments = ["dev"]
"#
            ),
        )
        .unwrap();
        let tasks = ["zulu".to_owned(), "alpha".to_owned()];
        let approvals = ApprovalStore::open(data_dir.path()).unwrap();
        let spec =
            crate::agent_session_cli::session_spec(&root, "dev", "test", &tasks, 300, 2).unwrap();
        for (task, fingerprint) in &spec.tasks {
            approvals
                .approve(&project.id, &key, task, "dev", fingerprint)
                .unwrap();
        }
        let session = approvals.create_session(&project.id, &key, spec).unwrap();
        let approvals = approvals.with_agent_session(session.id.clone());
        let app = App::new(&store, &keychain);
        let (_sender, receiver) = watch::channel(cancelled);
        let mut results = Vec::new();

        let outcome = execute(
            &app,
            &approvals,
            &root,
            &tasks,
            "dev",
            receiver,
            &mut results,
        )
        .await;

        assert_eq!(outcome.is_ok(), runs == 2);
        let actual: Vec<_> = results
            .iter()
            .map(|r| (r.task, r.status, r.exit_code))
            .collect();
        assert_eq!(actual, expected);
        assert_eq!(
            approvals
                .inspect_session(&project.id, &key, &session.id)
                .unwrap()
                .runs,
            runs,
        );
    }

    #[tokio::test]
    async fn executes_in_supplied_order() {
        assert_sequence(
            ": > first",
            false,
            &[
                ("zulu", "completed", Some(0)),
                ("alpha", "completed", Some(0)),
            ],
            2,
        )
        .await;
    }

    #[tokio::test]
    async fn failure_stops_later_tasks() {
        assert_sequence("exit 7", false, &[("zulu", "failed", Some(7))], 1).await;
    }

    #[tokio::test]
    async fn cancellation_prevents_launch() {
        assert_sequence("exit 0", true, &[("zulu", "cancelled", None)], 0).await;
    }
}

#[cfg(all(test, unix))]
#[test]
fn interrupt_during_synchronous_preparation_is_observed() {
    // Deliver SIGINT only to a dedicated child test process.
    const CHILD: &str = "SOTTO_TEST_SEQUENCE_SIGNAL_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "agent_session_cli::sequence::interrupt_during_synchronous_preparation_is_observed",
            ])
            .env(CHILD, "1")
            .status()
            .unwrap();
        assert!(status.success(), "signal probe exited with {status}");
        return;
    }
    let (_runtime, mut cancelled) = sequence_runtime().unwrap();
    nix::sys::signal::raise(nix::sys::signal::Signal::SIGINT).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !*cancelled.borrow_and_update() {
        assert!(
            std::time::Instant::now() < deadline,
            "interrupt was not delivered"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}
