"""Linux-only loopback check for the remote stdio transport on a disposable CI runner."""

import json
import os
from pathlib import Path
import pwd
import runpy
import selectors
import shlex
import signal
import socket
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor

HERE = Path(__file__).resolve().parent
local = runpy.run_path(str(HERE.parents[1] / "scripts/agent-rehearsal.py"))


def serve_once(listener, config):
    # Inetd mode lets the test own the listening socket and accept exactly one peer.
    with listener.accept()[0] as peer:
        daemon = subprocess.run(
            ["/usr/sbin/sshd", "-i", "-e", "-f", config], stdin=peer, stdout=peer, timeout=45,
        )
        # In inetd mode sshd can exit 255 after a clean client disconnect.
        # check_mcp independently requires every reply and a zero client exit.
        if daemon.returncode not in (0, 255):
            daemon.check_returncode()


INITIALISE = (json.dumps({
    "jsonrpc": "2.0", "id": 1, "method": "initialize",
    "params": {
        "protocolVersion": "2025-11-25",
        "capabilities": {},
        "clientInfo": {"name": "sotto-worker-rehearsal", "version": "1"},
    },
}) + "\n").encode()


def interrupt_client(argv, project, env):
    timeout = local["TIMEOUT"]
    with subprocess.Popen(
        argv, cwd=project, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
    ) as client, selectors.DefaultSelector() as ready:
        try:
            client.stdin.write(INITIALISE)
            client.stdin.flush()
            ready.register(client.stdout, selectors.EVENT_READ)
            deadline = time.monotonic() + timeout
            reply = bytearray()
            while b"\n" not in reply:
                remaining = deadline - time.monotonic()
                local["require"](remaining > 0 and ready.select(remaining),
                                 "MCP timed out before client interruption")
                chunk = os.read(client.stdout.fileno(), 4096)
                local["require"](chunk, "MCP closed stdout before client interruption")
                reply.extend(chunk)
            hello = json.loads(reply.split(b"\n", 1)[0])
            local["require"](
                hello.get("jsonrpc") == "2.0" and hello.get("id") == 1
                and "tools" in hello.get("result", {}).get("capabilities", {}),
                f"Unexpected handshake before interruption: {hello}",
            )
            client.kill()
            local["require"](client.wait(timeout=timeout) == -signal.SIGKILL, "SSH client was not interrupted")
        finally:
            if client.poll() is None:
                client.kill()
                client.wait(timeout=timeout)


def check_rejection(argv, project, env, status, diagnostic):
    result = subprocess.run(
        argv, cwd=project, env=env, input=INITIALISE, capture_output=True,
        timeout=local["TIMEOUT"],
    )
    local["require"](
        result.returncode == status and not result.stdout and diagnostic in result.stderr,
        f"Expected {diagnostic!r} with exit {status} and empty stdout; "
        f"got exit {result.returncode}, stdout={result.stdout!r}, stderr={result.stderr!r}",
    )


def rehearse(cli, root):
    project = root / "project"
    project.mkdir()
    example = HERE.parents[1] / "examples/agent-onboarding"
    (project / "sotto.toml").write_bytes((example / "rehearsal.sotto.toml").read_bytes())
    manifest = (example / "sotto.tasks.toml").read_text().replace('"python3"', json.dumps(sys.executable))
    (project / "sotto.tasks.toml").write_text(manifest)
    (project / "check_fixture.py").write_text("from pathlib import Path\nPath('spawned').touch()\n")
    data = root / "data"
    env = {"PATH": "/usr/bin:/bin", "HOME": str(root), "SOTTO_DATA_DIR": str(data)}

    def session(*args):
        return json.loads(local["run_cli"](cli, project, env, "session", *args,
                          "--tasks", local["TASK"], "--env", "dev", "--json"))["id"]

    parent = session("create", "--name", "team")
    assignment = root / "assignment"
    def delegate(name):
        return session("delegate", parent, "--name", name, "--max-runs", "1")

    worker = delegate("worker")
    assignment.write_text(worker + "\n")
    identity, host, wrong_host = (root / name for name in ("identity", "host", "wrong_host"))
    for key in (identity, host, wrong_host):
        subprocess.run(
            ["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", key],
            check=True, timeout=local["TIMEOUT"],
        )

    user = pwd.getpwuid(os.getuid()).pw_name
    config = root / "sshd_config"
    command = shlex.join(["env", "-i", *(f"{k}={v}" for k, v in env.items()),
                          str(cli), "mcp", "--worker-file", str(assignment)])
    config.write_text(f"""HostKey {host}
AuthorizedKeysFile {identity}.pub
AllowUsers {user}
AuthenticationMethods publickey
DisableForwarding yes
PermitTTY no
PermitUserRC no
ForceCommand cd {shlex.quote(str(project))} && exec {command}
""")
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        listener.listen(1)
        listener.settimeout(15)
        port = listener.getsockname()[1]
        pins = root / "known_hosts"
        def pin(key):
            pins.write_text(f"[127.0.0.1]:{port} " + key.with_suffix(".pub").read_text())

        launch = {"command": sys.executable, "env": {}, "args": [
            str(HERE / "connect.py"), f"{user}@127.0.0.1", "--port", str(port),
            "--identity", str(identity), "--known-hosts", str(pins),
        ]}
        argv = [launch["command"], *launch["args"]]
        with ThreadPoolExecutor(max_workers=1) as pool:
            def attempt(check, *args):
                server = pool.submit(serve_once, listener, config)
                check(*args)
                server.result()

            pin(host)
            attempt(interrupt_client, argv, project, env)
            attempt(local["check_mcp"], launch, project, env)

            replacement = delegate("replacement")
            local["require"](replacement != worker, "Replacement worker reused the original ID")
            local["run_cli"](cli, project, env, "session", "revoke", worker)
            attempt(check_rejection, argv, project, env, 1, b"agent session is unavailable for this task")

            pending = assignment.with_suffix(".new")
            pending.write_text(replacement + "\n")
            pending.replace(assignment)
            attempt(local["check_mcp"], launch, project, env)

            pin(wrong_host)
            attempt(check_rejection, argv, project, env, 255, b"Host key verification failed")
            pin(host)
            attempt(local["check_mcp"], launch, project, env)
    local["require"](not (project / "spawned").exists(), "Unapproved task ran")


if __name__ == "__main__":
    if sys.platform != "linux" or os.getuid() == 0:
        sys.exit("Run as an unprivileged user on a disposable Linux runner")
    with tempfile.TemporaryDirectory(dir=Path.home()) as directory:
        rehearse(Path(sys.argv[1]).resolve(strict=True), Path(directory))
    print("Remote MCP discovery, approval denial, reconnect, worker rotation, revocation and host pin checks passed")
