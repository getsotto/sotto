//! Local MCP stdio adapter for approved project tasks.
//!
//! This module exposes task metadata and the shared approved-task runner. It never reads or
//! returns secret values, creates approvals, or returns child output.

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::Serialize;
use serde_json::{json, Map, Value};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{watch, Mutex as AsyncMutex};
use tokio::task::JoinSet;

use crate::agent_approvals::{approval_fingerprint, project_root_key, ApprovalStore};
use crate::agent_runner::{run_from, RunOrigin, TaskRunOutcome, TaskRunStatus};
use crate::agent_tasks::TaskManifest;
use crate::commands::App;
use crate::config::Config;
use crate::error::{Error, Result};
use crate::keychain::Keychain;
use crate::store::Store;

const LIST_TASKS: &str = "list_tasks";
const RUN_TASK: &str = "run_task";

const INSTRUCTIONS: &str = "Sotto exposes declared project tasks. Running a task requires local approval and a separately unlocked Sotto session. Approved project code receives plaintext secrets from the selected environment and is trusted to use them safely.";
const DEFAULT_PROTOCOL_VERSION: &str = "2025-11-25";
/// Answer a supported request verbatim; otherwise answer the newest version
/// this adapter implements so the client can decide whether to proceed.
fn negotiate_protocol_version(requested: Option<&str>) -> &'static str {
    match requested {
        Some("2024-11-05") => "2024-11-05",
        Some("2025-03-26") => "2025-03-26",
        Some("2025-06-18") => "2025-06-18",
        _ => DEFAULT_PROTOCOL_VERSION,
    }
}
const MAX_MESSAGE_BYTES: usize = 10 * 1024 * 1024;

const CODE_PARSE_ERROR: i64 = -32700;
const CODE_INVALID_REQUEST: i64 = -32600;
const CODE_METHOD_NOT_FOUND: i64 = -32601;
const CODE_INVALID_PARAMS: i64 = -32602;
const CODE_NOT_INITIALIZED: i64 = -32002;

/// A tool result in the wire shape MCP clients already consume from this server.
struct ToolResult {
    structured: Value,
    is_error: bool,
}

impl ToolResult {
    fn wire(&self) -> Value {
        json!({
            "content": [{"type": "text", "text": self.structured.to_string()}],
            "structuredContent": self.structured,
            "isError": self.is_error,
        })
    }
}

/// A JSON-RPC protocol error, as opposed to a tool execution error result.
struct RpcError {
    code: i64,
    message: String,
}

impl RpcError {
    fn invalid_params(message: impl Into<String>) -> Self {
        Self {
            code: CODE_INVALID_PARAMS,
            message: message.into(),
        }
    }
}

/// MCP server state. Blocking workers hold the lock during SQLite and keychain access.
/// The runner returns an owned future that no longer needs the lock.
struct ServerState {
    project_root: PathBuf,
    store: Store,
    keychain: Box<dyn Keychain + Send>,
    approvals: ApprovalStore,
}

/// The local Sotto task server.
#[derive(Clone)]
pub struct SottoMcpServer {
    state: Arc<Mutex<ServerState>>,
}

impl SottoMcpServer {
    pub fn new<K>(
        project_root: PathBuf,
        store: Store,
        keychain: K,
        approvals: ApprovalStore,
    ) -> Self
    where
        K: Keychain + Send + 'static,
    {
        Self {
            state: Arc::new(Mutex::new(ServerState {
                project_root,
                store,
                keychain: Box::new(keychain),
                approvals,
            })),
        }
    }

    fn list_tasks(&self) -> Result<Value> {
        let state = self
            .state
            .lock()
            .map_err(|_| Error::Input("Sotto MCP state is unavailable".into()))?;
        let scope = if let Some(id) = state.approvals.agent_session_id() {
            let (config, root) = Config::discover(&state.project_root)?;
            let root = root
                .canonicalize()
                .map_err(|error| Error::Io(format!("resolving project root: {error}")))?;
            let root_key = project_root_key(&root);
            let session = state
                .approvals
                .active_session(&config.project_id, &root_key, id)?;
            Some((config, root, root_key, id, session))
        } else {
            None
        };
        let manifest_root = scope
            .as_ref()
            .map_or(&state.project_root, |(_, root, _, _, _)| root);
        let manifest = TaskManifest::load_from(manifest_root)?;
        #[derive(Serialize)]
        struct ListedTask<'a> {
            name: &'a str,
            description: &'a str,
            environments: &'a [String],
        }
        let tasks = manifest
            .tasks()
            .iter()
            .filter_map(|task| {
                let environments = if let Some((config, root, root_key, id, session)) = &scope {
                    if !session.tasks.iter().any(|name| name == task.name())
                        || !task.environments().contains(&session.environment)
                    {
                        return None;
                    }
                    let executable = task.resolve_executable(root).ok()?;
                    let declaration = manifest.fingerprint_for(task.name()).ok()?;
                    let fingerprint = approval_fingerprint(&declaration, &executable).ok()?;
                    state
                        .approvals
                        .check_session(
                            &config.project_id,
                            root_key,
                            id,
                            &session.environment,
                            task.name(),
                            &fingerprint,
                        )
                        .ok()?;
                    std::slice::from_ref(&session.environment)
                } else {
                    task.environments()
                };
                Some(ListedTask {
                    name: task.name(),
                    description: task.description(),
                    environments,
                })
            })
            .collect::<Vec<_>>();
        // Recheck liveness after hashing executables, which can take time.
        if let Some((config, _, root_key, id, _)) = &scope {
            state
                .approvals
                .active_session(&config.project_id, root_key, id)?;
        }
        Ok(json!({ "tasks": tasks }))
    }

    fn prepare_run(
        &self,
        task: &str,
        environment: &str,
        cancellation: watch::Receiver<bool>,
    ) -> std::result::Result<
        impl Future<Output = Result<TaskRunOutcome>> + Send + 'static,
        (String, &'static str),
    > {
        let state = self
            .state
            .lock()
            .map_err(|_| ("Sotto MCP state is unavailable".into(), "state_unavailable"))?;
        // A contended claim must not stall timeouts or cancellation on the MCP runtime.
        state
            .approvals
            .fail_fast()
            .map_err(|error| (safe_error_message(&error), "approval_unavailable"))?;
        // Reject unrelated names before the runner resolves executables or returns
        // diagnostics about tasks outside the pinned scope.
        if let Some(id) = state.approvals.agent_session_id() {
            let denied = || {
                (
                    String::from("Execution session unavailable for this request"),
                    "agent_session_denied",
                )
            };
            let unavailable = || {
                (
                    String::from("Sotto project unavailable"),
                    "project_unavailable",
                )
            };
            let (config, root) =
                Config::discover(&state.project_root).map_err(|_| unavailable())?;
            let key = project_root_key(&root.canonicalize().map_err(|_| unavailable())?);
            let session = state
                .approvals
                .active_session(&config.project_id, &key, id)
                .map_err(crate::agent_runner::session_failure)
                .map_err(|failure| (safe_error_message(&failure.error), failure.reason.as_str()))?;
            if session.environment != environment || !session.tasks.iter().any(|name| name == task)
            {
                return Err(denied());
            }
        }
        let app = App::new(&state.store, state.keychain.as_ref());
        run_from(
            &app,
            &state.approvals,
            &state.project_root,
            task,
            environment,
            cancellation,
            RunOrigin::Mcp,
        )
        .map_err(|failure| (safe_error_message(&failure.error), failure.reason.as_str()))
    }

    async fn execute_task(
        &self,
        task: &str,
        environment: &str,
        include_reason: bool,
        cancelled: watch::Receiver<bool>,
    ) -> ToolResult {
        let error_result = |message, reason| {
            run_error(task, environment, message, include_reason.then_some(reason))
        };
        let server = self.clone();
        let task_name = task.to_owned();
        let environment_name = environment.to_owned();
        let preparation = tokio::task::spawn_blocking(move || {
            server.prepare_run(&task_name, &environment_name, cancelled)
        });
        let run = match preparation.await {
            Ok(Ok(run)) => run,
            Ok(Err((message, reason))) => return error_result(message, reason),
            Err(_) => {
                return error_result("Sotto MCP state is unavailable".into(), "state_unavailable");
            }
        };
        match run.await {
            Ok(outcome) => outcome_result(outcome),
            Err(error) => error_result(safe_error_message(&error), "execution_error"),
        }
    }

    async fn call_tool(
        &self,
        name: &str,
        arguments: &Map<String, Value>,
        cancelled: watch::Receiver<bool>,
    ) -> std::result::Result<ToolResult, RpcError> {
        match name {
            LIST_TASKS => {
                if !arguments.is_empty() {
                    return Err(RpcError::invalid_params("list_tasks accepts no arguments"));
                }
                let server = self.clone();
                match tokio::task::spawn_blocking(move || server.list_tasks()).await {
                    Ok(Ok(tasks)) => Ok(ToolResult {
                        structured: tasks,
                        is_error: false,
                    }),
                    Ok(Err(error)) => Ok(tool_error(safe_error_message(&error))),
                    Err(_) => Ok(tool_error("Sotto MCP state is unavailable".into())),
                }
            }
            RUN_TASK => {
                let (task, environment, include_reason) = parse_run_arguments(arguments)?;
                Ok(self
                    .execute_task(task, environment, include_reason, cancelled)
                    .await)
            }
            _ => Err(RpcError::invalid_params("unknown Sotto tool")),
        }
    }

    /// Serve newline-delimited MCP JSON-RPC over a split transport until the
    /// reader closes or `shutdown` resolves. In-flight runs are cancelled and
    /// awaited before returning, so no approved child outlives the server.
    async fn serve_transport<R, W, F>(self, reader: R, writer: W, shutdown: F) -> Result<()>
    where
        R: AsyncRead + Unpin + Send + 'static,
        W: AsyncWrite + Unpin + Send + 'static,
        F: Future<Output = Result<()>> + Send,
    {
        let writer = Arc::new(AsyncMutex::new(tokio::io::BufWriter::new(writer)));
        let inflight: Arc<Mutex<HashMap<String, watch::Sender<bool>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let mut lines = BufReader::new(reader).lines();
        let mut tasks: JoinSet<()> = JoinSet::new();
        let mut initialized = false;
        let mut outcome: Result<()> = Ok(());
        let mut shutdown_outcome: Result<()> = Ok(());
        tokio::pin!(shutdown);

        loop {
            tokio::select! {
                result = &mut shutdown => {
                    shutdown_outcome = result;
                    break;
                }
                line = lines.next_line() => {
                    match line {
                        Ok(Some(line)) => {
                            if line.len() > MAX_MESSAGE_BYTES {
                                outcome = Err(Error::Io("MCP message exceeds size limit".into()));
                                break;
                            }
                            if line.trim().is_empty() {
                                continue;
                            }
                            if let Err(error) = self
                                .handle_message(&line, &writer, &inflight, &mut tasks, &mut initialized)
                                .await
                            {
                                outcome = Err(error);
                                break;
                            }
                        }
                        Ok(None) => break,
                        Err(error) => {
                            outcome = Err(Error::Io(format!("reading MCP request: {error}")));
                            break;
                        }
                    }
                }
                Some(_) = tasks.join_next(), if !tasks.is_empty() => {}
            }
        }

        // Every exit path cancels active runs and waits for their children to
        // stop; a cancelled request gets no response.
        if let Ok(mut inflight) = inflight.lock() {
            for (_, cancel) in inflight.drain() {
                let _ = cancel.send(true);
            }
        }
        while tasks.join_next().await.is_some() {}
        let mut writer = writer.lock().await;
        let flushed = writer
            .flush()
            .await
            .map_err(|error| Error::Io(format!("flushing MCP response: {error}")));
        outcome.and(shutdown_outcome).and(flushed)
    }

    #[allow(clippy::too_many_arguments)]
    async fn handle_message<W>(
        &self,
        line: &str,
        writer: &Arc<AsyncMutex<tokio::io::BufWriter<W>>>,
        inflight: &Arc<Mutex<HashMap<String, watch::Sender<bool>>>>,
        tasks: &mut JoinSet<()>,
        initialized: &mut bool,
    ) -> Result<()>
    where
        W: AsyncWrite + Unpin + Send + 'static,
    {
        let message: Value = match serde_json::from_str(line) {
            Ok(message) => message,
            Err(_) => {
                return write_message(
                    writer,
                    &failure(Value::Null, CODE_PARSE_ERROR, "parse error"),
                )
                .await;
            }
        };
        let Some(object) = message.as_object() else {
            return write_message(
                writer,
                &failure(Value::Null, CODE_INVALID_REQUEST, "invalid request"),
            )
            .await;
        };
        if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            let id = object.get("id").cloned().unwrap_or(Value::Null);
            return write_message(
                writer,
                &failure(id, CODE_INVALID_REQUEST, "invalid request"),
            )
            .await;
        }
        let Some(method) = object.get("method").and_then(Value::as_str) else {
            // Responses to requests this server never sends need no handling.
            return Ok(());
        };
        let method = method.to_owned();

        // Notifications carry no id and never get a response.
        let Some(id) = object.get("id").cloned() else {
            if method == "notifications/cancelled" {
                if let Some(request_id) = object
                    .get("params")
                    .and_then(|params| params.get("requestId"))
                {
                    let key = request_id.to_string();
                    if let Ok(inflight) = inflight.lock() {
                        if let Some(cancel) = inflight.get(&key) {
                            let _ = cancel.send(true);
                        }
                    }
                }
            }
            return Ok(());
        };

        if method != "initialize" && !*initialized {
            return write_message(
                writer,
                &failure(id, CODE_NOT_INITIALIZED, "server not initialized"),
            )
            .await;
        }

        match method.as_str() {
            "initialize" => {
                *initialized = true;
                let version = negotiate_protocol_version(
                    object
                        .get("params")
                        .and_then(|params| params.get("protocolVersion"))
                        .and_then(Value::as_str),
                );
                let result = json!({
                    "protocolVersion": version,
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "sotto", "version": env!("CARGO_PKG_VERSION")},
                    "instructions": INSTRUCTIONS,
                });
                write_message(writer, &success(id, result)).await
            }
            "ping" => write_message(writer, &success(id, json!({}))).await,
            "tools/list" => {
                write_message(writer, &success(id, json!({"tools": tool_definitions()}))).await
            }
            "tools/call" => {
                let params = object.get("params").and_then(Value::as_object);
                let name = params
                    .and_then(|params| params.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let arguments = match params.and_then(|params| params.get("arguments")) {
                    None | Some(Value::Null) => Map::new(),
                    Some(Value::Object(arguments)) => arguments.clone(),
                    Some(_) => {
                        return write_message(
                            writer,
                            &failure(id, CODE_INVALID_PARAMS, "tool arguments must be an object"),
                        )
                        .await;
                    }
                };
                let (cancel, cancelled) = watch::channel(false);
                let key = id.to_string();
                if let Ok(mut inflight) = inflight.lock() {
                    inflight.insert(key.clone(), cancel);
                }
                let server = self.clone();
                let writer = Arc::clone(writer);
                let inflight = Arc::clone(inflight);
                tasks.spawn(async move {
                    let result = server.call_tool(&name, &arguments, cancelled.clone()).await;
                    if let Ok(mut inflight) = inflight.lock() {
                        inflight.remove(&key);
                    }
                    if *cancelled.borrow() {
                        return;
                    }
                    let response = match result {
                        Ok(result) => success(id, result.wire()),
                        Err(error) => failure(id, error.code, &error.message),
                    };
                    let _ = write_message(&writer, &response).await;
                });
                Ok(())
            }
            _ => {
                write_message(
                    writer,
                    &failure(id, CODE_METHOD_NOT_FOUND, "method not found"),
                )
                .await
            }
        }
    }
}

fn success(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn failure(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

async fn write_message<W>(
    writer: &Arc<AsyncMutex<tokio::io::BufWriter<W>>>,
    message: &Value,
) -> Result<()>
where
    W: AsyncWrite + Unpin + Send,
{
    let mut writer = writer.lock().await;
    writer
        .write_all(message.to_string().as_bytes())
        .await
        .map_err(|error| Error::Io(format!("writing MCP response: {error}")))?;
    writer
        .write_all(b"\n")
        .await
        .map_err(|error| Error::Io(format!("writing MCP response: {error}")))?;
    writer
        .flush()
        .await
        .map_err(|error| Error::Io(format!("writing MCP response: {error}")))?;
    Ok(())
}

/// Run the stdio service until the MCP client closes its input or the server is stopped.
pub async fn serve_stdio(server: SottoMcpServer) -> Result<()> {
    server
        .serve_transport(tokio::io::stdin(), tokio::io::stdout(), async {
            tokio::signal::ctrl_c().await.map_err(|error| {
                Error::Io(format!("waiting for Sotto MCP shutdown signal: {error}"))
            })
        })
        .await
}

fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": LIST_TASKS,
            "description": "List project-declared task names, descriptions, and allowed environments. Does not expose approvals or secret metadata.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            },
        }),
        json!({
            "name": RUN_TASK,
            "description": "Run a declared task with one allowed Sotto environment after local approval. Task permissions control which plaintext secrets the task receives. Returns task, environment, status, exit_code, and a Sotto-generated summary. Opted-in tasks may also return test counts and duration. Raw child output is discarded.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "task": {
                        "type": "string",
                        "minLength": 1,
                        "maxLength": 64,
                        "pattern": "^[a-z0-9_-]+$"
                    },
                    "environment": { "type": "string", "minLength": 1, "maxLength": 4096 },
                    "include_reason": {
                        "type": "boolean",
                        "default": false,
                        "description": "Include a stable reason code when status is error."
                    }
                },
                "required": ["task", "environment"],
                "additionalProperties": false
            },
            "outputSchema": {
                "type": "object",
                "properties": {
                    "task": { "type": "string" },
                    "environment": { "type": "string" },
                    "status": {
                        "type": "string",
                        "enum": ["completed", "failed", "timed_out", "cancelled", "could_not_start", "wait_failed", "error"]
                    },
                    "exit_code": { "type": ["integer", "null"] },
                    "summary": { "type": "string" },
                    "test_summary": {
                        "type": "object",
                        "properties": {
                            "passed": {"type":"integer","minimum":0},
                            "failed": {"type":"integer","minimum":0},
                            "skipped": {"type":"integer","minimum":0},
                            "duration_ms": {"type":"integer","minimum":0}
                        },
                        "required":["passed","failed","skipped","duration_ms"],
                        "additionalProperties": false
                    },
                    "reason": {
                        "type": "string",
                        "description": "Stable snake_case error code, returned only when include_reason is true and status is error."
                    }
                },
                "required": ["task", "environment", "status", "exit_code", "summary"],
                "additionalProperties": false
            },
        }),
    ]
}

fn parse_run_arguments(
    arguments: &Map<String, Value>,
) -> std::result::Result<(&str, &str, bool), RpcError> {
    if arguments
        .keys()
        .any(|key| !matches!(key.as_str(), "task" | "environment" | "include_reason"))
    {
        return Err(RpcError::invalid_params(
            "run_task accepts task, environment and optional include_reason",
        ));
    }
    let task = arguments
        .get("task")
        .and_then(Value::as_str)
        .filter(|value| valid_task_name(value))
        .ok_or_else(|| RpcError::invalid_params("task must be a valid declared task name"))?;
    let environment = arguments
        .get("environment")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty() && value.len() <= 4096 && !value.contains('\0'))
        .ok_or_else(|| RpcError::invalid_params("environment must be a valid environment name"))?;
    let include_reason = match arguments.get("include_reason") {
        None => false,
        Some(Value::Bool(value)) => *value,
        Some(_) => return Err(RpcError::invalid_params("include_reason must be a boolean")),
    };
    Ok((task, environment, include_reason))
}

fn valid_task_name(value: &str) -> bool {
    let bytes = value.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 64
        && value.is_ascii()
        && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
        && bytes.last().is_some_and(u8::is_ascii_alphanumeric)
        && bytes.iter().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-' || *byte == b'_'
        })
}

fn outcome_result(outcome: TaskRunOutcome) -> ToolResult {
    let mut value = json!({
        "task": outcome.task_name,
        "environment": outcome.environment,
        "status": outcome.status.as_str(),
        "exit_code": outcome.exit_code,
        "summary": outcome.summary(),
    });
    if let Some(report) = outcome.test_summary {
        value["test_summary"] = json!(report);
    }
    ToolResult {
        is_error: outcome.status != TaskRunStatus::Completed,
        structured: value,
    }
}

fn safe_error_message(error: &Error) -> String {
    match error {
        Error::Locked => {
            "Sotto is locked or the session expired. Run `sotto unlock` in a separate terminal, then retry.".into()
        }
        Error::NoIdentity => "No Sotto identity is available. Run `sotto init` in a Sotto project first.".into(),
        Error::Input(_) | Error::Config(_) | Error::NotFound(_) | Error::NoConfig(_) => {
            error.to_string()
        }
        _ => "Sotto could not complete the task request. Check local Sotto state and project configuration.".into(),
    }
}

fn tool_error(message: String) -> ToolResult {
    ToolResult {
        structured: json!({ "status": "error", "summary": message }),
        is_error: true,
    }
}

fn run_error(task: &str, environment: &str, message: String, reason: Option<&str>) -> ToolResult {
    let mut structured = json!({
        "task": task,
        "environment": environment,
        "status": "error",
        "exit_code": null,
        "summary": message,
    });
    if let Some(reason) = reason {
        structured["reason"] = json!(reason);
    }
    ToolResult {
        structured,
        is_error: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keychain::MemoryKeychain;
    use crate::session;
    use crate::vault::Vault;
    use std::time::Duration;

    /// Minimal JSON-RPC client replacing the SDK client these tests used
    /// before; it speaks the same newline-delimited wire protocol.
    struct TestClient {
        writer: tokio::io::WriteHalf<tokio::io::DuplexStream>,
        lines: tokio::io::Lines<BufReader<tokio::io::ReadHalf<tokio::io::DuplexStream>>>,
        next_id: u64,
    }

    impl TestClient {
        async fn send(&mut self, message: Value) {
            self.writer
                .write_all(message.to_string().as_bytes())
                .await
                .unwrap();
            self.writer.write_all(b"\n").await.unwrap();
            self.writer.flush().await.unwrap();
        }

        async fn send_request(&mut self, method: &str, params: Value) -> u64 {
            self.next_id += 1;
            let id = self.next_id;
            self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
                .await;
            id
        }

        async fn read_response(&mut self, id: u64) -> Value {
            loop {
                let line = self.lines.next_line().await.unwrap().unwrap();
                let response: Value = serde_json::from_str(&line).unwrap();
                if response["id"] == id {
                    return response;
                }
            }
        }

        async fn request(&mut self, method: &str, params: Value) -> Value {
            let id = self.send_request(method, params).await;
            self.read_response(id).await
        }

        async fn call_tool(&mut self, name: &str, arguments: Value) -> Value {
            let response = self
                .request("tools/call", json!({"name": name, "arguments": arguments}))
                .await;
            assert!(response.get("error").is_none(), "{response}");
            response["result"].clone()
        }

        async fn close(mut self) {
            let _ = self.writer.shutdown().await;
        }
    }

    async fn start_test_server<F>(
        server: SottoMcpServer,
        shutdown: F,
    ) -> (TestClient, tokio::task::JoinHandle<Result<()>>)
    where
        F: Future<Output = Result<()>> + Send + 'static,
    {
        let (client_transport, server_transport) = tokio::io::duplex(64 * 1024);
        let (server_reader, server_writer) = tokio::io::split(server_transport);
        let server_task = tokio::spawn(async move {
            server
                .serve_transport(server_reader, server_writer, shutdown)
                .await
        });
        let (client_reader, client_writer) = tokio::io::split(client_transport);
        let mut client = TestClient {
            writer: client_writer,
            lines: BufReader::new(client_reader).lines(),
            next_id: 0,
        };
        let initialized = client
            .request(
                "initialize",
                json!({
                    "protocolVersion": "2025-11-25",
                    "capabilities": {},
                    "clientInfo": {"name": "sotto-test", "version": "1"}
                }),
            )
            .await;
        assert!(initialized.get("error").is_none(), "{initialized}");
        client
            .send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .await;
        (client, server_task)
    }

    #[test]
    fn tools_have_strict_schemas_and_only_the_agreed_names() {
        let mut tools = tool_definitions();
        tools.sort_by(|left, right| left["name"].as_str().cmp(&right["name"].as_str()));
        assert_eq!(
            tools
                .iter()
                .map(|tool| tool["name"].as_str().unwrap())
                .collect::<Vec<_>>(),
            [LIST_TASKS, RUN_TASK]
        );
        for tool in &tools {
            assert_eq!(tool["inputSchema"]["additionalProperties"], false);
        }
        let run_task = tool_definitions()
            .into_iter()
            .find(|tool| tool["name"].as_str() == Some(RUN_TASK))
            .unwrap();
        assert_eq!(
            run_task["inputSchema"]["required"],
            json!(["task", "environment"])
        );
        let properties = run_task["inputSchema"]["properties"].as_object().unwrap();
        assert_eq!(properties.len(), 3);
        assert_eq!(properties["include_reason"]["type"], "boolean");
        assert_eq!(properties["include_reason"]["default"], false);
        let output_schema = &run_task["outputSchema"];
        assert_eq!(output_schema["additionalProperties"], false);
        assert_eq!(
            output_schema["required"],
            json!(["task", "environment", "status", "exit_code", "summary"])
        );
    }

    #[test]
    fn run_task_arguments_reject_extra_fields_and_wrong_types() {
        assert!(parse_run_arguments(
            json!({"task":"test","environment":"dev"})
                .as_object()
                .unwrap()
        )
        .is_ok());
        assert!(parse_run_arguments(
            json!({"task":"test","environment":"dev","args":[]})
                .as_object()
                .unwrap()
        )
        .is_err());
        assert!(
            parse_run_arguments(json!({"task":"test","environment":1}).as_object().unwrap())
                .is_err()
        );
        assert!(parse_run_arguments(
            json!({"task":"test", "environment":"dev", "include_reason":"true"})
                .as_object()
                .unwrap(),
        )
        .is_err());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn state_contention_does_not_stall_the_runtime() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let server = SottoMcpServer::new(
            root.path().to_path_buf(),
            Store::open_in_memory().unwrap(),
            MemoryKeychain::default(),
            ApprovalStore::open(data.path()).unwrap(),
        );

        for (name, arguments) in [
            (RUN_TASK, json!({"task": "test", "environment": "dev"})),
            (LIST_TASKS, json!({})),
        ] {
            let state = Arc::clone(&server.state);
            let (locked, ready) = tokio::sync::oneshot::channel();
            let (release, released) = std::sync::mpsc::channel();
            let holder = std::thread::spawn(move || {
                let _guard = state.lock().unwrap();
                locked.send(()).unwrap();
                released.recv_timeout(Duration::from_secs(2)).is_ok()
            });
            ready.await.unwrap();

            let (_cancel, cancelled) = watch::channel(false);
            let call = server.call_tool(name, arguments.as_object().unwrap(), cancelled);
            tokio::pin!(call);
            let timer_ran = tokio::select! {
                biased;
                _ = &mut call => false,
                _ = tokio::time::sleep(Duration::from_millis(10)) => {
                    let _ = release.send(());
                    true
                }
            };
            let released_in_time = holder.join().unwrap();
            assert!(timer_ran && released_in_time, "{name} stalled the runtime");
            let _ = call.await;
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn locked_task_run_returns_separate_unlock_guidance_without_spawning() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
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
        let project = Vault::create_project(&store, &keypair, "MCP test").unwrap();
        let config = crate::config::Config {
            project_id: project.id,
            project: "MCP test".into(),
            environment: "dev".into(),
            org_id: None,
        };
        config.save_to(root.path()).unwrap();
        let marker = root.path().join("spawned");
        let manifest = format!(
            "version = 1\n\n[[task]]\nname = \"verify\"\ndescription = \"Test task\"\nexecutable = \"/bin/sh\"\nargs = [\"-c\", {:?}]\nenvironments = [\"dev\"]\n",
            format!("touch {:?}", marker)
        );
        std::fs::write(root.path().join("sotto.tasks.toml"), manifest).unwrap();
        let approvals = ApprovalStore::open(data.path()).unwrap();
        let canonical_root = std::fs::canonicalize(root.path()).unwrap();
        let manifest = TaskManifest::load_from(&canonical_root).unwrap();
        let task = &manifest.tasks()[0];
        let executable = task.resolve_executable(&canonical_root).unwrap();
        let fingerprint =
            approval_fingerprint(&manifest.fingerprint_for(task.name()).unwrap(), &executable)
                .unwrap();
        approvals
            .approve(
                &config.project_id,
                &project_root_key(&canonical_root),
                task.name(),
                "dev",
                &fingerprint,
            )
            .unwrap();
        let server = SottoMcpServer::new(canonical_root, store, keychain, approvals);
        let state = server.state.clone();
        session::lock(state.lock().unwrap().keychain.as_ref()).unwrap();
        let (mut client, server_task) = start_test_server(server, std::future::pending()).await;
        let locked = client
            .call_tool(RUN_TASK, json!({"task":"verify", "environment":"dev"}))
            .await;
        assert_eq!(locked["isError"], true);
        assert_eq!(locked["structuredContent"]["task"], "verify");
        assert_eq!(locked["structuredContent"]["environment"], "dev");
        assert!(locked["structuredContent"]["summary"]
            .as_str()
            .unwrap()
            .contains("sotto unlock"));
        assert!(!marker.exists());

        {
            let state = state.lock().unwrap();
            session::unlock(
                &state.store,
                state.keychain.as_ref(),
                b"test password",
                Duration::from_millis(1),
            )
            .unwrap();
        }
        std::thread::sleep(Duration::from_millis(10));
        let expired = client
            .call_tool(
                RUN_TASK,
                json!({"task":"verify", "environment":"dev", "include_reason": true}),
            )
            .await;
        assert_eq!(expired["isError"], true);
        assert_eq!(expired["structuredContent"]["reason"], "locked");
        assert!(expired["structuredContent"]["summary"]
            .as_str()
            .unwrap()
            .contains("sotto unlock"));
        assert!(!marker.exists());
        client.close().await;
        server_task.await.unwrap().unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn pinned_mcp_lists_and_runs_only_live_session_tasks() {
        use std::collections::BTreeMap;

        use crate::agent_sessions::NewSession;

        let project_dir = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let root = project_dir.path().canonicalize().unwrap();
        let root_key = project_root_key(&root);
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
        let project = Vault::create_project(&store, &keypair, "MCP scope test").unwrap();
        let config = Config {
            project_id: project.id,
            project: "MCP scope test".into(),
            environment: "dev".into(),
            org_id: None,
        };
        config.save_to(&root).unwrap();
        App::new(&store, &keychain)
            .set(&config, "MCP_CANARY", b"fixture")
            .unwrap();

        let manifest_path = root.join("sotto.tasks.toml");
        let mut declaration = String::from("version = 1\n");
        for (name, description) in [
            ("allowed", "Allowed task"),
            ("outside", "Outside task"),
            ("changed", "Original declaration"),
        ] {
            declaration.push_str(&format!(
                r#"
[[task]]
name = "{name}"
description = "{description}"
executable = "/bin/sh"
args = ["-c", "exit 0"]
environments = ["dev", "prod"]
"#
            ));
            if name == "outside" {
                declaration.push_str("timeout_seconds = 601\n");
            }
        }
        std::fs::write(&manifest_path, &declaration).unwrap();
        let manifest = TaskManifest::load_from(&root).unwrap();
        let approvals = ApprovalStore::open(data.path()).unwrap();
        let mut tasks = BTreeMap::new();
        for task in manifest.tasks() {
            let executable = task.resolve_executable(&root).unwrap();
            let fingerprint =
                approval_fingerprint(&manifest.fingerprint_for(task.name()).unwrap(), &executable)
                    .unwrap();
            if task.name() != "changed" {
                approvals
                    .approve(
                        &config.project_id,
                        &root_key,
                        task.name(),
                        "dev",
                        &fingerprint,
                    )
                    .unwrap();
            }
            if task.name() != "outside" {
                tasks.insert(task.name().to_owned(), fingerprint);
            }
        }
        let create_session = |name: &str| {
            approvals
                .create_session(
                    &config.project_id,
                    &root_key,
                    NewSession {
                        name: name.into(),
                        environment: "dev".into(),
                        tasks: tasks.clone(),
                        ttl_seconds: 3600,
                        max_runs: 1,
                    },
                )
                .unwrap()
        };
        let active = create_session("active");
        let worker = approvals
            .delegate_sessions(
                &config.project_id,
                &root_key,
                &active.id,
                vec![NewSession {
                    name: "worker".into(),
                    environment: "dev".into(),
                    tasks: BTreeMap::from([("allowed".into(), tasks["allowed"].clone())]),
                    ttl_seconds: 300,
                    max_runs: 1,
                }],
            )
            .unwrap()
            .remove(0);
        let revoked = create_session("revoked");
        approvals
            .revoke_session(&config.project_id, &root_key, &revoked.id)
            .unwrap();
        std::fs::write(
            &manifest_path,
            declaration.replace("Original declaration", "Changed declaration"),
        )
        .unwrap();

        let pinned = ApprovalStore::open(data.path())
            .unwrap()
            .with_agent_session(active.id.clone());
        let server = SottoMcpServer::new(root, store, keychain, pinned);
        let (mut client, server_task) =
            start_test_server(server.clone(), std::future::pending()).await;
        let listed = client.call_tool(LIST_TASKS, json!({})).await;
        assert_eq!(listed["isError"], false, "{listed}");
        assert_eq!(
            listed["structuredContent"]["tasks"],
            json!([{"name":"allowed", "description":"Allowed task", "environments":["dev"]}])
        );

        let outside = client
            .call_tool(RUN_TASK, json!({"task":"outside", "environment":"dev"}))
            .await;
        assert_eq!(outside["isError"], true, "{outside}");
        let wrong_environment = client
            .call_tool(RUN_TASK, json!({"task":"allowed", "environment":"prod"}))
            .await;
        assert_eq!(wrong_environment["isError"], true, "{wrong_environment}");

        let run_arguments = json!({"task":"allowed", "environment":"dev", "include_reason":true});
        let policy = project_dir.path().join("sotto.policy.toml");
        std::fs::write(&policy, "version = 1\nmax_timeout_seconds = 600").unwrap();
        let blocked_list = client.call_tool(LIST_TASKS, json!({})).await;
        let blocked_run = client.call_tool(RUN_TASK, run_arguments.clone()).await;
        assert_eq!(
            blocked_run["structuredContent"]["reason"],
            "manifest_unavailable"
        );
        for response in [blocked_list, blocked_run] {
            assert_eq!(response["isError"], true, "{response}");
            assert!(!response.to_string().contains("outside"), "{response}");
            assert!(
                !response.to_string().contains("max_timeout_seconds"),
                "{response}"
            );
        }
        std::fs::write(&policy, "version = 1\nmax_timeout_seconds = 601").unwrap();

        let config_path = project_dir.path().join("sotto.toml");
        let saved = std::fs::read(&config_path).unwrap();
        std::fs::write(&config_path, "broken-project-marker = [").unwrap();
        let unavailable = client.call_tool(RUN_TASK, run_arguments.clone()).await;
        std::fs::write(&config_path, saved).unwrap();
        assert_eq!(
            unavailable["structuredContent"]["reason"],
            "project_unavailable"
        );
        assert!(!unavailable.to_string().contains("broken-project-marker"));
        approvals
            .connection
            .execute_batch("BEGIN IMMEDIATE")
            .unwrap();
        let busy = client.call_tool(RUN_TASK, run_arguments.clone()).await;
        approvals.connection.execute_batch("ROLLBACK").unwrap();
        assert_eq!(busy["structuredContent"]["reason"], "approval_unavailable");
        let completed = client.call_tool(RUN_TASK, run_arguments.clone()).await;
        assert_eq!(
            completed["structuredContent"]["status"], "completed",
            "{completed}"
        );
        let history =
            crate::agent_runner::wait_for_history(data.path(), &config.project_id, &root_key).await;
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].source.as_deref(), Some("mcp"));
        assert_eq!(history[0].session_id.as_deref(), Some(active.id.as_str()));
        let exhausted_run = client.call_tool(RUN_TASK, run_arguments.clone()).await;
        assert_eq!(exhausted_run["isError"], true, "{exhausted_run}");
        assert_eq!(
            exhausted_run["structuredContent"]["reason"],
            "agent_session_denied"
        );
        let exhausted_list = client.call_tool(LIST_TASKS, json!({})).await;
        assert_eq!(exhausted_list["isError"], true, "{exhausted_list}");
        client.close().await;
        server_task.await.unwrap().unwrap();

        // A worker still has its own slot, but the coordinator used the last shared one.
        server.state.lock().unwrap().approvals = ApprovalStore::open(data.path())
            .unwrap()
            .with_agent_session(worker.id);
        let (mut client, server_task) =
            start_test_server(server.clone(), std::future::pending()).await;
        let denied = client.call_tool(RUN_TASK, run_arguments.clone()).await;
        assert_eq!(
            denied["structuredContent"]["reason"],
            "agent_session_denied"
        );
        assert_eq!(
            client.call_tool(LIST_TASKS, json!({})).await["isError"],
            true
        );
        client.close().await;
        server_task.await.unwrap().unwrap();

        server.state.lock().unwrap().approvals = approvals.with_agent_session(revoked.id);
        let (mut client, server_task) = start_test_server(server, std::future::pending()).await;
        let revoked_run = client.call_tool(RUN_TASK, run_arguments).await;
        assert_eq!(revoked_run["isError"], true, "{revoked_run}");
        let revoked_list = client.call_tool(LIST_TASKS, json!({})).await;
        assert_eq!(revoked_list["isError"], true, "{revoked_list}");
        client.close().await;
        server_task.await.unwrap().unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn approved_mcp_run_injects_canary_and_returns_no_child_output() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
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
        let project = Vault::create_project(&store, &keypair, "MCP canary test").unwrap();
        let config = crate::config::Config {
            project_id: project.id,
            project: "MCP canary test".into(),
            environment: "dev".into(),
            org_id: None,
        };
        config.save_to(root.path()).unwrap();
        let marker = root.path().join("canary-seen");
        let script = format!(
            r#"test "$MCP_CANARY" = "synthetic-value" && touch {:?}; printf 'synthetic-value from child output'"#,
            marker
        );
        let manifest = format!(
            r#"version = 2

[[task]]
name = "verify"
description = "Canary test"
executable = "/bin/sh"
args = ["-c", {script:?}]
environments = ["dev"]
[task.permissions]
secrets = ["MCP_CANARY"]

[[task]]
name = "fail"
description = "Failure mapping test"
executable = "/bin/sh"
args = ["-c", "echo 'hidden failure output'; echo 'Tests: 1 failed, 1 total' >&2; exit 7"]
environments = ["dev"]
[task.permissions]
secrets = []
[task.result]
format = "test-summary"

[[task]]
name = "slow"
description = "Timeout mapping test"
executable = "/bin/sh"
args = ["-c", "sleep 5"]
environments = ["dev"]
timeout_seconds = 1
[task.permissions]
secrets = []
"#
        );
        std::fs::write(root.path().join("sotto.tasks.toml"), manifest).unwrap();
        let app = App::new(&store, &keychain);
        app.set(&config, "MCP_CANARY", b"synthetic-value").unwrap();
        let canonical_root = std::fs::canonicalize(root.path()).unwrap();
        let manifest = TaskManifest::load_from(&canonical_root).unwrap();
        let approvals = ApprovalStore::open(data.path()).unwrap();
        for task in manifest.tasks() {
            let executable = task.resolve_executable(&canonical_root).unwrap();
            let fingerprint =
                approval_fingerprint(&manifest.fingerprint_for(task.name()).unwrap(), &executable)
                    .unwrap();
            approvals
                .approve(
                    &config.project_id,
                    &project_root_key(&canonical_root),
                    task.name(),
                    "dev",
                    &fingerprint,
                )
                .unwrap();
        }
        let server = SottoMcpServer::new(canonical_root, store, keychain, approvals);
        let (mut client, server_task) = start_test_server(server, std::future::pending()).await;
        let listed = client.request("tools/list", json!({})).await;
        assert_eq!(listed["result"]["tools"].as_array().unwrap().len(), 2);

        let policy_path = root.path().join("sotto.policy.toml");
        std::fs::write(&policy_path, "version = 1\nallowed_environments = []\n").unwrap();
        let listed = client.call_tool(LIST_TASKS, json!({})).await;
        assert_eq!(listed["isError"], true, "{listed}");

        let denied = client
            .call_tool(
                RUN_TASK,
                json!({"task":"verify", "environment":"dev", "include_reason":true}),
            )
            .await;
        assert_eq!(denied["isError"], true, "{denied}");
        assert_eq!(
            denied["structuredContent"]["reason"], "manifest_unavailable",
            "{denied}"
        );
        assert!(!marker.exists(), "the denied task should not execute");

        std::fs::write(
            &policy_path,
            "version = 1\nallowed_environments = [\"dev\"]\n",
        )
        .unwrap();
        let listed = client.call_tool(LIST_TASKS, json!({})).await;
        assert_eq!(listed["isError"], false, "{listed}");

        let result = client
            .call_tool(RUN_TASK, json!({"task":"verify", "environment":"dev"}))
            .await;
        assert_eq!(result["isError"], false);
        assert!(
            marker.exists(),
            "the approved task should receive its canary"
        );
        let serialized = serde_json::to_string(&result).unwrap();
        assert!(!serialized.contains("synthetic-value"), "{serialized}");
        assert!(!serialized.contains("child output"), "{serialized}");

        let failed = client
            .call_tool(
                RUN_TASK,
                json!({"task":"fail", "environment":"dev", "include_reason": true}),
            )
            .await;
        assert!(failed["structuredContent"].get("reason").is_none());
        assert_eq!(failed["isError"], true);
        assert_eq!(failed["structuredContent"]["status"], "failed");
        assert_eq!(failed["structuredContent"]["exit_code"], 7);
        assert_eq!(failed["structuredContent"]["test_summary"]["failed"], 1);
        assert!(result["structuredContent"].get("test_summary").is_none());
        assert!(!serde_json::to_string(&failed)
            .unwrap()
            .contains("hidden failure output"));

        let timed_out = client
            .call_tool(RUN_TASK, json!({"task":"slow", "environment":"dev"}))
            .await;
        assert_eq!(timed_out["isError"], true);
        assert_eq!(timed_out["structuredContent"]["status"], "timed_out");
        assert_eq!(timed_out["structuredContent"]["exit_code"], Value::Null);

        client.close().await;
        server_task.await.unwrap().unwrap();
    }

    #[test]
    fn wait_failed_outcome_is_a_structured_mcp_error() {
        let result = outcome_result(TaskRunOutcome {
            task_name: "check".into(),
            environment: "dev".into(),
            status: TaskRunStatus::WaitFailed,
            exit_code: None,
            test_summary: None,
        })
        .wire();

        assert_eq!(result["isError"], true);
        assert_eq!(
            result["structuredContent"],
            json!({
                "task": "check",
                "environment": "dev",
                "status": "wait_failed",
                "exit_code": null,
                "summary": "task \"check\" could not be monitored in environment \"dev\"",
            })
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn request_cancellation_and_server_shutdown_stop_approved_children() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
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
        let project = Vault::create_project(&store, &keypair, "MCP cancellation test").unwrap();
        let config = crate::config::Config {
            project_id: project.id,
            project: "MCP cancellation test".into(),
            environment: "dev".into(),
            org_id: None,
        };
        config.save_to(root.path()).unwrap();
        let started = root.path().join("started");
        let marker = root.path().join("should-not-finish");
        let shutdown_started = root.path().join("shutdown-started");
        let shutdown_marker = root.path().join("shutdown-should-not-finish");
        let manifest = format!(
            "version = 1\n\n[[task]]\nname = \"slow\"\ndescription = \"Cancellation test\"\nexecutable = \"/bin/sh\"\nargs = [\"-c\", {:?}]\nenvironments = [\"dev\"]\n\n[[task]]\nname = \"shutdown_slow\"\ndescription = \"Shutdown test\"\nexecutable = \"/bin/sh\"\nargs = [\"-c\", {:?}]\nenvironments = [\"dev\"]\n",
            format!("touch {:?}; sleep 1; touch {:?}", started, marker),
            format!(
                "touch {:?}; sleep 1; touch {:?}",
                shutdown_started, shutdown_marker
            ),
        );
        std::fs::write(root.path().join("sotto.tasks.toml"), manifest).unwrap();
        let canonical_root = std::fs::canonicalize(root.path()).unwrap();
        let root_key = project_root_key(&canonical_root);
        let manifest = TaskManifest::load_from(&canonical_root).unwrap();
        let approvals = ApprovalStore::open(data.path()).unwrap();
        for task in manifest.tasks() {
            let executable = task.resolve_executable(&canonical_root).unwrap();
            let fingerprint =
                approval_fingerprint(&manifest.fingerprint_for(task.name()).unwrap(), &executable)
                    .unwrap();
            approvals
                .approve(
                    &config.project_id,
                    &root_key,
                    task.name(),
                    "dev",
                    &fingerprint,
                )
                .unwrap();
        }
        let server = SottoMcpServer::new(canonical_root, store, keychain, approvals);
        let (shutdown, shutdown_signal) = tokio::sync::oneshot::channel::<()>();
        let (mut client, server_task) = start_test_server(server, async move {
            let _ = shutdown_signal.await;
            Ok(())
        })
        .await;
        let slow_id = client
            .send_request(
                "tools/call",
                json!({"name": RUN_TASK, "arguments": {"task":"slow", "environment":"dev"}}),
            )
            .await;
        tokio::time::timeout(Duration::from_secs(2), async {
            while !started.exists() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("task child should start before cancellation");
        client
            .send(json!({
                "jsonrpc": "2.0",
                "method": "notifications/cancelled",
                "params": {"requestId": slow_id, "reason": "test cancellation"}
            }))
            .await;
        tokio::time::timeout(Duration::from_secs(3), async {
            while !marker.exists() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect_err("cancelled task must not complete its post-sleep action");
        assert!(!marker.exists());
        let history =
            crate::agent_runner::wait_for_history(data.path(), &config.project_id, &root_key).await;
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].status, "cancelled");
        assert_eq!(history[0].exit_code, None);
        assert_eq!(history[0].source.as_deref(), Some("mcp"));

        let _active_run = client
            .send_request(
                "tools/call",
                json!({"name": RUN_TASK, "arguments": {"task":"shutdown_slow", "environment":"dev"}}),
            )
            .await;
        tokio::time::timeout(Duration::from_secs(2), async {
            while !shutdown_started.exists() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("shutdown task child should start before server shutdown");
        shutdown.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(2), server_task)
            .await
            .expect("server shutdown should wait for its active child to stop")
            .unwrap()
            .unwrap();
        assert!(!shutdown_marker.exists());
        assert_eq!(
            client.lines.next_line().await.unwrap(),
            None,
            "cancelled requests must not receive responses"
        );
        client.close().await;
    }

    #[test]
    fn protocol_versions_are_negotiated_against_the_supported_set() {
        for supported in ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"] {
            assert_eq!(negotiate_protocol_version(Some(supported)), supported);
        }
        assert_eq!(
            negotiate_protocol_version(Some("1999-01-01")),
            DEFAULT_PROTOCOL_VERSION
        );
        assert_eq!(
            negotiate_protocol_version(Some("2026-07-28")),
            DEFAULT_PROTOCOL_VERSION
        );
        assert_eq!(negotiate_protocol_version(None), DEFAULT_PROTOCOL_VERSION);
    }

    #[tokio::test]
    async fn a_failed_shutdown_signal_is_reported_instead_of_a_clean_stop() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let store = Store::open_in_memory().unwrap();
        let keychain = MemoryKeychain::default();
        let server = SottoMcpServer::new(
            root.path().to_path_buf(),
            store,
            keychain,
            ApprovalStore::open(data.path()).unwrap(),
        );
        let (shutdown, shutdown_signal) = tokio::sync::oneshot::channel::<Result<()>>();
        let (client, server_task) = start_test_server(server, async move {
            match shutdown_signal.await {
                Ok(result) => result,
                Err(_) => Ok(()),
            }
        })
        .await;
        shutdown
            .send(Err(Error::Io("signal handler failed".into())))
            .unwrap();
        let error = tokio::time::timeout(Duration::from_secs(2), server_task)
            .await
            .expect("the shutdown signal should end the server")
            .unwrap()
            .expect_err("a failed signal should be reported");
        assert!(
            error.to_string().contains("signal handler failed"),
            "{error}"
        );
        client.close().await;
    }

    #[tokio::test]
    async fn non_object_tool_arguments_are_rejected_instead_of_emptied() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let store = Store::open_in_memory().unwrap();
        let keychain = MemoryKeychain::default();
        let server = SottoMcpServer::new(
            root.path().to_path_buf(),
            store,
            keychain,
            ApprovalStore::open(data.path()).unwrap(),
        );
        let (mut client, server_task) = start_test_server(server, std::future::pending()).await;
        let id = client
            .send_request("tools/call", json!({"name": LIST_TASKS, "arguments": []}))
            .await;
        let response = client.read_response(id).await;
        assert_eq!(response["error"]["code"], CODE_INVALID_PARAMS);
        assert!(response.get("result").is_none(), "{response}");
        client.close().await;
        server_task.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn requests_without_the_jsonrpc_version_are_rejected() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let store = Store::open_in_memory().unwrap();
        let keychain = MemoryKeychain::default();
        let server = SottoMcpServer::new(
            root.path().to_path_buf(),
            store,
            keychain,
            ApprovalStore::open(data.path()).unwrap(),
        );
        let (mut client, server_task) = start_test_server(server, std::future::pending()).await;
        client
            .send(json!({"id": 99, "method": "tools/list", "params": {}}))
            .await;
        let response = client.read_response(99).await;
        assert_eq!(response["error"]["code"], CODE_INVALID_REQUEST);
        assert!(response.get("result").is_none(), "{response}");
        client.close().await;
        server_task.await.unwrap().unwrap();
    }

    struct FailingWriter;

    impl AsyncWrite for FailingWriter {
        fn poll_write(
            self: std::pin::Pin<&mut Self>,
            _context: &mut std::task::Context<'_>,
            _buffer: &[u8],
        ) -> std::task::Poll<std::io::Result<usize>> {
            std::task::Poll::Ready(Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "test broken pipe",
            )))
        }

        fn poll_flush(
            self: std::pin::Pin<&mut Self>,
            _context: &mut std::task::Context<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }

        fn poll_shutdown(
            self: std::pin::Pin<&mut Self>,
            _context: &mut std::task::Context<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }
    }

    #[tokio::test]
    async fn a_failed_response_write_terminates_the_server() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let store = Store::open_in_memory().unwrap();
        let keychain = MemoryKeychain::default();
        let server = SottoMcpServer::new(
            root.path().to_path_buf(),
            store,
            keychain,
            ApprovalStore::open(data.path()).unwrap(),
        );
        let (client_transport, server_reader) = tokio::io::duplex(64 * 1024);
        let server_task = tokio::spawn(async move {
            server
                .serve_transport(server_reader, FailingWriter, std::future::pending())
                .await
        });
        let (_client_reader, mut client_writer) = tokio::io::split(client_transport);
        client_writer
            .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-11-25\",\"capabilities\":{},\"clientInfo\":{\"name\":\"sotto-test\",\"version\":\"1\"}}}\n")
            .await
            .unwrap();
        client_writer.flush().await.unwrap();
        let error = tokio::time::timeout(Duration::from_secs(2), server_task)
            .await
            .expect("a failed write should end the server")
            .unwrap()
            .expect_err("a failed write should be reported");
        assert!(
            error.to_string().contains("writing MCP response"),
            "{error}"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn oversized_message_stops_the_active_child_before_returning_its_error() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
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
        let project = Vault::create_project(&store, &keypair, "MCP oversize test").unwrap();
        let config = crate::config::Config {
            project_id: project.id,
            project: "MCP oversize test".into(),
            environment: "dev".into(),
            org_id: None,
        };
        config.save_to(root.path()).unwrap();
        let started = root.path().join("started");
        let marker = root.path().join("should-not-finish");
        let manifest = format!(
            "version = 1\n\n[[task]]\nname = \"slow\"\ndescription = \"Oversize test\"\nexecutable = \"/bin/sh\"\nargs = [\"-c\", {:?}]\nenvironments = [\"dev\"]\n",
            format!("touch {:?}; sleep 1; touch {:?}", started, marker),
        );
        std::fs::write(root.path().join("sotto.tasks.toml"), manifest).unwrap();
        let canonical_root = std::fs::canonicalize(root.path()).unwrap();
        let manifest = TaskManifest::load_from(&canonical_root).unwrap();
        let approvals = ApprovalStore::open(data.path()).unwrap();
        let task = &manifest.tasks()[0];
        let executable = task.resolve_executable(&canonical_root).unwrap();
        let fingerprint =
            approval_fingerprint(&manifest.fingerprint_for(task.name()).unwrap(), &executable)
                .unwrap();
        approvals
            .approve(
                &config.project_id,
                &project_root_key(&canonical_root),
                task.name(),
                "dev",
                &fingerprint,
            )
            .unwrap();
        let server = SottoMcpServer::new(canonical_root, store, keychain, approvals);
        let (mut client, server_task) = start_test_server(server, std::future::pending()).await;
        client
            .send_request(
                "tools/call",
                json!({"name": RUN_TASK, "arguments": {"task":"slow", "environment":"dev"}}),
            )
            .await;
        tokio::time::timeout(Duration::from_secs(2), async {
            while !started.exists() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("task child should start before the oversized message");
        client
            .writer
            .write_all("x".repeat(MAX_MESSAGE_BYTES + 1).as_bytes())
            .await
            .unwrap();
        client.writer.write_all(b"\n").await.unwrap();
        client.writer.flush().await.unwrap();
        let error = tokio::time::timeout(Duration::from_secs(2), server_task)
            .await
            .expect("oversized message should end the server")
            .unwrap()
            .expect_err("oversized message should be reported");
        assert!(error.to_string().contains("size limit"), "{error}");
        tokio::time::timeout(Duration::from_secs(2), async {
            while !marker.exists() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect_err("the stopped child must not complete its post-sleep action");
        assert!(!marker.exists());
        client.close().await;
    }
}
