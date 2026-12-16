use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use serde_json::{json, Value};
use tempfile::tempdir;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::time::timeout;

fn write_project(root: &std::path::Path) {
    fs::create_dir_all(root).unwrap();
    fs::write(
        root.join("sotto.toml"),
        "project_id = \"11111111-1111-1111-1111-111111111111\"\nproject = \"example\"\nenvironment = \"dev\"\n",
    )
    .unwrap();
}

fn request(id: u64, method: &str, params: Value) -> String {
    json!({"jsonrpc":"2.0", "id":id, "method":method, "params":params}).to_string()
}

fn initialise_requests() -> [String; 2] {
    [
        request(
            1,
            "initialize",
            json!({
                "protocolVersion":"2025-11-25",
                "capabilities":{},
                "clientInfo":{"name":"sotto-mcp-test","version":"1"}
            }),
        ),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}).to_string(),
    ]
}

async fn run_stdio_mcp(
    project: &std::path::Path,
    data_dir: &std::path::Path,
    input: &str,
) -> std::process::Output {
    run_stdio_with_args(project, data_dir, input, &[]).await
}

async fn run_stdio_with_args(
    project: &std::path::Path,
    data_dir: &std::path::Path,
    input: &str,
    args: &[&str],
) -> std::process::Output {
    let mut pending: BTreeSet<_> = input
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).unwrap()["id"].as_u64())
        .collect();
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_sotto"))
        .arg("mcp")
        .args(args)
        .current_dir(project)
        .env("SOTTO_DATA_DIR", data_dir)
        .env("SOTTO_TOKEN", "parent-token-canary")
        .env("SOTTO_PASSWORD", "parent-password-canary")
        .env("SOTTO_SECRET_KEY", "parent-key-canary")
        .env_remove("CI")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout_reader = BufReader::new(child.stdout.take().unwrap());
    let mut stderr_reader = child.stderr.take().unwrap();
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();

    let result = timeout(Duration::from_secs(15), async {
        let exchange = async {
            stdin.write_all(input.as_bytes()).await?;
            let mut line = Vec::new();
            // EOF cancels in-flight calls, so keep stdin open until each request has a reply.
            while !pending.is_empty() {
                line.clear();
                if stdout_reader.read_until(b'\n', &mut line).await? == 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "MCP stdout closed",
                    ));
                }
                stdout.extend_from_slice(&line);
                let response: Value = serde_json::from_slice(&line).map_err(io::Error::other)?;
                if let Some(id) = response["id"].as_u64() {
                    pending.remove(&id);
                }
            }
            drop(stdin);
            stdout_reader.read_to_end(&mut stdout).await?;
            child.wait().await
        };
        tokio::try_join!(exchange, stderr_reader.read_to_end(&mut stderr))
    })
    .await;

    match result {
        Ok(Ok((status, _))) => std::process::Output {
            status,
            stdout,
            stderr,
        },
        error => {
            let _ = child.start_kill();
            let _ = timeout(Duration::from_secs(2), child.wait()).await;
            panic!(
                "MCP exchange failed: {error:?}; pending reply IDs: {pending:?}\nstdout: {}\nstderr: {}",
                String::from_utf8_lossy(&stdout),
                String::from_utf8_lossy(&stderr),
            );
        }
    }
}

#[test]
fn mcp_requires_a_project_before_initialising_sotto_state() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("outside-project");
    let data = temp.path().join("sotto-data");
    fs::create_dir_all(&project).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_sotto"))
        .arg("mcp")
        .current_dir(&project)
        .env("SOTTO_DATA_DIR", &data)
        .output()
        .unwrap();

    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("run `sotto init`"), "{stderr}");
    assert!(
        !data.exists(),
        "MCP startup should validate the project first"
    );
}

#[test]
fn mcp_requires_a_valid_task_file_before_initialising_sotto_state() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let data = temp.path().join("sotto-data");
    write_project(&project);

    let output = Command::new(env!("CARGO_BIN_EXE_sotto"))
        .arg("mcp")
        .current_dir(&project)
        .env("SOTTO_DATA_DIR", &data)
        .output()
        .unwrap();

    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("sotto.tasks.toml"), "{stderr}");
    assert!(
        !data.exists(),
        "MCP startup should validate the task file first"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn stdio_mcp_lists_only_strict_task_tools_and_never_spawns_without_approval() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let data = temp.path().join("sotto-data");
    write_project(&project);
    let marker = project.join("spawned");
    let manifest = format!(
        "version = 1\n\n[[task]]\nname = \"danger\"\ndescription = \"A test-only task\"\nexecutable = \"/bin/sh\"\nargs = [\"-c\", {:?}]\nenvironments = [\"dev\"]\n",
        format!("touch {:?}", marker)
    );
    fs::write(project.join("sotto.tasks.toml"), manifest).unwrap();

    let [initialise, initialised] = initialise_requests();
    let mut input = vec![
        initialise,
        initialised,
        request(2, "tools/list", json!({})),
        request(3, "tools/call", json!({"name":"list_tasks","arguments":{}})),
        request(
            4,
            "tools/call",
            json!({"name":"run_task","arguments":{"task":"danger","environment":"dev","command":"touch /tmp/forbidden"}}),
        ),
        request(
            5,
            "tools/call",
            json!({"name":"run_task","arguments":{"task":"danger","environment":"dev"}}),
        ),
        request(
            6,
            "tools/call",
            json!({"name":"run_task","arguments":{"task":"danger","environment":"prod"}}),
        ),
        request(
            7,
            "tools/call",
            json!({"name":"run_task","arguments":{"task":"danger","environment":"prod","include_reason":true}}),
        ),
        request(
            8,
            "tools/call",
            json!({"name":"run_task","arguments":{"task":"danger","environment":"dev","include_reason":false}}),
        ),
        request(
            9,
            "tools/call",
            json!({"name":"run_task","arguments":{"task":"danger","environment":"dev","session":"override"}}),
        ),
        request(
            10,
            "tools/call",
            json!({"name":"list_tasks","arguments":{"session":"override"}}),
        ),
    ];
    input.push(String::new());
    let output = run_stdio_mcp(&project, &data, &input.join("\n")).await;
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let responses = stdout
        .lines()
        .map(|line| {
            serde_json::from_str::<Value>(line).unwrap_or_else(|error| {
                panic!("stdout must contain only MCP JSON messages, got {line:?}: {error}")
            })
        })
        .collect::<Vec<_>>();
    let by_id = |id| {
        responses
            .iter()
            .find(|response| response["id"] == id)
            .unwrap()
    };

    let listed_tools = by_id(2)["result"]["tools"].as_array().unwrap();
    let mut names = listed_tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect::<Vec<_>>();
    names.sort_unstable();
    assert_eq!(names, ["list_tasks", "run_task"]);
    let run_schema = listed_tools
        .iter()
        .find(|tool| tool["name"] == "run_task")
        .unwrap();
    assert_eq!(run_schema["inputSchema"]["additionalProperties"], false);
    assert_eq!(
        run_schema["inputSchema"]["required"],
        json!(["task", "environment"])
    );
    assert_eq!(run_schema["outputSchema"]["additionalProperties"], false);
    assert_eq!(
        run_schema["outputSchema"]["required"],
        json!(["task", "environment", "status", "exit_code", "summary"])
    );

    let listed_tasks = &by_id(3)["result"]["structuredContent"]["tasks"];
    assert_eq!(listed_tasks[0]["name"], "danger");
    assert_eq!(listed_tasks[0]["description"], "A test-only task");
    assert_eq!(listed_tasks[0]["environments"], json!(["dev"]));
    assert!(listed_tasks.to_string().find("approval").is_none());

    assert!(
        by_id(4).get("error").is_some(),
        "extra command input must be rejected"
    );
    assert_eq!(by_id(5)["result"]["isError"], true);
    assert!(by_id(5)["result"]["structuredContent"]["summary"]
        .as_str()
        .unwrap()
        .contains("no current local approval"));
    assert_eq!(by_id(6)["result"]["isError"], true);
    assert!(by_id(6)["result"]["structuredContent"]["summary"]
        .as_str()
        .unwrap()
        .contains("does not allow environment"));
    assert_eq!(
        run_schema["inputSchema"]["properties"]["include_reason"]["type"],
        "boolean"
    );
    assert_eq!(
        run_schema["outputSchema"]["properties"]["reason"]["type"],
        "string"
    );
    let typed_denial = &by_id(7)["result"];
    assert_eq!(typed_denial["isError"], true);
    assert_eq!(
        typed_denial["structuredContent"]["reason"],
        "environment_not_allowed"
    );
    assert_eq!(
        serde_json::from_str::<Value>(typed_denial["content"][0]["text"].as_str().unwrap())
            .unwrap(),
        typed_denial["structuredContent"]
    );
    assert!(by_id(6)["result"]["structuredContent"]
        .get("reason")
        .is_none());
    assert_eq!(by_id(5)["result"], by_id(8)["result"]);
    assert_eq!(by_id(9)["error"]["code"], -32602);
    assert_eq!(by_id(10)["error"]["code"], -32602);
    assert!(!marker.exists(), "an unapproved task must not spawn");
    assert!(!stdout.contains("parent-token-canary"));
    assert!(!stdout.contains("parent-password-canary"));
    assert!(!stdout.contains("parent-key-canary"));
}

#[tokio::test]
async fn mcp_list_tasks_accepts_v2_and_omits_permissions() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let data = temp.path().join("sotto-data");
    write_project(&project);
    fs::write(
        project.join("sotto.tasks.toml"),
        "version = 2\n\n[[task]]\nname = \"test\"\ndescription = \"Run tests\"\nexecutable = \"cargo\"\nenvironments = [\"dev\"]\n\n[task.permissions]\nsecrets = [\"SYNTHETIC_KEY\"]\ninherit_environment = false\n",
    )
    .unwrap();

    let [initialise, initialised] = initialise_requests();
    let input = [
        initialise,
        initialised,
        request(2, "tools/call", json!({"name":"list_tasks","arguments":{}})),
        String::new(),
    ]
    .join("\n");
    let output = run_stdio_mcp(&project, &data, &input).await;
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let response: Value = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|response| response["id"] == 2)
        .unwrap();
    let tasks = &response["result"]["structuredContent"]["tasks"];
    assert_eq!(
        tasks,
        &json!([{"name":"test","description":"Run tests","environments":["dev"]}])
    );
    assert!(!tasks.to_string().contains("permissions"));
    assert!(!tasks.to_string().contains("SYNTHETIC_KEY"));
    assert!(!tasks.to_string().contains("inherit_environment"));
}

#[tokio::test]
async fn mcp_always_ask_run_task_returns_approval_required_without_prompting() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("project");
    let data = temp.path().join("sotto-data");
    write_project(&project);
    fs::write(
        project.join("sotto.tasks.toml"),
        r#"version = 2

[[task]]
name = "test"
description = "Review the fixture task"
executable = "cargo"
args = ["--version"]
environments = ["dev"]

[task.permissions]
secrets = []
approval = "always-ask"
"#,
    )
    .unwrap();

    let [initialise, initialised] = initialise_requests();
    let input = [
        initialise,
        initialised,
        request(
            2,
            "tools/call",
            json!({
                "name": "run_task",
                "arguments": {"task": "test", "environment": "dev", "include_reason": true},
            }),
        ),
        String::new(),
    ]
    .join("\n");
    let output = run_stdio_mcp(&project, &data, &input).await;
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(!stderr.contains("Review this task"), "{stderr}");
    assert!(!stderr.contains("Run this task now?"), "{stderr}");
    let responses: Vec<Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let response = responses
        .iter()
        .find(|response| response["id"] == 2)
        .unwrap();
    let result = &response["result"];
    assert_eq!(result["isError"], true, "{response}");
    let payload = &result["structuredContent"];
    assert_eq!(payload["task"], "test");
    assert_eq!(payload["environment"], "dev");
    assert_eq!(payload["status"], "error");
    assert_eq!(payload["reason"], "approval_required");
    assert_eq!(payload.get("exit_code"), Some(&Value::Null));
    let summary = payload["summary"].as_str().unwrap();
    assert!(summary.contains("confirmation on each run"), "{summary}");
}

fn write_session_manifest(project: &std::path::Path) {
    let executable = std::env::current_exe().unwrap();
    let mut manifest = String::from("version = 2\n");
    for name in ["visible", "hidden"] {
        manifest.push_str(&format!(
            r#"
[[task]]
name = "{name}"
description = "Fixture"
executable = {executable:?}
environments = ["dev", "prod"]
[task.permissions]
secrets = []
"#
        ));
    }
    fs::write(project.join("sotto.tasks.toml"), manifest).unwrap();
}

#[tokio::test]
async fn stdio_session_limits_discovery_and_refuses_revoked_startup() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("repo");
    let data = temp.path().join("data");
    write_project(&project);
    write_session_manifest(&project);
    let cli = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_sotto"))
            .current_dir(&project)
            .env("SOTTO_DATA_DIR", &data)
            .args(args)
            .output()
            .unwrap()
    };
    let created = cli(&[
        "session", "create", "--name", "ci", "--tasks", "visible", "--env", "dev", "--json",
    ]);
    assert!(created.status.success(), "{created:?}");
    let session: Value = serde_json::from_slice(&created.stdout).unwrap();
    let id = session["id"].as_str().unwrap();
    let mut input = initialise_requests().to_vec();
    input.push(request(
        2,
        "tools/call",
        json!({"name":"list_tasks","arguments":{}}),
    ));
    input.push(String::new());
    let result = run_stdio_with_args(&project, &data, &input.join("\n"), &["--session", id]).await;
    assert!(result.status.success(), "{result:?}");
    let listed = String::from_utf8(result.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|v| v["id"] == 2)
        .unwrap();
    assert_eq!(
        listed["result"]["structuredContent"]["tasks"],
        json!([{"name":"visible","description":"Fixture","environments":["dev"]}])
    );
    assert!(cli(&["session", "revoke", id]).status.success());
    let refused = cli(&["mcp", "--session", id]);
    assert!(!refused.status.success());
    assert!(refused.stdout.is_empty());
}

fn cli_output(project: &std::path::Path, data: &std::path::Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_sotto"))
        .args(args)
        .current_dir(project)
        .env("SOTTO_DATA_DIR", data)
        .output()
        .unwrap()
}

fn create_worker_sessions(project: &std::path::Path, data: &std::path::Path) -> (String, String) {
    write_session_manifest(project);

    let parent = cli_output(
        project,
        data,
        &[
            "session",
            "create",
            "--name",
            "parent",
            "--tasks",
            "visible,hidden",
            "--env",
            "dev",
            "--json",
        ],
    );
    assert!(
        parent.status.success(),
        "{}",
        String::from_utf8_lossy(&parent.stderr)
    );
    let parent: Value = serde_json::from_slice(&parent.stdout).unwrap();
    let parent_id = parent["id"].as_str().unwrap().to_owned();

    let worker = cli_output(
        project,
        data,
        &[
            "session",
            "delegate",
            &parent_id,
            "--name",
            "visible-worker",
            "--max-runs",
            "1",
            "--tasks",
            "visible",
            "--env",
            "dev",
            "--json",
        ],
    );
    assert!(
        worker.status.success(),
        "{}",
        String::from_utf8_lossy(&worker.stderr)
    );
    let worker: Value = serde_json::from_slice(&worker.stdout).unwrap();
    (parent_id, worker["id"].as_str().unwrap().to_owned())
}

fn assert_mcp_startup_refused(project: &std::path::Path, data: &std::path::Path, args: &[&str]) {
    let output = cli_output(project, data, args);
    assert!(
        !output.status.success(),
        "unexpectedly accepted arguments {args:?}; stdout: {}; stderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.stdout.is_empty(),
        "refused MCP startup must not write to stdout: {}",
        String::from_utf8_lossy(&output.stdout)
    );
}

#[tokio::test]
async fn stdio_mcp_worker_file_lists_only_delegated_tasks_and_accepts_optional_newline() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("repo");
    let data = temp.path().join("data");
    write_project(&project);
    let (parent_id, worker_id) = create_worker_sessions(&project, &data);
    assert_ne!(parent_id, worker_id);

    let worker_file = temp.path().join("worker-id");
    assert!(worker_file.is_absolute());
    assert!(!worker_file.starts_with(&project));
    let worker_file_arg = worker_file.to_str().unwrap();
    for contents in [&worker_id, &format!("{worker_id}\n")] {
        fs::write(&worker_file, contents).unwrap();
        let mut input = initialise_requests().to_vec();
        input.push(request(
            2,
            "tools/call",
            json!({"name":"list_tasks","arguments":{}}),
        ));
        input.push(String::new());
        let output = run_stdio_with_args(
            &project,
            &data,
            &input.join("\n"),
            &["--worker-file", worker_file_arg],
        )
        .await;
        assert!(
            output.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let listed = String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .find(|response| response["id"] == 2)
            .unwrap();
        assert_eq!(
            listed["result"]["structuredContent"]["tasks"],
            json!([{"name":"visible","description":"Fixture","environments":["dev"]}])
        );
    }
}

#[test]
fn mcp_worker_file_refuses_parent_id_and_worker_with_revoked_parent() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("repo");
    let data = temp.path().join("data");
    write_project(&project);
    let (parent_id, worker_id) = create_worker_sessions(&project, &data);
    let worker_file = temp.path().join("worker-id");
    let worker_file_arg = worker_file.to_str().unwrap();

    fs::write(&worker_file, &parent_id).unwrap();
    assert_mcp_startup_refused(&project, &data, &["mcp", "--worker-file", worker_file_arg]);

    assert!(
        cli_output(&project, &data, &["session", "revoke", &parent_id])
            .status
            .success()
    );
    fs::write(&worker_file, &worker_id).unwrap();
    assert_mcp_startup_refused(&project, &data, &["mcp", "--worker-file", worker_file_arg]);
}

#[test]
fn mcp_worker_file_rejects_malformed_oversize_and_unsafe_paths() {
    let temp = tempdir().unwrap();
    let project = temp.path().join("repo");
    let data = temp.path().join("data");
    write_project(&project);
    let (_parent_id, worker_id) = create_worker_sessions(&project, &data);
    let outside_file = temp.path().join("worker-id");
    let outside_file_arg = outside_file.to_str().unwrap();

    fs::write(&outside_file, "not-a-uuid").unwrap();
    assert_mcp_startup_refused(&project, &data, &["mcp", "--worker-file", outside_file_arg]);
    fs::write(&outside_file, vec![b'a'; 4096]).unwrap();
    assert_mcp_startup_refused(&project, &data, &["mcp", "--worker-file", outside_file_arg]);

    fs::write(&outside_file, &worker_id).unwrap();
    assert_mcp_startup_refused(&project, &data, &["mcp", "--worker-file", "../worker-id"]);

    let in_checkout_file = project.join("worker-id");
    fs::write(&in_checkout_file, &worker_id).unwrap();
    assert_mcp_startup_refused(
        &project,
        &data,
        &["mcp", "--worker-file", in_checkout_file.to_str().unwrap()],
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;

        let symlink_file = temp.path().join("worker-id-link");
        symlink(&outside_file, &symlink_file).unwrap();
        assert_mcp_startup_refused(
            &project,
            &data,
            &["mcp", "--worker-file", symlink_file.to_str().unwrap()],
        );
    }

    assert_mcp_startup_refused(
        &project,
        &data,
        &[
            "mcp",
            "--worker-file",
            outside_file_arg,
            "--session",
            &worker_id,
        ],
    );
}
