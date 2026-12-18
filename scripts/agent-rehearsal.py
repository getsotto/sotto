"""Rehearse agent onboarding with a built Sotto CLI and synthetic local files."""

import argparse
import json
import os
from pathlib import Path
from queue import Empty, Queue
import shlex
import shutil
import subprocess
import sys
import tempfile
from threading import Thread
import tomllib

TIMEOUT = 15
TASK = "check-fixture"
IDENTITY = {"task": TASK, "environment": "dev"}
BLOCKER = {**IDENTITY, "reason": "approval_required", "exit_code": None}


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def run_cli(cli, project, env, *args, status=0):
    result = subprocess.run(
        [cli, *args], cwd=project, env=env, stdin=subprocess.DEVNULL,
        capture_output=True, encoding="utf-8", timeout=TIMEOUT,
    )
    require(
        result.returncode == status,
        f"{' '.join(args)} exited {result.returncode}, expected {status}: {result.stderr}",
    )
    return result.stdout


def check_setups(cli, project, env, *scope):
    outputs = {
        host: run_cli(cli, project, env, "agent", "setup", host, *scope)
        for host in ("codex", "claude", "vscode", "gemini", "claude-project", "stdio")
    }
    codex = tomllib.loads(outputs["codex"])["mcp_servers"]["sotto"]
    vscode = json.loads(outputs["vscode"])["servers"]["sotto"]
    claude = shlex.split(outputs["claude"])
    gemini = json.loads(outputs["gemini"])["mcpServers"]["sotto"]
    claude_project = json.loads(outputs["claude-project"])["mcpServers"]["sotto"]
    stdio = json.loads(outputs["stdio"])
    require(Path(codex.pop("cwd")).samefile(project), "Codex points outside the project")
    require(
        vscode.pop("cwd") == "${workspaceFolder}" and vscode.pop("type") == "stdio",
        "VS Code must use workspace-relative stdio",
    )
    for host, config in (("Gemini", gemini), ("stdio", stdio)):
        require(Path(config.pop("cwd")).samefile(project), f"{host} points outside the project")
    require(
        claude_project.pop("type") == "stdio" and "cwd" not in claude_project,
        "Claude project must use stdio and inherit the working directory",
    )
    configs = {
        "codex": codex,
        "vscode": vscode,
        "gemini": gemini,
        "claude-project": claude_project,
        "stdio": stdio,
    }
    data_dir = env["SOTTO_DATA_DIR"]
    for host, config in configs.items():
        require(
            Path(config["command"]).samefile(cli)
            and config["args"] == ["mcp", *scope]
            and config["env"] == {"SOTTO_DATA_DIR": data_dir},
            f"Unexpected {host} launch configuration: {config}",
        )
    require(
        claude[:1] == ["cd"] and len(claude) == 16 + len(scope)
        and Path(claude[1]).samefile(project)
        and claude[2:12] == [
            "&&", "claude", "mcp", "add", "--scope", "local", "--transport",
            "stdio", "sotto", "--env",
        ]
        and claude[12:] == [f"SOTTO_DATA_DIR={data_dir}", "--", str(cli), "mcp", *scope],
        f"Unexpected Claude setup command: {claude}",
    )
    configs["claude"] = {
        "command": claude[14],
        "args": claude[15:],
        "env": {"SOTTO_DATA_DIR": claude[12].split("=", 1)[1]},
    }
    return configs


def check_mcp(config, project, env):
    with tempfile.TemporaryFile(mode="w+t", encoding="utf-8") as stderr:
        with subprocess.Popen(
            [config["command"], *config["args"]], cwd=project,
            env={**env, **config["env"]}, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            stderr=stderr, text=True, encoding="utf-8",
        ) as process:
            lines = Queue()
            def read_stdout():
                try:
                    for line in process.stdout:
                        lines.put(line)
                finally:
                    lines.put(None)

            reader = Thread(target=read_stdout, daemon=True)
            reader.start()

            def send(method, params=None, request_id=None):
                message = {"jsonrpc": "2.0", "method": method}
                if params is not None:
                    message["params"] = params
                if request_id is not None:
                    message["id"] = request_id
                process.stdin.write(json.dumps(message) + "\n")
                process.stdin.flush()
                if request_id is None:
                    return None
                try:
                    line = lines.get(timeout=TIMEOUT)
                except Empty:
                    raise RuntimeError(f"MCP timed out waiting for {method}") from None
                require(line is not None, f"MCP closed stdout during {method}")
                reply = json.loads(line)
                require(
                    reply.get("jsonrpc") == "2.0" and reply.get("id") == request_id
                    and "result" in reply and "error" not in reply,
                    f"Unexpected response to {method}: {reply}",
                )
                return reply["result"]

            try:
                hello = send("initialize", {
                    "protocolVersion": "2025-11-25",
                    "capabilities": {},
                    "clientInfo": {"name": "sotto-agent-rehearsal", "version": "1"},
                }, 1)
                require(
                    hello["protocolVersion"] == "2025-11-25"
                    and "tools" in hello["capabilities"], f"Unexpected handshake: {hello}",
                )
                send("notifications/initialized")
                tools = send("tools/list", {}, 2)["tools"]
                require(
                    sorted(tool["name"] for tool in tools) == ["list_tasks", "run_task"],
                    f"Unexpected MCP tools: {tools}",
                )
                discovery = send("tools/call", {"name": "list_tasks", "arguments": {}}, 3)
                tasks = discovery["structuredContent"]["tasks"]
                require(
                    not discovery.get("isError") and len(tasks) == 1
                    and tasks[0]["name"] == TASK and tasks[0]["environments"] == ["dev"],
                    f"Unexpected MCP discovery: {discovery}",
                )
                denied = send("tools/call", {
                    "name": "run_task", "arguments": {**IDENTITY, "include_reason": True},
                }, 4)
                payload = denied["structuredContent"]
                require(
                    denied.get("isError") is True and payload.get("status") == "error"
                    and all(key in payload and payload[key] == value for key, value in BLOCKER.items()),
                    f"Unexpected MCP denial: {denied}",
                )
                process.stdin.close()
                require(process.wait(timeout=TIMEOUT) == 0, "MCP failed to shut down cleanly")
                require(lines.get(timeout=TIMEOUT) is None, "Unexpected extra MCP stdout")
            finally:
                if process.poll() is None:
                    process.kill()
                    process.wait(timeout=TIMEOUT)
                reader.join(timeout=TIMEOUT)
                stderr.seek(0)
                diagnostics = stderr.read()
                if diagnostics:
                    print(diagnostics, file=sys.stderr, end="")


def check_scoped_setups(cli, project, env, manifest, assignment):
    # Give the parent two tasks and the worker only one, so unscoped discovery fails.
    task = manifest.split("\n", 1)[1] + "\n[task.permissions]\nsecrets = []\nephemeral_home = true\n"
    other_task = "other-fixture"
    (project / "sotto.tasks.toml").write_text(
        "version = 2\n" + task + task.replace(f'name = "{TASK}"', f'name = "{other_task}"'),
        encoding="utf-8",
    )
    report = json.loads(run_cli(cli, project, env, "task", "policy", "--json"))
    require(report == {"version": 1, "passed": True, "violations": []}, f"Unexpected policy result: {report}")
    parent = json.loads(run_cli(
        cli, project, env, "session", "create", "--name", "rehearsal-parent",
        "--tasks", f"{TASK},{other_task}", "--env", "dev", "--json",
    ))["id"]
    worker = json.loads(run_cli(
        cli, project, env, "session", "delegate", parent, "--name", "rehearsal-worker",
        "--max-runs", "1", "--tasks", TASK, "--env", "dev", "--json",
    ))["id"]
    status = json.loads(run_cli(cli, project, env, "session", "status", worker, "--json"))
    require(
        status["parent_id"] == parent and status["state"] == "active" and status["remaining_runs"] == 1,
        f"Unexpected worker budget: {status}",
    )
    fleet = json.loads(run_cli(cli, project, env, "session", "fleet", "--env", "dev", "--json"))
    require(
        fleet["version"] == 1 and fleet["counts"]["active"] == 2
        and {row["session_id"]: row["parent_id"] for row in fleet["sessions"]} == {parent: None, worker: parent},
        f"Unexpected fleet snapshot: {fleet}",
    )
    assignment.write_text(f"{worker}\n", encoding="utf-8")

    launches = []
    for scope in (("--session", worker), ("--worker-file", str(assignment))):
        for config in check_setups(cli, project, env, *scope).values():
            check_mcp(config, project, env)
            launches.append(config)

    run_cli(cli, project, env, "session", "revoke", parent)
    status = json.loads(run_cli(cli, project, env, "session", "status", worker, "--wait", "1", "--json"))
    require(
        status["state"] == "revoked" and status["remaining_runs"] == 0,
        f"Worker did not inherit revocation: {status}",
    )
    for config in launches:
        result = subprocess.run(
            [config["command"], *config["args"]], cwd=project,
            env={**env, **config["env"]}, input="", capture_output=True,
            encoding="utf-8", timeout=TIMEOUT,
        )
        require(
            result.returncode > 0 and not result.stdout,
            f"Revoked worker MCP startup was not refused: {result}",
        )
    return parent, worker


def check_session_audit(cli, project, env, parent, worker):
    events = json.loads(run_cli(cli, project, env, "session", "audit", "--json"))
    require(
        [(event["kind"], event["session_id"], event["parent_id"]) for event in events]
        == [("revoked", parent, None), ("delegated", worker, parent), ("created", parent, None)],
        "Expected creation, delegation and revocation without any charge for denied requests",
    )


def check_batch_revocation(cli, project, env):
    ids = [
        json.loads(run_cli(
            cli, project, env, "session", "create", "--name", name,
            "--tasks", TASK, "--env", "dev", "--json",
        ))["id"]
        for name in ("first", "second")
    ]
    args = ("session", "revoke-many", *ids, "--env", "dev", "--json")
    for flags, expected in (((), "active"), (("--apply",), "revoked")):
        report = json.loads(run_cli(cli, project, env, *args, *flags))
        require(report["applied"] == bool(flags), f"Unexpected revocation result: {report}")
        for session in ids:
            state = json.loads(run_cli(cli, project, env, "session", "status", session, "--json"))
            require(state["state"] == expected, f"Unexpected session after revocation command: {state}")


def rehearse(cli):
    example = Path(__file__).resolve().parents[1] / "examples/agent-onboarding"
    with tempfile.TemporaryDirectory(prefix="sotto-agent-") as directory:
        root = Path(directory).resolve()
        project = root / "agent's project"
        project.mkdir()
        (project / "nested").mkdir()
        shutil.copyfile(example / "rehearsal.sotto.toml", project / "sotto.toml")
        manifest = (example / "sotto.tasks.toml").read_text(encoding="utf-8")
        manifest = manifest.replace('"python3"', json.dumps(sys.executable, ensure_ascii=False))
        (project / "sotto.tasks.toml").write_text(manifest, encoding="utf-8")
        marker = project / "spawned"
        (project / "check_fixture.py").write_text(
            "from pathlib import Path\nPath(__file__).with_name('spawned').touch()\n",
            encoding="utf-8",
        )

        env = {key: value for key, value in os.environ.items() if not key.upper().startswith("SOTTO_")}
        data = root / "local data"
        env["SOTTO_DATA_DIR"] = str(data)
        home = root / "home"
        home.mkdir()
        env.update(HOME=str(home), XDG_CONFIG_HOME=str(home / "config"))
        nested = project / "nested"
        doctor = run_cli(cli, nested, env, "agent", "doctor")
        require("Valid project configuration and task manifest" in doctor, f"Unexpected doctor: {doctor}")
        launch = check_setups(cli, project, env)
        preflight = run_cli(cli, project, env, "task", "check", TASK, "--env", "dev", "--json", status=1)
        require(json.loads(preflight) == {**BLOCKER, "status": "blocked"}, f"Unexpected preflight: {preflight}")
        require(not (data / "store.db").exists(), "Preflight opened the secret store")
        check_mcp(launch["codex"], project, env)
        shutil.copyfile(example / "worker.policy.toml", project / "sotto.policy.toml")
        report = json.loads(run_cli(cli, nested, env, "task", "policy", "--json", status=1))
        require(report == {
            "version": 1, "passed": False,
            "violations": [
                {"task": TASK, "rule": rule}
                for rule in ("allowed_secrets", "allow_inherit_environment", "require_ephemeral_home")
            ],
        }, f"Unexpected legacy policy result: {report}")
        blocked = run_cli(cli, nested, env, "task", "validate", status=1)
        require(not blocked, "Policy rejection must not report a valid manifest")
        run_cli(cli, project, env, "mcp", status=1)
        parent, worker = check_scoped_setups(cli, project, env, manifest, root / "worker assignment")
        require(not marker.exists(), "The unapproved task executed")
        # A missing best-effort event must not skip the enforcement checks above.
        print("Passed revoked worker startup refusal and non-execution checks", flush=True)
        check_session_audit(cli, project, env, parent, worker)
        check_batch_revocation(cli, project, env)
        sequence = json.loads(run_cli(
            cli, project, env, "session", "run", "--name", "denied", "--tasks", TASK,
            "--env", "dev", "--json", status=1,
        ))
        require(
            sequence["status"] == "blocked" and sequence["revoked"]
            and sequence["results"][0]["reason"] == "approval_required",
            f"Unexpected sequence result: {sequence}",
        )
        final = json.loads(run_cli(cli, project, env, "session", "status", sequence["session_id"], "--json"))
        require(final["state"] == "revoked" and not marker.exists(), "Denied sequence left an active session or ran")
    print(
        "Passed doctor, policy checks, unscoped setup and preflight, unapproved execution denial, "
        "six-target scoped MCP discovery and session audit"
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path, help="path to the built Sotto binary")
    rehearse(parser.parse_args().cli.resolve(strict=True))
