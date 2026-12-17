use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, Output, Stdio};

use serde_json::{json, Value};
use tempfile::TempDir;

struct Fixture {
    temp: TempDir,
    parent: Value,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("project");
        let data = temp.path().join("data");
        fs::create_dir(&root).unwrap();
        fs::write(
            root.join("sotto.toml"),
            "project_id = \"11111111-1111-1111-1111-111111111111\"\nproject = \"example\"\nenvironment = \"dev\"\n",
        )
        .unwrap();
        let executable = std::env::current_exe().unwrap();
        let manifest = ["test", "other"]
            .map(|name| {
                format!(
                    "\n[[task]]\nname = \"{name}\"\ndescription = \"Fixture task\"\nexecutable = {:?}\nargs = [\"--version\"]\nenvironments = [\"dev\", \"qa\"]\n",
                    executable.to_string_lossy()
                )
            })
            .concat();
        fs::write(
            root.join("sotto.tasks.toml"),
            format!("version = 1\n{manifest}"),
        )
        .unwrap();
        let parent = success(
            command(&root, &data)
                .args([
                    "session",
                    "create",
                    "--name",
                    "parent",
                    "--tasks",
                    "test",
                    "--env",
                    "dev",
                    "--ttl",
                    "5m",
                    "--max-runs",
                    "2",
                    "--json",
                ])
                .output()
                .unwrap(),
        );
        Self { temp, parent }
    }

    fn split(&self, environment: &str, plan: &[u8]) -> Output {
        let mut child = command(
            &self.temp.path().join("project"),
            &self.temp.path().join("data"),
        )
        .args([
            "session",
            "split",
            self.parent["id"].as_str().unwrap(),
            "--env",
            environment,
            "--json",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
        if let Err(error) = child.stdin.take().unwrap().write_all(plan) {
            assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
        }
        child.wait_with_output().unwrap()
    }

    fn assert_rejected(&self, environment: &str, plan: &[u8]) {
        let output = self.split(environment, plan);
        assert!(!output.status.success());
        for stream in [&output.stdout, &output.stderr] {
            assert!(!String::from_utf8_lossy(stream).contains("private-marker"));
        }
        let sessions = success(
            command(
                &self.temp.path().join("project"),
                &self.temp.path().join("data"),
            )
            .args(["session", "ls", "--json"])
            .output()
            .unwrap(),
        );
        assert_eq!(sessions, json!([self.parent]));
    }
}

fn command(root: &Path, data: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_sotto"));
    command
        .current_dir(root)
        .env("SOTTO_DATA_DIR", data)
        .env("CI", "true");
    command
}

fn success(output: Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn worker(name: &str, task: &str, max_runs: u32) -> Value {
    json!({"name": name, "tasks": [task], "ttl": "30m", "max_runs": max_runs})
}

#[test]
fn split_returns_workers_in_plan_order_and_clips_expiry() {
    let fixture = Fixture::new();
    assert!(fixture.parent.get("parent_id").is_none());
    let plan = json!([worker("zeta", "test", 2), worker("alpha", "test", 2)]);
    let result = success(fixture.split("dev", plan.to_string().as_bytes()));
    let workers = result.as_array().unwrap();
    assert_eq!(workers.len(), 2);
    for (child, name) in workers.iter().zip(["zeta", "alpha"]) {
        assert_eq!(child["name"], name);
        assert_eq!(child["parent_id"], fixture.parent["id"]);
        assert_eq!(child["expires_at_ms"], fixture.parent["expires_at_ms"]);
        assert_eq!(child["runs"], 0);
        assert_eq!(child["max_runs"], 2);
    }
}

#[test]
fn invalid_plan_leaves_only_the_parent() {
    let fixture = Fixture::new();
    let first = worker("first", "test", 1);
    let mut unknown_field = worker("second", "test", 1);
    unknown_field["private-marker"] = json!(true);
    for invalid in [
        json!([first, unknown_field]),
        json!([first, {"name": "second", "tasks": ["test"], "ttl": "5m"}]),
        json!([first, worker("first", "test", 1)]),
        json!([first, worker("second", "private-marker", 1)]),
        json!([]),
        Value::Array(
            (0..33)
                .map(|i| worker(&format!("worker-{i}"), "test", 1))
                .collect(),
        ),
    ] {
        fixture.assert_rejected("dev", invalid.to_string().as_bytes());
    }
}

#[test]
fn oversized_input_is_rejected_even_with_a_valid_json_prefix() {
    let fixture = Fixture::new();
    let mut plan = json!([worker("first", "test", 1)]).to_string().into_bytes();
    plan.resize(64 * 1024 + 1, b' ');
    fixture.assert_rejected("dev", &plan);
}

#[test]
fn split_rejects_workers_outside_parent_scope() {
    let fixture = Fixture::new();
    let first = worker("first", "test", 1);
    fixture.assert_rejected("qa", json!([first]).to_string().as_bytes());
    for out_of_scope in [worker("second", "other", 1), worker("second", "test", 3)] {
        fixture.assert_rejected("dev", json!([first, out_of_scope]).to_string().as_bytes());
    }
}
