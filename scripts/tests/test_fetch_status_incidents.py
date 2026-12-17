"""Offline decisions for the status workflow's incident fetch."""

import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FETCH = ROOT / "scripts/fetch-status-incidents"
BUILD = ROOT / "scripts/build-status"

GH_STUB = r"""#!/usr/bin/env bash
set -u
printf '%s\n' "$*" >> "$CALLS"
if [ "$1 $2" = "issue list" ]; then
  printf '%s' "${ISSUE_OUTPUT:-}"
  exit "${ISSUE_EXIT:-0}"
fi
if [ "$1 $2" = "label list" ]; then
  printf '%s' "${LABEL_OUTPUT:-}"
  exit "${LABEL_EXIT:-0}"
fi
exit 99
"""


class FetchStatusIncidents(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.dir = Path(self.temp.name)
        self.bin = self.dir / "bin"
        self.bin.mkdir()
        gh = self.bin / "gh"
        gh.write_text(GH_STUB, newline="\n")
        gh.chmod(0o755)
        self.env = os.environ.copy()
        self.env.update({
            "PATH": f"{self.bin}:/usr/bin:/bin",
            "CALLS": str(self.dir / "calls.log"),
            "INCIDENT_BUDGET": "200",
            "GH_TOKEN": "offline-test-token",
            "GH_REPO": "example/status",
        })

    def tearDown(self):
        self.temp.cleanup()

    def fetch(self, issue_exit, label_exit, label_output="", issue_output=""):
        self.env.update({
            "ISSUE_EXIT": str(issue_exit),
            "LABEL_EXIT": str(label_exit),
            "LABEL_OUTPUT": label_output,
            "ISSUE_OUTPUT": issue_output,
        })
        return subprocess.run(
            ["bash", str(FETCH), "incidents.json"],
            cwd=self.dir, env=self.env, text=True, capture_output=True, check=False,
        )

    def test_both_lookups_failing_leaves_no_usable_incident_file(self):
        result = self.fetch(1, 1)

        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("could not read the incident log", result.stderr)
        self.assertFalse((self.dir / "incidents.json").exists())

        (self.dir / "summary.json").write_text('{"components":[]}\n')
        built = subprocess.run([
            sys.executable, str(BUILD), "--summary", "summary.json",
            "--incidents-unavailable", "--out", "site",
        ], cwd=self.dir, env=self.env, text=True, capture_output=True, check=False)
        self.assertEqual(built.returncode, 0, built.stderr)
        page = (self.dir / "site/index.html").read_text()
        self.assertIn("The incident log could not be read", page)

    def test_existing_incident_label_with_failed_issue_search_is_unavailable(self):
        result = self.fetch(1, 0, label_output="incident\nother")

        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertFalse((self.dir / "incidents.json").exists())

    def test_absent_incident_label_is_an_empty_history(self):
        result = self.fetch(1, 0, label_output="bug\nhelp wanted")

        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual((self.dir / "incidents.json").read_text(), "[]\n")

    def test_successful_issue_search_writes_its_response_without_label_lookup(self):
        result = self.fetch(0, 1, issue_output='[{"number":1}]')

        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual((self.dir / "incidents.json").read_text(), '[{"number":1}]')
        self.assertNotIn("label list", (self.dir / "calls.log").read_text())


if __name__ == "__main__":
    unittest.main()
