"""Exercise the same evidence collector used after the native matrix."""

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


SCRIPTS = Path(__file__).resolve().parents[1]


class ReleaseEvidenceTests(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.report = json.loads((SCRIPTS / "tests/installer-baseline.json").read_text())
        self.env = dict(GITHUB_EVENT_NAME="pull_request", GITHUB_SHA="b" * 40,
                        GITHUB_RUN_ID="234", GITHUB_RUN_ATTEMPT="2", VERIFICATION_ATTEMPT="2")
        self.paths = []
        for archive, pin in self.report["archives"].items():
            tag = self.report["tag"]
            target = archive[len(f"sotto-{tag}-"):].split(".")[0]
            path = self.root / f"installation-2-{target}" / "receipt.json"
            path.parent.mkdir()
            path.write_text(json.dumps(dict(tag=tag, archive=archive, target=target,
                                            sha256=pin, version=f"sotto {tag[1:]}")))
            self.paths.append(path)

    def live(self):
        self.env.update(GITHUB_EVENT_NAME="workflow_dispatch", GITHUB_REF="refs/heads/main",
                        RELEASE_TAG=self.report["tag"], RELEASE_SHA="a" * 40, REQUIRE_LATEST="true")
        self.report.update(status="verified", checked_latest=True, sha="a" * 40, images={
            "ghcr.io/getsotto/sotto-server": "sha256:" + "c" * 64,
            "ghcr.io/getsotto/sotto-web": "sha256:" + "d" * 64,
        })

    def run_collector(self, success=False):
        result = subprocess.run(
            [sys.executable, "-B", SCRIPTS / "collect-release-evidence", self.root],
            env={**os.environ, **self.env, "VERIFICATION_REPORT": json.dumps(self.report)},
            text=True, capture_output=True, timeout=10,
        )
        if not success:
            self.assertEqual(result.returncode, 1)
            self.assertEqual(result.stdout, "")
            self.assertNotIn("Traceback", result.stderr)
            return
        self.assertEqual(result.returncode, 0, result.stderr)
        output = json.loads(result.stdout)
        self.assertEqual(output["report"], self.report)
        self.assertEqual(output["attempt"], "2")
        self.assertEqual(output["run_id"], "234")
        self.assertEqual(output["workflow_sha"], "b" * 40)
        self.assertEqual(len(output["installations"]), 5)
        return output

    def test_distinct_live_and_rehearsal_evidence(self):
        self.assertEqual(self.run_collector(True)["kind"], "installer-rehearsal")
        self.live()
        self.assertEqual(self.run_collector(True)["kind"], "published-release")
        self.env["GITHUB_EVENT_NAME"] = "pull_request"
        self.run_collector()

    def test_dispatch_requires_matching_full_verification(self):
        self.live()
        for key, value in (("status", "blocked"), ("sha", "d" * 40), ("checked_latest", False),
                           ("images", {}), ("tag", "v1.0.0")):
            with self.subTest(key=key):
                previous = self.report[key]
                self.report[key] = value
                self.run_collector()
                self.report[key] = previous
        self.env["GITHUB_REF"] = "refs/heads/other"
        self.run_collector()

    def test_missing_and_stale_receipts(self):
        path = self.paths[0]
        path.parent.rename(self.root / path.parent.name.replace("-2-", "-1-"))
        self.run_collector()
        self.env["GITHUB_RUN_ATTEMPT"] = "3"
        self.run_collector()

    def test_changed_or_duplicate_receipt(self):
        path = self.paths[0]
        receipt = json.loads(path.read_text())
        for key in ("target", "archive", "sha256", "tag", "version", "unexpected"):
            with self.subTest(key=key):
                path.write_text(json.dumps({**receipt, key: "wrong"}))
                self.run_collector()
        path.write_bytes(self.paths[1].read_bytes())
        self.run_collector()
