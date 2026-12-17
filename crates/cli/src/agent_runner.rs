//! Shared execution boundary for developer-approved project tasks.
//!
//! The runner reloads declarations and approvals immediately before launch, injects secrets
//! through the normal Sotto command layer, and never returns or logs child output.

use std::ffi::OsString;
use std::future::{poll_fn, Future};
use std::io;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;

use tokio::io::AsyncReadExt;
use tokio::process::{Child, Command};
use tokio::sync::watch;
use zeroize::Zeroizing;

use crate::agent_approvals::session_fingerprint;
use crate::agent_approvals::{approval_fingerprint, project_root_key, ApprovalStore};
use crate::agent_results::{SummaryParser, TestSummary};
use crate::agent_tasks::{ApprovalMode, TaskDeclaration};
use crate::agent_tasks::{
    TaskManifest, CREDENTIAL_ENVIRONMENT, DEFAULT_TASK_TIMEOUT_SECONDS, MAX_TASK_TIMEOUT_SECONDS,
};
use crate::commands::App;
use crate::config::Config;
use crate::error::{Error, Result};
use crate::keychain::{Keychain, OsKeychain};

/// A process outcome safe to return to an agent. It contains no stdout, stderr, secret values,
/// executable error text or child-supplied strings. Counts are advisory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskRunOutcome {
    pub task_name: String,
    pub environment: String,
    pub status: TaskRunStatus,
    pub exit_code: Option<i32>,
    pub test_summary: Option<TestReport>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct TestReport {
    #[serde(flatten)]
    pub counts: TestSummary,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskRunStatus {
    Completed,
    Failed,
    TimedOut,
    Cancelled,
    CouldNotStart,
    WaitFailed,
}

impl TaskRunStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::TimedOut => "timed_out",
            Self::Cancelled => "cancelled",
            Self::CouldNotStart => "could_not_start",
            Self::WaitFailed => "wait_failed",
        }
    }
}

/// Stable reason codes for failures before a child starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskRunReason {
    EnvironmentRequired,
    ProjectUnavailable,
    ManifestUnavailable,
    TaskNotFound,
    EnvironmentNotAllowed,
    ExecutableUnavailable,
    ApprovalUnavailable,
    AgentSessionDenied,
    RuntimeUnavailable,
    ApprovalRequired,
    InvalidTimeout,
    Locked,
    NoIdentity,
    SecretPreparationFailed,
}

impl TaskRunReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::EnvironmentRequired => "environment_required",
            Self::ProjectUnavailable => "project_unavailable",
            Self::ManifestUnavailable => "manifest_unavailable",
            Self::TaskNotFound => "task_not_found",
            Self::EnvironmentNotAllowed => "environment_not_allowed",
            Self::ExecutableUnavailable => "executable_unavailable",
            Self::RuntimeUnavailable => "runtime_unavailable",
            Self::AgentSessionDenied => "agent_session_denied",
            Self::ApprovalUnavailable => "approval_unavailable",
            Self::ApprovalRequired => "approval_required",
            Self::InvalidTimeout => "invalid_timeout",
            Self::Locked => "locked",
            Self::NoIdentity => "no_identity",
            Self::SecretPreparationFailed => "secret_preparation_failed",
        }
    }

    fn failure(self, error: Error) -> TaskRunFailure {
        TaskRunFailure {
            reason: self,
            error,
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[error("{error}")]
pub struct TaskRunFailure {
    pub reason: TaskRunReason,
    #[source]
    pub error: Error,
}

/// A store failure says nothing about whether an execution session is valid.
pub(crate) fn session_failure(error: Error) -> TaskRunFailure {
    match error {
        Error::Store(_) | Error::Io(_) => TaskRunReason::ApprovalUnavailable.failure(error),
        _ => TaskRunReason::AgentSessionDenied.failure(error),
    }
}

/// Check metadata and approval without opening the vault or consuming a one-time grant.
/// Only session approvals need to read the current unlock identifier.
/// Execution independently reloads that metadata and validates the unlocked session.
pub fn preflight(
    approvals: &ApprovalStore,
    start_path: &Path,
    task_name: &str,
    environment: &str,
) -> std::result::Result<(), TaskRunFailure> {
    resolve_task(
        approvals,
        start_path,
        task_name,
        environment,
        &OsKeychain::default(),
        None,
    )
    .map(|_| ())
}

impl TaskRunOutcome {
    pub fn summary(&self) -> String {
        let mut message = match self.status {
            TaskRunStatus::Completed => format!(
                "task {:?} completed successfully in environment {:?}",
                self.task_name, self.environment
            ),
            TaskRunStatus::Failed => match self.exit_code {
                Some(code) => format!(
                    "task {:?} failed with exit code {code} in environment {:?}",
                    self.task_name, self.environment
                ),
                None => format!(
                    "task {:?} failed without an exit code in environment {:?}",
                    self.task_name, self.environment
                ),
            },
            TaskRunStatus::TimedOut => format!(
                "task {:?} timed out in environment {:?}",
                self.task_name, self.environment
            ),
            TaskRunStatus::Cancelled => format!(
                "task {:?} was cancelled in environment {:?}",
                self.task_name, self.environment
            ),
            TaskRunStatus::CouldNotStart => format!(
                "task {:?} could not be started in environment {:?}",
                self.task_name, self.environment
            ),
            TaskRunStatus::WaitFailed => format!(
                "task {:?} could not be monitored in environment {:?}",
                self.task_name, self.environment
            ),
        };
        if let Some(report) = &self.test_summary {
            let counts = &report.counts;
            message.push_str(&format!(
                " ({} passed, {} failed, {} skipped in {} ms)",
                counts.passed, counts.failed, counts.skipped, report.duration_ms
            ));
        }
        message
    }
}

/// Start a task inside a Tokio runtime after revalidating its declaration and approval.
///
/// The caller owns unlock UX and must pass a cancellation receiver. A locked or expired session
/// fails when opening the vault without prompting. This wrapper preserves the existing CLI error type.
pub fn run_approved_task(
    app: &App<'_>,
    approvals: &ApprovalStore,
    start_path: &Path,
    task_name: &str,
    environment: &str,
    cancellation: watch::Receiver<bool>,
) -> Result<impl Future<Output = Result<TaskRunOutcome>> + Send + 'static> {
    run_approved_task_typed(
        app,
        approvals,
        start_path,
        task_name,
        environment,
        cancellation,
    )
    .map_err(|failure| failure.error)
}

/// Start an approved run inside a Tokio runtime, preserving the stage at which preparation failed.
pub fn run_approved_task_typed(
    app: &App<'_>,
    approvals: &ApprovalStore,
    start_path: &Path,
    task_name: &str,
    environment: &str,
    cancellation: watch::Receiver<bool>,
) -> std::result::Result<
    impl Future<Output = Result<TaskRunOutcome>> + Send + 'static,
    TaskRunFailure,
> {
    run_with_confirmation(
        app,
        approvals,
        start_path,
        task_name,
        environment,
        cancellation,
        None,
    )
}

/// Local terminal confirmation receives the same resolved declaration used for execution.
pub type ConfirmTask = fn(&Config, &Path, &TaskDeclaration, &Path) -> Result<bool>;

pub fn run_with_confirmation(
    app: &App<'_>,
    approvals: &ApprovalStore,
    start_path: &Path,
    task_name: &str,
    environment: &str,
    cancellation: watch::Receiver<bool>,
    confirm: Option<ConfirmTask>,
) -> std::result::Result<
    impl Future<Output = Result<TaskRunOutcome>> + Send + 'static,
    TaskRunFailure,
> {
    run_from(
        app,
        approvals,
        start_path,
        task_name,
        environment,
        cancellation,
        RunOrigin::Cli(confirm),
    )
}

pub(crate) enum RunOrigin {
    Cli(Option<ConfirmTask>),
    Mcp,
}

pub(crate) fn run_from(
    app: &App<'_>,
    approvals: &ApprovalStore,
    start_path: &Path,
    task_name: &str,
    environment: &str,
    cancellation: watch::Receiver<bool>,
    origin: RunOrigin,
) -> std::result::Result<
    impl Future<Output = Result<TaskRunOutcome>> + Send + 'static,
    TaskRunFailure,
> {
    let (source, confirm) = match origin {
        RunOrigin::Cli(confirm) => ("cli", confirm),
        RunOrigin::Mcp => ("mcp", None),
    };
    let session_id = approvals.agent_session_id().map(str::to_owned);
    let (config, task) = resolve_task(
        approvals,
        start_path,
        task_name,
        environment,
        app.keychain,
        confirm,
    )?;
    let secrets = prepare_secrets(app, &config, task.secret_names.as_deref()).map_err(|error| {
        let reason = match &error {
            Error::Locked => TaskRunReason::Locked,
            Error::NoIdentity => TaskRunReason::NoIdentity,
            _ => TaskRunReason::SecretPreparationFailed,
        };
        reason.failure(error)
    })?;
    tokio::runtime::Handle::try_current().map_err(|_| {
        TaskRunReason::RuntimeUnavailable
            .failure(Error::Io("task launch requires a Tokio runtime".into()))
    })?;
    let mut command = Command::new(&task.executable);
    command
        .args(&task.args)
        .current_dir(&task.working_directory)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if !task.inherit_environment {
        command.env_clear();
    }
    for credential in CREDENTIAL_ENVIRONMENT {
        command.env_remove(credential);
    }
    for (name, value) in &secrets {
        command.env(name, OsString::from(value.as_str()));
    }
    // Prepare disposable state before charging a session or consuming a one-time grant.
    let home = task
        .ephemeral_home
        .then(|| crate::agent_ephemeral::TaskHome::prepare(&mut command, approvals.data_dir()))
        .transpose()
        .map_err(|_| {
            TaskRunReason::RuntimeUnavailable.failure(Error::Io(
                "could not prepare temporary task directories".into(),
            ))
        })?;
    configure_process_group(&mut command);

    // A prepared future must not carry a previously checked grant past a lock or
    // cancellation. Start the child here and return only the monitoring work.
    let started = {
        // Serialise the final check and spawn with local session changes. Never hold a
        // watch borrow during keychain access, as that would block the cancellation sender.
        // A scoped launch also needs a SQLite write. Do not wait for a busy
        // database while holding the platform-wide unlock guard.
        let _timeout = (task.unlock_id.is_some() && approvals.agent_session_id().is_some())
            .then(|| approvals.temporary_fail_fast())
            .transpose()
            .map_err(|error| TaskRunReason::ApprovalUnavailable.failure(error))?;
        let _guard = if let Some(id) = task.unlock_id {
            let guard = app
                .keychain
                .session_guard(false)
                .map_err(|error| TaskRunReason::ApprovalUnavailable.failure(error))?;
            if current_unlock(app.keychain)? != id {
                return Err(approval_required());
            }
            guard
        } else {
            None
        };
        let cancelled = *cancellation.borrow();
        if cancelled {
            Err(TaskRunStatus::Cancelled)
        } else {
            // Charge the session and any one-time grant together at the launch
            // attempt. A later spawn failure must not make either reusable.
            let consume = || {
                let Some((fingerprint, grant_id)) = &task.once else {
                    return Ok(true);
                };
                approvals.consume(
                    &config.project_id,
                    &task.root_key,
                    task_name,
                    environment,
                    fingerprint,
                    *grant_id,
                )
            };
            let authorised = if let Some(id) = approvals.agent_session_id() {
                approvals
                    .claim_session(
                        &config.project_id,
                        &task.root_key,
                        id,
                        environment,
                        task_name,
                        &task.declaration,
                        || {
                            if *cancellation.borrow() {
                                return Ok(false);
                            }
                            consume()
                        },
                    )
                    .map_err(session_failure)?
            } else {
                consume().map_err(|error| TaskRunReason::ApprovalUnavailable.failure(error))?
            };
            if authorised {
                command
                    .spawn()
                    .map(|process| RunningChild {
                        process,
                        _home: home,
                    })
                    .map_err(|_| TaskRunStatus::CouldNotStart)
            } else if *cancellation.borrow() {
                Err(TaskRunStatus::Cancelled)
            } else {
                return Err(approval_required());
            }
        }
    };
    let data_dir = approvals.data_dir().to_owned();
    let root = task.root_key.clone();
    let start = tokio::time::Instant::now();
    Ok(monitor(async move {
        let outcome = monitor_child(task, started, cancellation, start).await?;
        let duration_ms = outcome.test_summary.as_ref().map_or_else(
            || start.elapsed().as_millis() as u64,
            |report| report.duration_ms,
        );
        let finished_at = std::time::SystemTime::now();
        let entry = outcome.clone();
        // A history write must never change the result of a command that has already run.
        save_history(move || {
            crate::agent_history::record_at(
                &data_dir,
                &config.project_id,
                &root,
                &entry,
                duration_ms,
                finished_at,
                Some(crate::agent_history::RunContext {
                    source,
                    session_id: session_id.as_deref(),
                }),
            )
        })
        .await;
        Ok(outcome)
    }))
}

async fn save_history(write: impl FnOnce() -> Result<()> + Send + 'static) {
    // Tokio waits for blocking workers on runtime shutdown. Use a bounded number
    // of independent writers so a stalled filesystem cannot hold up the CLI or MCP.
    static WRITERS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
    let deadline = tokio::time::Instant::now() + Duration::from_millis(500);
    let Ok(Ok(permit)) = tokio::time::timeout_at(deadline, WRITERS.acquire()).await else {
        return;
    };
    let (done, finished) = tokio::sync::oneshot::channel();
    let worker = std::thread::Builder::new()
        .name("task-history".into())
        .spawn(move || {
            let _permit = permit;
            if write().is_err() {
                warn_history(io::stderr());
            }
            let _ = done.send(());
        });
    if worker.is_ok() {
        let _ = tokio::time::timeout_at(deadline, finished).await;
    }
}

fn warn_history(mut stream: impl io::Write) {
    let _ = writeln!(stream, "warning: task history could not be saved");
}

struct ResolvedTask {
    root_key: String,
    task_name: String,
    environment: String,
    executable: PathBuf,
    args: Vec<String>,
    working_directory: PathBuf,
    timeout: Duration,
    secret_names: Option<Vec<String>>,
    inherit_environment: bool,
    ephemeral_home: bool,
    test_summary: bool,
    declaration: String,
    once: Option<(String, i64)>,
    unlock_id: Option<[u8; 16]>,
}

fn current_unlock(keychain: &dyn Keychain) -> std::result::Result<[u8; 16], TaskRunFailure> {
    crate::session::unlock_id(keychain).map_err(|error| match error {
        Error::Locked => TaskRunReason::Locked.failure(error),
        _ => TaskRunReason::ApprovalUnavailable.failure(error),
    })
}

fn approval_required() -> TaskRunFailure {
    TaskRunReason::ApprovalRequired.failure(Error::Input(
        "execution denied: no current local approval; review the declaration and resolved executable, then run `sotto task approve <task> --env <environment>`".into(),
    ))
}

fn resolve_task(
    approvals: &ApprovalStore,
    start_path: &Path,
    task_name: &str,
    environment: &str,
    keychain: &dyn Keychain,
    confirm: Option<ConfirmTask>,
) -> std::result::Result<(Config, ResolvedTask), TaskRunFailure> {
    use TaskRunReason::*;

    if environment.is_empty() {
        return Err(EnvironmentRequired.failure(Error::Input(
            "task execution requires an explicit non-empty --env <ENVIRONMENT>".into(),
        )));
    }
    let (mut config, discovered_root) =
        Config::discover(start_path).map_err(|error| ProjectUnavailable.failure(error))?;
    let project_root = std::fs::canonicalize(&discovered_root).map_err(|error| {
        ProjectUnavailable.failure(Error::Io(format!("resolving project root: {error}")))
    })?;
    config.environment = environment.to_owned();

    let manifest = TaskManifest::load_from(&project_root)
        .map_err(|error| ManifestUnavailable.failure(error))?;
    let task = manifest
        .tasks()
        .iter()
        .find(|task| task.name() == task_name)
        .ok_or_else(|| {
            TaskNotFound.failure(Error::NotFound(format!("agent task `{task_name}`")))
        })?;
    if !task
        .environments()
        .iter()
        .any(|allowed| allowed == environment)
    {
        return Err(EnvironmentNotAllowed.failure(Error::Input(format!(
            "task {task_name:?} does not allow environment {environment:?}"
        ))));
    }
    let executable = task
        .resolve_executable(&project_root)
        .map_err(|error| ExecutableUnavailable.failure(error))?;
    let declaration_fingerprint = manifest
        .fingerprint_for(task_name)
        .map_err(|error| ManifestUnavailable.failure(error))?;
    let fingerprint = approval_fingerprint(&declaration_fingerprint, &executable)
        .map_err(|error| ApprovalUnavailable.failure(error))?;
    let root_key = project_root_key(&project_root);
    if let Some(id) = approvals.agent_session_id() {
        approvals
            .check_session(
                &config.project_id,
                &root_key,
                id,
                environment,
                task_name,
                &fingerprint,
            )
            .map_err(session_failure)?;
    }
    let mode = task.approval_mode();
    let mut once = None;
    let mut unlock_id = None;
    if mode == ApprovalMode::AlwaysAsk {
        let prompt = confirm.ok_or_else(|| {
            ApprovalRequired.failure(Error::Input(
                "this task requires confirmation on each run in a local interactive terminal"
                    .into(),
            ))
        })?;
        if !prompt(&config, &project_root, task, &executable)
            .map_err(|error| ApprovalRequired.failure(error))?
        {
            return Err(ApprovalRequired.failure(Error::Input("task execution cancelled".into())));
        }
    } else {
        let approval_key = if mode == ApprovalMode::Session {
            let id = current_unlock(keychain)?;
            unlock_id = Some(id);
            session_fingerprint(&fingerprint, id)
        } else {
            fingerprint.clone()
        };
        let grant_id = approvals
            .matching_grant(
                &config.project_id,
                &root_key,
                task_name,
                environment,
                &approval_key,
            )
            .map_err(|error| ApprovalUnavailable.failure(error))?
            .ok_or_else(approval_required)?;
        if mode == ApprovalMode::Once {
            once = Some((approval_key, grant_id));
        }
    }

    let requested_timeout = task
        .timeout_seconds()
        .unwrap_or(DEFAULT_TASK_TIMEOUT_SECONDS);
    if requested_timeout == 0 || requested_timeout > MAX_TASK_TIMEOUT_SECONDS {
        return Err(InvalidTimeout.failure(Error::Config(format!(
            "task timeout must be between 1 and {MAX_TASK_TIMEOUT_SECONDS} seconds"
        ))));
    }

    Ok((
        config,
        ResolvedTask {
            root_key,
            declaration: fingerprint,
            task_name: task.name().to_owned(),
            environment: environment.to_owned(),
            executable,
            args: task.args().to_vec(),
            working_directory: task.working_directory(&project_root),
            timeout: Duration::from_secs(requested_timeout),
            secret_names: task.secret_names().map(<[_]>::to_vec),
            inherit_environment: task.inherit_environment(),
            ephemeral_home: task.ephemeral_home(),
            test_summary: task.test_summary(),
            once,
            unlock_id,
        },
    ))
}

fn prepare_secrets(
    app: &App<'_>,
    config: &Config,
    selection: Option<&[String]>,
) -> Result<Vec<(String, Zeroizing<String>)>> {
    // Even an empty selection requires a valid unlocked project and environment.
    let vault = app.vault(config)?;
    if let Some(names) = selection {
        return vault
            .selected_entries(names.iter().map(String::as_str))
            .map_err(|_| Error::Input("a required task secret is unavailable".into()))?
            .into_iter()
            .map(|(name, bytes)| {
                let value = std::str::from_utf8(&bytes)
                    .ok()
                    .filter(|value| !value.contains('\0'))
                    .ok_or_else(|| {
                        Error::Input(
                            "a required task secret is not usable as an environment variable"
                                .into(),
                        )
                    })?;
                Ok((name, Zeroizing::new(value.to_owned())))
            })
            .collect();
    }
    let mut secrets = Vec::new();
    for (name, bytes) in vault.entries()? {
        validate_environment_key(&name)?;
        if is_sotto_credential_environment_name(&name) {
            return Err(Error::Input(format!(
                "secret name {name:?} is reserved for Sotto credentials and cannot be injected into a task"
            )));
        }
        let value = String::from_utf8(bytes).map_err(|_| {
            Error::Input(format!(
                "secret {name:?} is not valid UTF-8; cannot inject it into a task"
            ))
        })?;
        secrets.push((name, Zeroizing::new(value)));
    }
    Ok(secrets)
}

fn validate_environment_key(key: &str) -> Result<()> {
    let mut chars = key.chars();
    let valid = matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
    if valid {
        Ok(())
    } else {
        Err(Error::Input(format!(
            "secret name {key:?} is not a usable environment variable name (expected [A-Za-z_][A-Za-z0-9_]*)"
        )))
    }
}

fn is_sotto_credential_environment_name(name: &str) -> bool {
    CREDENTIAL_ENVIRONMENT
        .iter()
        .any(|credential| name.eq_ignore_ascii_case(credential))
}

fn monitor(
    run: impl Future<Output = Result<TaskRunOutcome>> + Send + 'static,
) -> impl Future<Output = Result<TaskRunOutcome>> + Send + 'static {
    let monitor = MonitorGuard(Arc::new(Mutex::new(Some(Box::pin(run)))));
    let task_monitor = monitor.clone();
    let mut tasks = tokio::task::JoinSet::new();
    tasks.spawn(poll_fn(move |cx| task_monitor.poll(cx)));
    async move {
        // The caller can stop polling the runtime immediately after dropping this future.
        // Its guard drops the child synchronously. The task's guard covers runtime shutdown.
        let _monitor = monitor;
        match tasks.join_next().await {
            Some(Ok(Some(outcome))) => outcome,
            _ => Err(Error::Io("task monitor stopped unexpectedly".into())),
        }
    }
}

type ChildMonitor = Pin<Box<dyn Future<Output = Result<TaskRunOutcome>> + Send>>;

#[derive(Clone)]
struct MonitorGuard(Arc<Mutex<Option<ChildMonitor>>>);

impl MonitorGuard {
    fn poll(&self, cx: &mut Context<'_>) -> Poll<Option<Result<TaskRunOutcome>>> {
        let mut monitor = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match monitor.as_mut() {
            Some(future) => future.as_mut().poll(cx).map(Some),
            None => Poll::Ready(None),
        }
    }
}

impl Drop for MonitorGuard {
    fn drop(&mut self) {
        let monitor = self.0.lock().unwrap_or_else(PoisonError::into_inner).take();
        drop(monitor);
    }
}

async fn monitor_child(
    prepared: ResolvedTask,
    started: std::result::Result<RunningChild, TaskRunStatus>,
    mut cancellation: watch::Receiver<bool>,
    start: tokio::time::Instant,
) -> Result<TaskRunOutcome> {
    let mut child = match started {
        Ok(child) => child,
        Err(status) => return Ok(outcome(&prepared, status, None)),
    };
    let mut drains = drain_child_output(&mut child.process, prepared.test_summary);

    let timeout = tokio::time::sleep_until(start + prepared.timeout);
    tokio::pin!(timeout);
    let status = loop {
        tokio::select! {
            result = child.process.wait() => {
                break match result {
                    Ok(status) if status.success() => TaskRunStatus::Completed,
                    Ok(_) => TaskRunStatus::Failed,
                    Err(_) => {
                        terminate_child(&mut child.process).await;
                        TaskRunStatus::WaitFailed
                    }
                };
            }
            _ = &mut timeout => {
                terminate_child(&mut child.process).await;
                break TaskRunStatus::TimedOut;
            }
            changed = cancellation.changed() => {
                if changed.is_err() || *cancellation.borrow() {
                    terminate_child(&mut child.process).await;
                    break TaskRunStatus::Cancelled;
                }
            }
        }
    };

    let duration_ms = start.elapsed().as_millis() as u64;
    // A descendant can inherit the pipe. Only accept a complete stream and never
    // wait indefinitely for EOF after the direct child has exited.
    let test_summary = if prepared.test_summary
        && matches!(status, TaskRunStatus::Completed | TaskRunStatus::Failed)
    {
        tokio::time::timeout(Duration::from_millis(250), drains.report())
            .await
            .ok()
            .flatten()
            .map(|counts| TestReport {
                counts,
                duration_ms,
            })
    } else {
        None
    };
    drains.abort();

    let exit_code = if status == TaskRunStatus::Completed || status == TaskRunStatus::Failed {
        child
            .process
            .try_wait()
            .ok()
            .flatten()
            .and_then(|status| status.code())
    } else {
        None
    };
    let mut result = outcome(&prepared, status, exit_code);
    result.test_summary = test_summary;
    Ok(result)
}

/// Ensure dropping the execution future also tears down its child. Explicit timeout/cancellation
/// paths await the child; this guard covers caller cancellation and runtime shutdown.
struct RunningChild {
    process: Child,
    // Drop only after the guard has stopped the process, including on cancellation.
    _home: Option<crate::agent_ephemeral::TaskHome>,
}

impl Drop for RunningChild {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(pid) = self.process.id() {
            let _ = nix::sys::signal::kill(
                nix::unistd::Pid::from_raw(-(pid as i32)),
                nix::sys::signal::Signal::SIGKILL,
            );
        }
        let _ = self.process.start_kill();

        // Tokio's `Child` documentation requires a successful `wait` or `try_wait` to reap a
        // Unix child after `start_kill`. The normal async path already waited; this poll handles
        // callers dropping the execution future while the process is active.
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            match self.process.try_wait() {
                Ok(Some(_)) | Err(_) => break,
                Ok(None) if std::time::Instant::now() >= deadline => break,
                Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
    }
}

fn outcome(
    prepared: &ResolvedTask,
    status: TaskRunStatus,
    exit_code: Option<i32>,
) -> TaskRunOutcome {
    TaskRunOutcome {
        task_name: prepared.task_name.clone(),
        environment: prepared.environment.clone(),
        status,
        exit_code,
        test_summary: None,
    }
}

type Drain = tokio::task::JoinHandle<io::Result<Option<SummaryParser>>>;
struct OutputDrains(Vec<Drain>);

impl OutputDrains {
    async fn report(&mut self) -> Option<TestSummary> {
        let mut report = None;
        for drain in &mut self.0 {
            let parser = drain.await.ok()?.ok()??;
            if let Some(counts) = parser.finish_stream().ok()? {
                if report.is_some() {
                    return None;
                }
                report = Some(counts);
            }
        }
        report
    }

    fn abort(&self) {
        for drain in &self.0 {
            drain.abort();
        }
    }
}

impl Drop for OutputDrains {
    fn drop(&mut self) {
        self.abort();
    }
}

fn drain_stream(
    mut stream: impl tokio::io::AsyncRead + Unpin + Send + 'static,
    summarise: bool,
) -> Drain {
    tokio::spawn(async move {
        let mut parser = summarise.then(SummaryParser::default);
        let mut buffer = [0u8; 8192];
        loop {
            let read = stream.read(&mut buffer).await?;
            if read == 0 {
                return Ok(parser);
            }
            if let Some(parser) = &mut parser {
                parser.push(&buffer[..read]);
            }
        }
    })
}

fn drain_child_output(child: &mut Child, summarise: bool) -> OutputDrains {
    let mut drains = Vec::with_capacity(2);
    if let Some(stdout) = child.stdout.take() {
        drains.push(drain_stream(stdout, summarise));
    }
    if let Some(stderr) = child.stderr.take() {
        drains.push(drain_stream(stderr, summarise));
    }
    OutputDrains(drains)
}

#[cfg(unix)]
fn configure_process_group(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    command.as_std_mut().process_group(0);
}

#[cfg(not(unix))]
fn configure_process_group(_command: &mut Command) {}

async fn terminate_child(child: &mut Child) {
    #[cfg(unix)]
    {
        if let Some(pid) = child.id() {
            let _ = nix::sys::signal::kill(
                nix::unistd::Pid::from_raw(-(pid as i32)),
                nix::sys::signal::Signal::SIGKILL,
            );
        }
    }
    let _ = child.start_kill();
    let _ = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
}

#[cfg(all(test, unix))]
pub(crate) async fn wait_for_history(
    data: &Path,
    project_id: &str,
    root_key: &str,
) -> Vec<crate::agent_history::HistoryEntry> {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match crate::agent_history::list(data, project_id, root_key, None, None, 10) {
                Ok(rows) if rows.is_empty() => {}
                Err(Error::Store(message)) if message == "database is locked" => {}
                result => break result,
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("task history was not committed within five seconds")
    .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_approvals::ApprovalStore;
    use crate::commands::App;
    use crate::keychain::MemoryKeychain;
    use crate::session;
    use crate::store::Store;
    use crate::vault::Vault;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    #[cfg(unix)]
    mod ephemeral_tests;

    struct DropMarker(Arc<AtomicBool>);

    impl Drop for DropMarker {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn history_warning_survives_closed_stderr() {
        warn_history(io::Cursor::new(&mut [0u8; 0][..]));
    }

    #[tokio::test]
    async fn history_write_cannot_hold_the_result_indefinitely() {
        let (send, receive) = std::sync::mpsc::channel::<()>();
        let result = tokio::time::timeout(
            Duration::from_secs(2),
            save_history(move || {
                let _ = receive.recv_timeout(Duration::from_secs(4));
                Ok(())
            }),
        )
        .await;
        drop(send);
        assert!(result.is_ok());
    }

    #[tokio::test]
    async fn accepts_one_complete_report_on_either_pipe_and_rejects_conflicts() {
        let jest = b"Tests: 2 passed, 2 total\n".as_slice();
        for (other, expected) in [
            (b"log\n".as_slice(), Some(2)),
            (jest, None),
            (b"Tests: bad", None),
        ] {
            let mut drains =
                OutputDrains(vec![drain_stream(other, true), drain_stream(jest, true)]);
            assert_eq!(drains.report().await.map(|c| c.passed), expected);
        }
    }

    #[tokio::test]
    async fn dropping_output_drains_aborts_reader_tasks() {
        let dropped = Arc::new(AtomicBool::new(false));
        let (_writer, mut reader) = tokio::io::duplex(1);
        let marker = DropMarker(Arc::clone(&dropped));
        let drain = tokio::spawn(async move {
            let _marker = marker;
            let mut buffer = [0u8; 8];
            loop {
                let read = reader.read(&mut buffer).await?;
                if read == 0 {
                    return Ok(None);
                }
            }
        });
        let drains = OutputDrains(vec![drain]);
        tokio::task::yield_now().await;

        drop(drains);
        tokio::task::yield_now().await;

        assert!(dropped.load(Ordering::SeqCst));
    }

    #[test]
    fn reserved_sotto_credential_names_are_case_insensitive() {
        for name in [
            "SOTTO_TOKEN",
            "sotto_token",
            "Sotto_Token",
            "SOTTO_PASSWORD",
            "sotto_password",
            "SOTTO_SECRET_KEY",
            "sotto_secret_key",
        ] {
            assert!(is_sotto_credential_environment_name(name), "{name}");
        }
        assert!(!is_sotto_credential_environment_name("SOTTO_TOKEN_EXTRA"));
        assert!(!is_sotto_credential_environment_name("TOKEN"));
    }

    fn fixture(root: &Path, data: &Path) -> (Store, MemoryKeychain, Config, ApprovalStore) {
        std::fs::create_dir_all(root).unwrap();
        let store = Store::open_in_memory().unwrap();
        let keychain = MemoryKeychain::default();
        session::init(
            &store,
            &keychain,
            b"test password",
            Duration::from_secs(3600),
        )
        .unwrap();
        let master = session::current_master_key(&keychain).unwrap().unwrap();
        let keypair = session::account_keypair(&store, &master).unwrap();
        let project = Vault::create_project(&store, &keypair, "runner test").unwrap();
        let config = Config {
            project_id: project.id,
            project: "runner test".into(),
            environment: "dev".into(),
            org_id: None,
        };
        config.save_to(root).unwrap();
        let approvals = ApprovalStore::open(data).unwrap();
        (store, keychain, config, approvals)
    }

    #[cfg(unix)]
    fn write_task(root: &Path, script: &str, timeout_seconds: Option<u64>) {
        let timeout = timeout_seconds
            .map(|seconds| format!("timeout_seconds = {seconds}\n"))
            .unwrap_or_default();
        let manifest = format!(
            "version = 1\n\n[[task]]\nname = \"verify\"\ndescription = \"Test runner\"\nexecutable = \"/bin/sh\"\nargs = [\"-c\", {:?}, \"task\", \"fixed argument\"]\nenvironments = [\"dev\"]\n{timeout}",
            script
        );
        std::fs::write(root.join("sotto.tasks.toml"), manifest).unwrap();
    }

    #[cfg(unix)]
    fn approve(root: &Path, config: &Config, approvals: &ApprovalStore) {
        let root = std::fs::canonicalize(root).unwrap();
        let manifest = TaskManifest::load_from(&root).unwrap();
        let task = &manifest.tasks()[0];
        let executable = task.resolve_executable(&root).unwrap();
        let fingerprint =
            approval_fingerprint(&manifest.fingerprint_for("verify").unwrap(), &executable)
                .unwrap();
        approvals
            .approve(
                &config.project_id,
                &project_root_key(&root),
                "verify",
                "dev",
                &fingerprint,
            )
            .unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn history_records_failed_runs_without_child_output() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (store, keychain, config, approvals) = fixture(root.path(), data.path());
        write_task(root.path(), "echo private-marker; exit 7", None);
        approve(root.path(), &config, &approvals);
        let app = App::new(&store, &keychain);
        let (_cancel, receiver) = watch::channel(false);
        let result = run_approved_task(&app, &approvals, root.path(), "verify", "dev", receiver)
            .unwrap()
            .await
            .unwrap();
        assert_eq!(result.status, TaskRunStatus::Failed);
        let root_key = project_root_key(&root.path().canonicalize().unwrap());
        let rows = wait_for_history(data.path(), &config.project_id, &root_key).await;
        assert_eq!(rows[0].source.as_deref(), Some("cli"));
        assert_eq!(rows[0].session_id, None);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].exit_code, Some(7));
        assert_eq!(rows[0].status, "failed");
        assert!(!serde_json::to_string(&rows)
            .unwrap()
            .contains("private-marker"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn approved_task_gets_selected_secrets_fixed_arguments_and_cwd_without_returning_output()
    {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (store, keychain, config, approvals) = fixture(root.path(), data.path());
        let marker = root.path().join("result.txt");
        let script = format!(
            "printf '%s|%s|%s|%s|%s' \"$CANARY\" \"$MISSING_CANARY\" \"$PWD\" \"$1\" \"$SOTTO_TOKEN\" > {:?}; printf 'secret child output'",
            marker
        );
        write_task(root.path(), &script, Some(5));
        let app = App::new(&store, &keychain);
        app.set(&config, "CANARY", b"synthetic-value").unwrap();
        approve(root.path(), &config, &approvals);
        let (_cancel, receiver) = watch::channel(false);

        let result = run_approved_task(&app, &approvals, root.path(), "verify", "dev", receiver)
            .unwrap()
            .await
            .unwrap();

        assert_eq!(result.status, TaskRunStatus::Completed);
        assert!(!result.summary().contains("synthetic-value"));
        assert!(!result.summary().contains("secret child output"));
        let canonical_root = std::fs::canonicalize(root.path()).unwrap();
        assert_eq!(
            std::fs::read_to_string(marker).unwrap(),
            format!(
                "synthetic-value||{}|fixed argument|",
                canonical_root.display()
            )
        );
    }

    #[cfg(unix)]
    fn write_scoped_task(root: &Path, script: &str, permissions: &str) {
        write_task(root, script, None);
        let path = root.join("sotto.tasks.toml");
        let text =
            std::fs::read_to_string(&path)
                .unwrap()
                .replacen("version = 1", "version = 2", 1);
        std::fs::write(path, format!("{text}\n[task.permissions]\n{permissions}\n")).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn summary_requires_opt_in_and_never_overrides_exit_status() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (store, keychain, config, approvals) = fixture(root.path(), data.path());
        let app = App::new(&store, &keychain);
        for enabled in [false, true] {
            let result = if enabled {
                "\n[task.result]\nformat = \"test-summary\""
            } else {
                ""
            };
            write_scoped_task(root.path(), "echo private-marker; echo 'test result: ok. 2 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.02s'; exit 7", &format!("secrets = []{result}"));
            approve(root.path(), &config, &approvals);
            let (_cancel, rx) = watch::channel(false);
            let run = run_approved_task(&app, &approvals, root.path(), "verify", "dev", rx)
                .unwrap()
                .await
                .unwrap();
            assert_eq!(run.status, TaskRunStatus::Failed);
            assert!(!run.summary().contains("private-marker"));
            assert_eq!(
                run.test_summary.map(|report| report.counts.passed),
                enabled.then_some(2)
            );
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn scoped_tasks_receive_only_selected_values_and_require_fresh_approval() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (store, keychain, config, approvals) = fixture(root.path(), data.path());
        let app = App::new(&store, &keychain);
        app.set(&config, "SELECTED", b"fixture").unwrap();
        app.set(&config, "EXCLUDED", b"other").unwrap();
        app.set(&config, "BINARY", &[0xff]).unwrap();
        let script = r#"printf '%s|%s' "$SELECTED" "$EXCLUDED" > result"#;
        let (_cancel, rx) = watch::channel(false);
        for (permissions, expected) in [
            (r#"secrets = ["SELECTED"]"#, "fixture|"),
            ("secrets = []", "|"),
            ("secrets = []\ninherit_environment = true", "|"),
        ] {
            write_scoped_task(root.path(), script, permissions);
            assert_eq!(
                preflight(&approvals, root.path(), "verify", "dev")
                    .unwrap_err()
                    .reason,
                TaskRunReason::ApprovalRequired
            );
            approve(root.path(), &config, &approvals);
            let result =
                run_approved_task(&app, &approvals, root.path(), "verify", "dev", rx.clone())
                    .unwrap()
                    .await
                    .unwrap();
            assert_eq!(result.status, TaskRunStatus::Completed);
            assert_eq!(
                std::fs::read_to_string(root.path().join("result")).unwrap(),
                expected
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn unavailable_selected_secrets_fail_before_spawn_without_disclosing_names() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (store, keychain, config, approvals) = fixture(root.path(), data.path());
        let app = App::new(&store, &keychain);
        app.set(&config, "INVALID", &[0xff]).unwrap();
        app.set(&config, "WITH_NUL", b"x\0y").unwrap();
        let (_cancel, rx) = watch::channel(false);
        for name in ["MISSING", "INVALID", "WITH_NUL"] {
            write_scoped_task(root.path(), "exit 0", &format!("secrets = [{name:?}]"));
            approve(root.path(), &config, &approvals);
            let err =
                run_approved_task_typed(&app, &approvals, root.path(), "verify", "dev", rx.clone())
                    .err()
                    .expect("bad selection must fail during preparation");
            assert_eq!(err.reason, TaskRunReason::SecretPreparationFailed);
            assert!(!err.to_string().contains(name));
        }
        write_scoped_task(root.path(), "exit 0", "secrets = []");
        approve(root.path(), &config, &approvals);
        session::lock(&keychain).unwrap();
        let err = run_approved_task_typed(&app, &approvals, root.path(), "verify", "dev", rx)
            .err()
            .expect("an empty selection still requires unlock");
        assert_eq!(err.reason, TaskRunReason::Locked);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn pending_cancellation_preserves_a_one_time_approval() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (store, keychain, config, approvals) = fixture(root.path(), data.path());
        let app = App::new(&store, &keychain);
        let (_cancel, rx) = watch::channel(true);
        write_scoped_task(root.path(), "exit 0", "secrets = []\napproval = \"once\"");
        approve(root.path(), &config, &approvals);
        let outcome = run_approved_task(&app, &approvals, root.path(), "verify", "dev", rx)
            .unwrap()
            .await
            .unwrap();
        assert_eq!(outcome.status, TaskRunStatus::Cancelled);
        preflight(&approvals, root.path(), "verify", "dev").unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn execution_budget_is_additional_to_approval_and_debited_only_at_launch() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (store, keychain, config, approvals) = fixture(root.path(), data.path());
        let app = App::new(&store, &keychain);
        let (_cancel, rx) = watch::channel(false);
        write_scoped_task(
            root.path(),
            "exit 7",
            r#"secrets = ["NEEDED"]
ephemeral_home = true
approval = "once""#,
        );
        let path = root.path().canonicalize().unwrap();
        let key = project_root_key(&path);
        let manifest = TaskManifest::load_from(&path).unwrap();
        let exe = manifest.tasks()[0].resolve_executable(&path).unwrap();
        let hash =
            approval_fingerprint(&manifest.fingerprint_for("verify").unwrap(), &exe).unwrap();
        let spec = crate::agent_sessions::NewSession {
            name: "test".into(),
            tasks: [("verify".into(), hash)].into(),
            environment: "dev".into(),
            ttl_seconds: 300,
            max_runs: 1,
        };
        let session = approvals
            .create_session(&config.project_id, &key, spec)
            .unwrap();
        let approvals = approvals.with_agent_session(session.id.clone());
        let runs = || {
            approvals
                .inspect_session(&config.project_id, &key, &session.id)
                .unwrap()
                .runs
        };
        let run = || run_approved_task_typed(&app, &approvals, &path, "verify", "dev", rx.clone());
        assert_eq!(run().err().unwrap().reason, TaskRunReason::ApprovalRequired);
        approve(&path, &config, &approvals);
        preflight(&approvals, &path, "verify", "dev").unwrap();
        assert_eq!(
            run().err().unwrap().reason,
            TaskRunReason::SecretPreparationFailed
        );
        app.set(&config, "NEEDED", b"fixture").unwrap();
        let homes = data.path().join("task-homes");
        std::fs::write(&homes, "unavailable").unwrap();
        assert_eq!(
            run().err().unwrap().reason,
            TaskRunReason::RuntimeUnavailable
        );
        assert_eq!(runs(), 0);
        preflight(&approvals, &path, "verify", "dev").unwrap();
        std::fs::remove_file(&homes).unwrap();

        let (_stop, stopped) = watch::channel(true);
        assert_eq!(
            run_approved_task(&app, &approvals, &path, "verify", "dev", stopped)
                .unwrap()
                .await
                .unwrap()
                .status,
            TaskRunStatus::Cancelled
        );
        assert_eq!(runs(), 0);
        assert_eq!(run().unwrap().await.unwrap().status, TaskRunStatus::Failed);
        assert_eq!(runs(), 1);
        let unscoped = ApprovalStore::open(data.path()).unwrap();
        assert!(preflight(&unscoped, &path, "verify", "dev").is_err());
        approve(&path, &config, &approvals);
        assert_eq!(
            run().err().unwrap().reason,
            TaskRunReason::AgentSessionDenied
        );
        preflight(&unscoped, &path, "verify", "dev").unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn once_is_claimed_after_preparation_and_before_launch() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (store, keychain, config, approvals) = fixture(root.path(), data.path());
        let app = App::new(&store, &keychain);
        let (_cancel, rx) = watch::channel(false);
        write_scoped_task(
            root.path(),
            "exit 7",
            "secrets = [\"REQUIRED\"]\napproval = \"once\"",
        );
        approve(root.path(), &config, &approvals);
        let run =
            || run_approved_task_typed(&app, &approvals, root.path(), "verify", "dev", rx.clone());
        assert_eq!(
            run().err().unwrap().reason,
            TaskRunReason::SecretPreparationFailed
        );
        preflight(&approvals, root.path(), "verify", "dev").unwrap();
        app.set(&config, "REQUIRED", b"fixture").unwrap();
        let first = run().unwrap();
        assert_eq!(run().err().unwrap().reason, TaskRunReason::ApprovalRequired);
        assert_eq!(first.await.unwrap().status, TaskRunStatus::Failed);
        assert_eq!(run().err().unwrap().reason, TaskRunReason::ApprovalRequired);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn scoped_unlock_does_not_wait_for_a_busy_writer_or_charge_the_budget() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (store, keychain, config, approvals) = fixture(root.path(), data.path());
        let app = App::new(&store, &keychain);
        let (_cancel, rx) = watch::channel(false);
        write_scoped_task(
            root.path(),
            "exit 0",
            r#"secrets = []
approval = "session""#,
        );
        let project = root.path().canonicalize().unwrap();
        let key = project_root_key(&project);
        let manifest = TaskManifest::load_from(&project).unwrap();
        let executable = manifest.tasks()[0].resolve_executable(&project).unwrap();
        let hash = approval_fingerprint(&manifest.fingerprint_for("verify").unwrap(), &executable)
            .unwrap();
        approvals
            .approve(
                &config.project_id,
                &key,
                "verify",
                "dev",
                &session_fingerprint(&hash, session::unlock_id(&keychain).unwrap()),
            )
            .unwrap();
        let session = approvals
            .create_session(
                &config.project_id,
                &key,
                crate::agent_sessions::NewSession {
                    name: "test".into(),
                    tasks: [("verify".into(), hash)].into(),
                    environment: "dev".into(),
                    ttl_seconds: 300,
                    max_runs: 1,
                },
            )
            .unwrap();
        let approvals = approvals.with_agent_session(session.id.clone());
        let writer = ApprovalStore::open(data.path()).unwrap();
        writer.connection.execute_batch("BEGIN IMMEDIATE").unwrap();
        let busy_timeout = || {
            approvals
                .connection
                .query_row("PRAGMA busy_timeout", [], |row| row.get::<_, u32>(0))
                .unwrap()
        };
        let original = busy_timeout();
        let started = std::time::Instant::now();
        let failure =
            run_approved_task_typed(&app, &approvals, &project, "verify", "dev", rx.clone())
                .err()
                .unwrap();
        assert_eq!(failure.reason, TaskRunReason::ApprovalUnavailable);
        assert!(started.elapsed() < Duration::from_secs(2));
        assert_eq!(busy_timeout(), original);
        writer.connection.execute_batch("ROLLBACK").unwrap();
        assert_eq!(
            approvals
                .inspect_session(&config.project_id, &key, &session.id)
                .unwrap()
                .runs,
            0
        );
        let result = run_approved_task(&app, &approvals, &project, "verify", "dev", rx)
            .unwrap()
            .await
            .unwrap();
        assert_eq!(result.status, TaskRunStatus::Completed);
        assert_eq!(busy_timeout(), original);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn session_grants_end_on_lock_and_never_revive_on_unlock() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (store, keychain, config, approvals) = fixture(root.path(), data.path());
        let app = App::new(&store, &keychain);
        let (_cancel, rx) = watch::channel(false);
        write_scoped_task(
            root.path(),
            "printf started > launched",
            "secrets = []\napproval = \"session\"",
        );
        let project = root.path().canonicalize().unwrap();
        let manifest = TaskManifest::load_from(&project).unwrap();
        let executable = manifest.tasks()[0].resolve_executable(&project).unwrap();
        let fingerprint =
            approval_fingerprint(&manifest.fingerprint_for("verify").unwrap(), &executable)
                .unwrap();
        approvals
            .approve(
                &config.project_id,
                &project_root_key(&project),
                "verify",
                "dev",
                &session_fingerprint(&fingerprint, session::unlock_id(&keychain).unwrap()),
            )
            .unwrap();
        let run =
            || run_approved_task_typed(&app, &approvals, root.path(), "verify", "dev", rx.clone());
        for _ in 0..2 {
            let monitor = run().unwrap();
            // The child must be launched before control returns to a caller that
            // could delay polling the monitor until after the session ends.
            let marker = root.path().join("launched");
            tokio::time::timeout(Duration::from_secs(5), async {
                while !marker.exists() {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .expect("child launch must not depend on polling the monitor");
            assert_eq!(monitor.await.unwrap().status, TaskRunStatus::Completed);
            std::fs::remove_file(marker).unwrap();
        }
        session::lock(&keychain).unwrap();
        assert_eq!(run().err().unwrap().reason, TaskRunReason::Locked);
        session::unlock(
            &store,
            &keychain,
            b"test password",
            Duration::from_secs(3600),
        )
        .unwrap();
        assert_eq!(run().err().unwrap().reason, TaskRunReason::ApprovalRequired);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn always_ask_ignores_stored_grants_and_confirms_each_local_run() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (store, keychain, config, approvals) = fixture(root.path(), data.path());
        let app = App::new(&store, &keychain);
        let (_cancel, rx) = watch::channel(false);
        write_scoped_task(
            root.path(),
            "exit 0",
            "secrets = []\napproval = \"always-ask\"",
        );
        approve(root.path(), &config, &approvals);
        let run = |prompt| {
            run_with_confirmation(
                &app,
                &approvals,
                root.path(),
                "verify",
                "dev",
                rx.clone(),
                prompt,
            )
        };
        assert_eq!(
            run(None).err().unwrap().reason,
            TaskRunReason::ApprovalRequired
        );
        let accepted = run(Some(|config, root, task, executable| {
            assert_eq!(config.environment, "dev");
            assert_eq!(task.name(), "verify");
            assert_eq!(executable, task.resolve_executable(root).unwrap());
            Ok(true)
        }))
        .unwrap();
        assert_eq!(accepted.await.unwrap().status, TaskRunStatus::Completed);
        assert_eq!(
            run(Some(|_, _, _, _| Ok(false))).err().unwrap().reason,
            TaskRunReason::ApprovalRequired
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn missing_approval_and_stale_declaration_do_not_spawn() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (store, keychain, config, approvals) = fixture(root.path(), data.path());
        let marker = root.path().join("spawned");
        let script = format!("touch {:?}", marker);
        write_task(root.path(), &script, None);
        let app = App::new(&store, &keychain);
        let (_cancel, receiver) = watch::channel(false);
        let denied = preflight(&approvals, root.path(), "verify", "prod").unwrap_err();
        assert_eq!(denied.reason, TaskRunReason::EnvironmentNotAllowed);
        let unapproved = preflight(&approvals, root.path(), "verify", "dev").unwrap_err();
        assert_eq!(unapproved.reason, TaskRunReason::ApprovalRequired);
        let environment_error =
            match run_approved_task(&app, &approvals, root.path(), "verify", "prod", receiver) {
                Err(error) => error,
                Ok(_) => panic!("task ran in a disallowed environment"),
            };
        assert!(environment_error
            .to_string()
            .contains("does not allow environment"));
        assert!(!marker.exists());
        let (_cancel, receiver) = watch::channel(false);
        let error =
            match run_approved_task(&app, &approvals, root.path(), "verify", "dev", receiver) {
                Err(error) => error,
                Ok(_) => panic!("task ran without an approval"),
            };
        assert!(error
            .to_string()
            .contains("sotto task approve <task> --env <environment>"));
        assert!(!marker.exists());

        approve(root.path(), &config, &approvals);
        write_task(root.path(), &format!("touch {:?}; exit 0", marker), None);
        let stale = preflight(&approvals, root.path(), "verify", "dev").unwrap_err();
        assert_eq!(stale.reason, TaskRunReason::ApprovalRequired);
        let (_cancel, receiver) = watch::channel(false);
        assert!(
            run_approved_task(&app, &approvals, root.path(), "verify", "dev", receiver).is_err()
        );
        assert!(!marker.exists());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn timeout_and_cancellation_terminate_the_child() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (store, keychain, config, approvals) = fixture(root.path(), data.path());
        let marker = root.path().join("finished");
        let script = format!("sleep 10; touch {:?}", marker);
        write_task(root.path(), &script, Some(1));
        approve(root.path(), &config, &approvals);
        let app = App::new(&store, &keychain);
        let (_cancel, receiver) = watch::channel(false);
        let timed_out = run_approved_task(&app, &approvals, root.path(), "verify", "dev", receiver)
            .unwrap()
            .await
            .unwrap();
        assert_eq!(timed_out.status, TaskRunStatus::TimedOut);
        assert!(!marker.exists());

        write_task(root.path(), &script, Some(5));
        approve(root.path(), &config, &approvals);
        let (cancel, receiver) = watch::channel(false);
        let run =
            run_approved_task(&app, &approvals, root.path(), "verify", "dev", receiver).unwrap();
        tokio::pin!(run);
        tokio::time::sleep(Duration::from_millis(100)).await;
        cancel.send(true).unwrap();
        let cancelled = run.await.unwrap();
        assert_eq!(cancelled.status, TaskRunStatus::Cancelled);
        assert!(!marker.exists());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn task_times_out_before_the_returned_future_is_polled() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (store, keychain, config, approvals) = fixture(root.path(), data.path());
        let marker = root.path().join("finished");
        write_task(root.path(), &format!("sleep 2; touch {marker:?}"), Some(1));
        approve(root.path(), &config, &approvals);
        let app = App::new(&store, &keychain);
        let (_cancel, receiver) = watch::channel(false);
        let run =
            run_approved_task(&app, &approvals, root.path(), "verify", "dev", receiver).unwrap();

        tokio::time::sleep(Duration::from_secs(3)).await;
        assert!(!marker.exists(), "the child ran beyond its deadline");
        assert_eq!(run.await.unwrap().status, TaskRunStatus::TimedOut);
    }

    #[cfg(unix)]
    #[test]
    fn dropping_the_runner_future_terminates_the_process_group_without_polling_the_runtime() {
        assert_monitor_cleans_up_process_group(false);
    }

    #[cfg(unix)]
    #[test]
    fn runtime_shutdown_terminates_the_process_group_with_the_future_still_held() {
        assert_monitor_cleans_up_process_group(true);
    }

    #[cfg(unix)]
    fn assert_monitor_cleans_up_process_group(shutdown_runtime: bool) {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (store, keychain, config, approvals) = fixture(root.path(), data.path());
        let marker = root.path().join("finished");
        let pid_file = root.path().join("pid");
        let script =
            format!("(/bin/sleep 2; /usr/bin/touch {marker:?}) & echo $$ > {pid_file:?}; wait");
        write_scoped_task(root.path(), &script, "secrets = []\nephemeral_home = true");
        approve(root.path(), &config, &approvals);
        let app = App::new(&store, &keychain);
        let (_cancel, receiver) = watch::channel(false);

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let (run, child_pid) = runtime.block_on(async {
            let run = run_approved_task(&app, &approvals, root.path(), "verify", "dev", receiver)
                .unwrap();
            let child_pid = tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    if let Some(pid) = std::fs::read_to_string(&pid_file)
                        .ok()
                        .and_then(|pid| pid.trim().parse().ok())
                    {
                        break nix::unistd::Pid::from_raw(pid);
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .expect("child should report its PID");
            (run, child_pid)
        });
        let homes = data.path().join("task-homes");
        assert_eq!(std::fs::read_dir(&homes).unwrap().count(), 1);
        if shutdown_runtime {
            drop(runtime);
        } else {
            drop(run);
        }

        assert_eq!(std::fs::read_dir(homes).unwrap().count(), 0);
        // The other owner stays alive here without polling.
        std::thread::sleep(Duration::from_millis(2200));
        assert!(
            !marker.exists(),
            "a descendant survived the process group kill"
        );
        assert_eq!(
            nix::sys::signal::kill(child_pid, None),
            Err(nix::errno::Errno::ESRCH),
            "cleanup should terminate and reap the child"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn locked_session_fails_before_spawn_and_large_output_is_discarded() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (store, keychain, config, approvals) = fixture(root.path(), data.path());
        let marker = root.path().join("spawned");
        let script = format!(
            "head -c 1048576 /dev/zero; head -c 1048576 /dev/zero >&2; touch {:?}; exit 7",
            marker
        );
        write_task(root.path(), &script, Some(5));
        approve(root.path(), &config, &approvals);
        let app = App::new(&store, &keychain);

        session::lock(&keychain).unwrap();
        preflight(&approvals, root.path(), "verify", "dev").unwrap();
        assert!(!marker.exists());
        let (_cancel, receiver) = watch::channel(false);
        assert!(matches!(
            run_approved_task(&app, &approvals, root.path(), "verify", "dev", receiver),
            Err(Error::Locked)
        ));
        assert!(!marker.exists());

        session::unlock(
            &store,
            &keychain,
            b"test password",
            Duration::from_secs(3600),
        )
        .unwrap();
        let (_cancel, receiver) = watch::channel(false);
        let outcome = run_approved_task(&app, &approvals, root.path(), "verify", "dev", receiver)
            .unwrap()
            .await
            .unwrap();
        assert_eq!(outcome.status, TaskRunStatus::Failed);
        assert_eq!(outcome.exit_code, Some(7));
        assert!(marker.exists());
        assert!(!outcome.summary().contains("synthetic"));

        std::fs::remove_file(&marker).unwrap();
        session::lock(&keychain).unwrap();
        session::unlock(
            &store,
            &keychain,
            b"test password",
            Duration::from_millis(1),
        )
        .unwrap();
        tokio::time::sleep(Duration::from_millis(10)).await;
        let (_cancel, receiver) = watch::channel(false);
        assert!(matches!(
            run_approved_task(&app, &approvals, root.path(), "verify", "dev", receiver),
            Err(Error::Locked)
        ));
        assert!(!marker.exists());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn process_start_failure_is_returned_as_a_typed_outcome() {
        use std::os::unix::fs::PermissionsExt;

        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (store, keychain, config, approvals) = fixture(root.path(), data.path());
        let executable = root.path().join("task-bin");
        // The executable resolves successfully, but the kernel cannot start its interpreter.
        let missing = root.path().join("missing-interpreter");
        std::fs::write(&executable, format!("#!{}\n", missing.display())).unwrap();
        let mut permissions = std::fs::metadata(&executable).unwrap().permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&executable, permissions).unwrap();
        std::fs::write(
            root.path().join("sotto.tasks.toml"),
            "version = 1\n\n[[task]]\nname = \"verify\"\ndescription = \"Test runner\"\nexecutable = \"./task-bin\"\nargs = []\nenvironments = [\"dev\"]\n",
        )
        .unwrap();
        let manifest = TaskManifest::load_from(root.path()).unwrap();
        let resolved = manifest.tasks()[0].resolve_executable(root.path()).unwrap();
        let fingerprint =
            approval_fingerprint(&manifest.fingerprint_for("verify").unwrap(), &resolved).unwrap();
        let canonical_root = std::fs::canonicalize(root.path()).unwrap();
        approvals
            .approve(
                &config.project_id,
                &project_root_key(&canonical_root),
                "verify",
                "dev",
                &fingerprint,
            )
            .unwrap();
        let app = App::new(&store, &keychain);
        let (_cancel, receiver) = watch::channel(false);
        let run =
            run_approved_task(&app, &approvals, root.path(), "verify", "dev", receiver).unwrap();

        let outcome = run.await.unwrap();
        assert_eq!(outcome.status, TaskRunStatus::CouldNotStart);
        assert_eq!(outcome.exit_code, None);
    }
}
