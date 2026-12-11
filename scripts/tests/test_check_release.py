"""Offline tests for the release metadata check that guards the platform builds.

A release whose notes file is missing used to be discovered only in the final publish step, after
every platform had run its tests and built. These cases run the real script against temporary
workspace fixtures so the early failure and its path-bearing diagnostic stay covered locally.
"""

import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts/check-release"

CARGO_TOML = """[workspace]
members = []

[workspace.package]
version = "0.12.0"
edition = "2021"
"""


class ReleaseMetadataCheck(unittest.TestCase):
    def setUp(self):
        self.bash = shutil.which("bash")
        if not self.bash:
            self.skipTest("bash is required to run scripts/check-release")
        if not SCRIPT.is_file():
            self.skipTest(f"release check not found at {SCRIPT}")

    def workspace(self):
        work = Path(self.enterContext(tempfile.TemporaryDirectory()))
        (work / "Cargo.toml").write_text(CARGO_TOML, encoding="utf-8")
        (work / "release-notes").mkdir()
        return work

    def run_check(self, root, tag="v0.12.0"):
        env = os.environ.copy()
        env["RELEASE_TAG"] = tag
        return subprocess.run(
            [self.bash, str(SCRIPT), "--root", str(root)],
            text=True,
            capture_output=True,
            env=env,
        )

    def test_missing_notes_fails_with_the_expected_path(self):
        result = self.run_check(self.workspace())

        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn("release-notes/0.12.0.md", result.stderr)

    def test_present_notes_passes_and_names_the_file(self):
        work = self.workspace()
        (work / "release-notes/0.12.0.md").write_text("Sotto 0.12.0\n", encoding="utf-8")

        result = self.run_check(work)

        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("release-notes/0.12.0.md", result.stdout)

    def test_mismatched_tag_still_fails_before_the_notes_check(self):
        result = self.run_check(self.workspace(), tag="v0.11.1")

        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn("does not match workspace version", result.stderr)


if __name__ == "__main__":
    unittest.main()
