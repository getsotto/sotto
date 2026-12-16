"""Linux-only loopback check for the remote stdio transport on a disposable CI runner."""

import json
import os
from pathlib import Path
import pwd
import runpy
import shlex
import socket
import subprocess
import sys
import tempfile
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
    assignment.write_text(session("delegate", parent, "--name", "worker", "--max-runs", "1") + "\n")
    identity, host = root / "identity", root / "host"
    for key in (identity, host):
        subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-f", key], check=True)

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
        pins.write_text(f"[127.0.0.1]:{port} " + host.with_suffix(".pub").read_text())
        launch = {"command": sys.executable, "env": {}, "args": [
            str(HERE / "connect.py"), f"{user}@127.0.0.1", "--port", str(port),
            "--identity", str(identity), "--known-hosts", str(pins),
        ]}
        with ThreadPoolExecutor(max_workers=1) as pool:
            server = pool.submit(serve_once, listener, config)
            local["check_mcp"](launch, project, env)
            server.result()
    local["require"](not (project / "spawned").exists(), "Unapproved task ran")


if __name__ == "__main__":
    if sys.platform != "linux" or os.getuid() == 0:
        sys.exit("Run as an unprivileged user on a disposable Linux runner")
    with tempfile.TemporaryDirectory(dir=Path.home()) as directory:
        rehearse(Path(sys.argv[1]).resolve(strict=True), Path(directory))
    print("Remote MCP handshake, discovery and approval denial passed")
