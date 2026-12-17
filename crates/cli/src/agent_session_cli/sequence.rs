use std::path::Path;

use serde::Serialize;
use sotto_cli::agent_approvals::ApprovalStore;
use sotto_cli::agent_runner::{self, TaskRunStatus};
use sotto_cli::agent_sessions::AgentSession;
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

pub(super) fn run(
    root: &Path,
    store: ApprovalStore,
    created: &AgentSession,
    tasks: &[String],
    project: &str,
    key: &str,
    json: bool,
) -> Result<()> {
    let approvals = store.with_agent_session(created.id.clone());
    let mut results = Vec::new();
    let execution = (|| {
        for task in tasks {
            if let Err(failure) =
                agent_runner::preflight(&approvals, root, task, &created.environment)
            {
                let result = TaskResult::stopped(task, "blocked", failure.reason.as_str());
                let error = result.failure();
                results.push(result);
                return Err(error);
            }
        }

        let (runtime, cancellation) = crate::task_runtime()?;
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

    approvals
        .revoke_session(project, key, &created.id)
        .map_err(|error| {
            Error::Store(format!(
                "could not revoke execution session {}: {error}. Revoke it manually using this UUID",
                created.id
            ))
        })?;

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
                "revoked": true,
                "status": status,
                "results": results,
            }))?
        );
    } else {
        println!("Execution session {}: {status} (revoked)", created.id);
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
    execution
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
        // Give the signal listener a chance to publish cancellation before each launch.
        tokio::task::yield_now().await;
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
