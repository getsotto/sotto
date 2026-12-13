import json
import os
from pathlib import Path
import subprocess
import sys

import winpty


PASSWORD = "disposable-fixture-password"
SECRET = "synthetic-task-json-value"
TASK = "check-fixture"
ENVIRONMENT = "dev"
SOTTO = str(Path(sys.argv[1]).resolve(strict=True))


def interactive(args, exchanges):
    # Sotto must see a developer terminal to accept approval.
    terminal_env = dict(os.environ)
    terminal_env.pop("CI", None)
    child = winpty.PtyProcess.spawn([SOTTO, *args], env=terminal_env)
    try:
        for prompt, response in exchanges:
            received = ""
            while prompt not in received:
                try:
                    received += child.read()
                except EOFError:
                    raise RuntimeError(f"CLI exited before prompt {prompt!r}") from None
            child.write(response + "\r")
        try:
            while child.read():
                pass
        except EOFError:
            pass
        assert child.wait() == 0, f"{args[:2]} failed in the terminal"
    finally:
        if child.isalive():
            child.close(force=True)


def write_fixture():
    Path("sotto.tasks.toml").write_text(
        f'''version = 1

[[task]]
name = "{TASK}"
description = "Verify delivery of the disposable dev environment"
executable = {json.dumps(sys.executable, ensure_ascii=False)}
args = ["check_fixture.py"]
environments = ["{ENVIRONMENT}"]
timeout_seconds = 10
''',
        encoding="utf-8",
    )
    Path("check_fixture.py").write_text(
        f'''import os
from pathlib import Path
import sys

value = os.environ.get("SOTTO_TASK_JSON_FIXTURE")
if value != {SECRET!r}:
    raise SystemExit(2)
code = int(Path("fixture-exit-code").read_text(encoding="utf-8"))
print(value, flush=True)
print(value, file=sys.stderr, flush=True)
Path("fixture-ran").write_text(str(code), encoding="utf-8")
raise SystemExit(code)
''',
        encoding="utf-8",
    )


def verify_run(exit_code, status, reason):
    marker = Path("fixture-ran")
    marker.unlink(missing_ok=True)
    Path("fixture-exit-code").write_text(str(exit_code), encoding="utf-8")
    result = subprocess.run(
        [SOTTO, "task", "run", TASK, "--env", ENVIRONMENT, "--json"],
        stdin=subprocess.DEVNULL,
        capture_output=True,
        timeout=30,
    )
    for output in (result.stdout, result.stderr):
        for value in (SECRET, PASSWORD):
            assert value.encode("ascii") not in output, f"{status}: fixture value leaked"
    assert result.returncode == exit_code, f"{status}: CLI exited {result.returncode}"
    assert marker.is_file(), f"{status}: fixture did not run with the injected value"
    assert marker.read_text(encoding="utf-8") == str(exit_code)
    try:
        payload = json.loads(result.stdout)
    except ValueError:
        raise AssertionError(f"{status}: stdout was not a single JSON result") from None
    assert payload == {
        "task": TASK,
        "environment": ENVIRONMENT,
        "status": status,
        "reason": reason,
        "exit_code": exit_code,
    }, f"{status}: unexpected JSON result"
    print(f"Verified {status} JSON, exit code {exit_code} and no fixture values", flush=True)


def main():
    write_fixture()
    interactive(
        ["init", "--name", "task-json-fixture", "--env", ENVIRONMENT],
        [("Choose a master password:", PASSWORD), ("Confirm master password:", PASSWORD)],
    )
    interactive(
        ["set", "SOTTO_TASK_JSON_FIXTURE", "--env", ENVIRONMENT],
        [("Value:", SECRET)],
    )
    interactive(
        ["task", "approve", TASK, "--env", ENVIRONMENT],
        [("Approve this task and environment?", "y")],
    )
    print("Approved the trusted fixture through the terminal", flush=True)
    verify_run(0, "completed", None)
    verify_run(1, "failed", "failed")


if __name__ == "__main__":
    main()
