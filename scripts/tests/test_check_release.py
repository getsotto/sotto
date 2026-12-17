"""Offline tests for the release metadata check that guards the platform builds.

A release whose notes file is missing used to be discovered only in the final publish step, after
every platform had run its tests and built. These cases run the real script against temporary
workspace fixtures so the early failure and its path-bearing diagnostic stay covered locally.
"""

import json
import os
import runpy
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


class ReleaseCandidateTests(unittest.TestCase):
    def setUp(self):
        self.candidate = runpy.run_path(str(ROOT / "scripts/release-candidate"))["candidate"]
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        (self.root / "Cargo.toml").write_text(CARGO_TOML)
        (self.root / "COMPATIBILITY.md").write_text("[Notes](release-notes/0.12.0.md)")
        (self.root / "web").mkdir()
        self.package = self.root / "web/package.json"
        self.package.write_text(json.dumps({"version": "0.12.0"}))
        self.lock = self.root / "web/package-lock.json"
        self.lock.write_text(json.dumps({
            "version": "0.12.0", "packages": {"": {"version": "0.12.0"}},
        }))

    def test_rehearsal_covers_candidate_inputs(self):
        workflow = (ROOT / ".github/workflows/release.yml").read_text()
        paths = workflow.split("  pull_request:", 1)[1].split("  push:", 1)[0]
        for source in ("Cargo.toml", "Cargo.lock", "crates/*/Cargo.toml",
                       "COMPATIBILITY.md", "web/package.json",
                       "web/package-lock.json", "release-notes/**", "scripts/release-candidate",
                       "scripts/check-release"):
            self.assertIn(f'- "{source}"', paths)

    def test_candidate_and_matching_tag_use_the_same_version(self):
        for tag in (None, "", "v0.12.0"):
            self.assertEqual(self.candidate(self.root, tag), "v0.12.0")
        with self.assertRaisesRegex(ValueError, "tag"):
            self.candidate(self.root, "v0.11.0")

    def test_rejects_stale_web_versions(self):
        for path in (self.package, self.lock):
            original = json.loads(path.read_text())
            for key in original:
                stale = json.loads(path.read_text())
                entry = stale if key == "version" else stale["packages"][""]
                entry["version"] = "0.11.0"
                path.write_text(json.dumps(stale))
                with self.assertRaisesRegex(ValueError, "web"):
                    self.candidate(self.root, None)
                path.write_text(json.dumps(original))

    def test_invalid_package_shape_reports_the_manifest(self):
        for value in (None, [], {}, {"version": None}):
            self.package.write_text(json.dumps(value))
            with self.assertRaisesRegex(ValueError, "web/package.json"):
                self.candidate(self.root, None)

    def test_missing_lock_root_reports_the_lockfile(self):
        self.lock.write_text(json.dumps({"version": "0.12.0", "packages": []}))
        with self.assertRaisesRegex(ValueError, "web/package-lock.json"):
            self.candidate(self.root, None)

    def test_requires_current_compatibility_reference(self):
        (self.root / "COMPATIBILITY.md").write_text("[Old](release-notes/0.11.0.md)")
        with self.assertRaisesRegex(ValueError, "COMPATIBILITY"):
            self.candidate(self.root, None)


if __name__ == "__main__":
    unittest.main()
