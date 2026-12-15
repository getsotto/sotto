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


def check_setups(cli, project, env):
    outputs = {
        host: run_cli(cli, project, env, "agent", "setup", host)
        for host in ("codex", "claude", "vscode")
    }
    codex = tomllib.loads(outputs["codex"])["mcp_servers"]["sotto"]
    vscode = json.loads(outputs["vscode"])["servers"]["sotto"]
    claude = shlex.split(outputs["claude"])
    require(Path(codex.pop("cwd")).samefile(project), "Codex points outside the project")
    require(
        vscode.pop("cwd") == "${workspaceFolder}" and vscode.pop("type") == "stdio",
        "VS Code must use workspace-relative stdio",
    )
    data_dir = env["SOTTO_DATA_DIR"]
    for host, config in (("Codex", codex), ("VS Code", vscode)):
        require(
            Path(config["command"]).samefile(cli)
            and config["args"] == ["mcp"]
            and config["env"] == {"SOTTO_DATA_DIR": data_dir},
            f"Unexpected {host} launch configuration: {config}",
        )
    require(
        claude[:1] == ["cd"] and len(claude) == 16
        and Path(claude[1]).samefile(project)
        and claude[2:12] == [
            "&&", "claude", "mcp", "add", "--scope", "local", "--transport",
            "stdio", "sotto", "--env",
        ]
        and claude[12:] == [f"SOTTO_DATA_DIR={data_dir}", "--", str(cli), "mcp"],
        f"Unexpected Claude setup command: {claude}",
    )
    return codex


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
        nested = project / "nested"
        doctor = run_cli(cli, nested, env, "agent", "doctor")
        require("Valid project configuration and task manifest" in doctor, f"Unexpected doctor: {doctor}")
        launch = check_setups(cli, project, env)
        preflight = run_cli(cli, project, env, "task", "check", TASK, "--env", "dev", "--json", status=1)
        require(json.loads(preflight) == {**BLOCKER, "status": "blocked"}, f"Unexpected preflight: {preflight}")
        require(not (data / "store.db").exists(), "Preflight opened the secret store")
        check_mcp(launch, project, env)
        require(not marker.exists(), "The unapproved task executed")
    print("Passed doctor, three host setups, preflight, MCP discovery and unapproved execution denial")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path, help="path to the built Sotto binary")
    rehearse(parser.parse_args().cli.resolve(strict=True))
