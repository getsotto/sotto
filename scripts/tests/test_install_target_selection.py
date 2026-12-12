"""Offline tests for the release-target selection in install.sh.

install.sh maps `uname -s` and `uname -m` onto a release target triple and builds the archive URL
from it. The download-sequence suite (test_install_preserves_existing_binary.py) pins uname to
Linux/x86_64, so a swapped macOS archive or a broken Linux ARM branch in the target table would
still pass it. This suite walks every supported platform plus an unsupported one.

It runs the real installer with a fixed SOTTO_VERSION and a stubbed uname. A recording curl stub
logs the URL it was asked for and then fails, so the installer stops at its first download and the
test can read back exactly which archive was requested. Nothing touches the network, and every file
lives in a disposable temporary directory. The expected target triples below are written out by hand
on purpose: deriving them from install.sh would let the test agree with a broken table.
"""

import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
INSTALL_SH = ROOT / "install.sh"

VERSION = "v9.9.9-test"
RELEASE_BASE = f"https://github.com/getsotto/sotto/releases/download/{VERSION}"

# (uname -s, uname -m, expected release target triple)
SUPPORTED_PLATFORMS = (
    ("Darwin", "arm64", "aarch64-apple-darwin"),
    ("Darwin", "x86_64", "x86_64-apple-darwin"),
    ("Linux", "aarch64", "aarch64-unknown-linux-gnu"),
    ("Linux", "x86_64", "x86_64-unknown-linux-gnu"),
)

# install.sh is POSIX sh. Run it with the first shell we can find; SOTTO_TEST_SHELL lets a developer
# point the suite at a specific binary. If no shell is present the tests skip rather than fail.
SHELL = (
    os.environ.get("SOTTO_TEST_SHELL")
    or shutil.which("sh")
    or shutil.which("bash")
    or ""
)

# uname reports whatever platform the case under test asks for, so the host never matters.
UNAME_STUB = """#!/bin/sh
case "$1" in
  -s) printf '%s\\n' "${SOTTO_TEST_OS:?}" ;;
  -m) printf '%s\\n' "${SOTTO_TEST_ARCH:?}" ;;
  *)  printf '%s\\n' "${SOTTO_TEST_OS:?}" ;;
esac
"""

# curl records each requested URL and then fails, so install.sh aborts at its first download and no
# later request is ever made. It never touches the network.
CURL_STUB = """#!/bin/sh
url=""
while [ $# -gt 0 ]; do
  case "$1" in
    -o)    shift 2 ;;
    http*) url="$1"; shift ;;
    *)     shift ;;
  esac
done
printf '%s\\n' "$url" >> "${SOTTO_CURL_LOG:?}"
exit 22
"""

# cosign discovery is made deterministic: this stub shadows whatever the developer has installed.
# The installer fails at the first download, long before cosign could be consulted.
COSIGN_STUB = """#!/bin/sh
echo "cosign stub must not be invoked by the offline tests" >&2
exit 1
"""


class InstallerTargetSelection(unittest.TestCase):
    """Each case runs the real install.sh in a disposable directory and reads the curl log."""

    def setUp(self):
        if not SHELL:
            self.skipTest("no POSIX shell (sh or bash) available; cannot run install.sh")
        if not INSTALL_SH.is_file():
            self.skipTest(f"installer not found at {INSTALL_SH}")

    def run_installer(self, os_name, arch):
        work = Path(self.enterContext(tempfile.TemporaryDirectory()))
        (work / "bin").mkdir()
        (work / "home").mkdir()
        (work / "tmp").mkdir()
        curl_log = work / "curl.log"

        for name, body in (("uname", UNAME_STUB), ("curl", CURL_STUB), ("cosign", COSIGN_STUB)):
            stub = work / "bin" / name
            stub.write_text(body, newline="\n")
            stub.chmod(0o755)

        shutil.copyfile(INSTALL_SH, work / "install.sh")

        path_parts = [str(work / "bin")]
        if parent_path := os.environ.get("PATH"):
            path_parts.append(parent_path)

        env = dict(os.environ)
        env["PATH"] = os.pathsep.join(path_parts)
        env["HOME"] = str(work / "home")
        env["TMPDIR"] = str(work / "tmp")
        env["SOTTO_VERSION"] = VERSION
        env["SOTTO_INSTALL_DIR"] = str(work / "install")
        env["SOTTO_TEST_OS"] = os_name
        env["SOTTO_TEST_ARCH"] = arch
        env["SOTTO_CURL_LOG"] = str(curl_log)

        result = subprocess.run(
            [SHELL, "./install.sh"], cwd=str(work), env=env, capture_output=True, text=True
        )
        requested = curl_log.read_text().splitlines() if curl_log.is_file() else []
        return result, requested, work

    def test_each_supported_platform_requests_its_own_archive(self):
        for os_name, arch, target in SUPPORTED_PLATFORMS:
            with self.subTest(platform=f"{os_name}/{arch}"):
                result, requested, work = self.run_installer(os_name, arch)
                expected = f"{RELEASE_BASE}/sotto-{VERSION}-{target}.tar.gz"
                self.assertIn(f"installing sotto {VERSION} ({target})", result.stderr)
                self.assertEqual(requested, [expected], result.stdout + result.stderr)
                # The recording curl fails the first download, so the installer must stop there.
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(f"download failed: {expected}", result.stderr)
                self.assertFalse((work / "install" / "sotto").exists(), "nothing installed")

    def test_unsupported_platform_fails_without_any_download(self):
        result, requested, work = self.run_installer("Linux", "riscv64")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("no prebuilt binary for Linux/riscv64", result.stderr)
        self.assertEqual(requested, [], "no download attempt for an unsupported platform")
        self.assertFalse((work / "install" / "sotto").exists(), "nothing installed")


if __name__ == "__main__":
    unittest.main()
