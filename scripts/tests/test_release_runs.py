import importlib.util
import json
from pathlib import Path
import runpy
import unittest
from urllib.parse import parse_qs, urlsplit
from datetime import datetime, timezone


ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location("release_runs", ROOT / "scripts/release_runs.py")
MODULE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MODULE)
SHA = "a" * 40
CREATED = "2026-12-13T10:00:00Z"
FINISHED = "2026-12-13T11:00:00Z"
LAST = "2026-12-13T12:00:00Z"


class ReleaseRunsTests(unittest.TestCase):
    def setUp(self):
        self.raw_manifest = (ROOT / ".ci/assurance-checks.json").read_bytes()
        self.manifest = json.loads(self.raw_manifest)
        self.runs = {}
        self.current = {}
        self.jobs = {}
        for run_id, (group, config) in enumerate(self.manifest["groups"].items(), 1):
            workflow = config["workflow"]
            run = dict(id=run_id, run_attempt=2, path=workflow, head_branch="main",
                       head_sha=SHA, event="schedule" if group == "codec-nightly" else "push",
                       status="completed", conclusion="success", created_at=CREATED)
            basename = Path(workflow).name
            self.runs.setdefault(basename, []).append(run)
            self.current[run_id] = dict(run)
            self.jobs[run_id] = [
                dict(id=index, name=name, status="completed", conclusion="success",
                     run_id=run_id, run_attempt=2, head_sha=SHA,
                     completed_at=FINISHED if index == 1 else LAST)
                for index, name in enumerate([config["completion"], *config["required_jobs"]], 1)
            ]

    def get(self, relative):
        url = urlsplit(relative)
        parts = url.path.split("/")
        if parts[1] == "runs" and len(parts) == 3:
            return self.current[int(parts[2])]
        query = parse_qs(url.query)
        self.assertEqual(query["per_page"], ["100"])
        page = int(query["page"][0])
        if parts[1] == "workflows":
            self.assertEqual(query["branch"], ["main"])
            self.assertEqual(query["head_sha"], [SHA])
            key, rows = "workflow_runs", self.runs[parts[2]]
        else:
            self.assertEqual(parts[3:], ["attempts", "2", "jobs"])
            key, rows = "jobs", self.jobs[int(parts[2])]
        # Use short pages to exercise pagination without bloating the fixtures.
        return {"total_count": len(rows), key: rows[page - 1:page]}

    def collect(self):
        return MODULE.collect_runs(self.get, SHA, self.manifest)

    def test_paginated_evidence_passes_the_release_checker(self):
        from hashlib import sha256

        # A newer event of the wrong kind must not affect either codec profile.
        codec = self.runs["core-fuzz.yml"]
        codec.insert(0, dict(codec[0], id=88, event="pull_request", created_at=LAST))
        codec.append(dict(codec[-1], id=89, event="schedule",
                          created_at="2026-12-12T10:00:00Z"))
        codec[2]["event"] = "workflow_dispatch"
        self.current[5]["event"] = "workflow_dispatch"
        runs = self.collect()
        self.assertEqual([entry["run"]["id"] for entry in runs], [1, 2, 3, 4, 5])
        self.assertTrue(all(entry["completed_at"] == LAST for entry in runs))
        evaluate = runpy.run_path(str(ROOT / "scripts/check-release-assurance"))["evaluate"]
        evidence = {
            "version": 1,
            "manifest_sha256": sha256(self.raw_manifest).hexdigest(),
            "runs": runs,
            "holds": {"checked_at": LAST, "unresolved_critical": 0},
        }
        self.assertEqual(evaluate(evidence, SHA, datetime(2026, 12, 13, 12, tzinfo=timezone.utc)),
                         {"status": "passed", "commit": SHA})

    def test_newer_unsuccessful_run_blocks_older_success(self):
        runs = self.runs["ci.yml"]
        for status, conclusion in (("completed", "failure"), ("queued", None)):
            with self.subTest(status=status):
                runs[:] = [runs[0], dict(runs[0], id=42, created_at=FINISHED,
                                         status=status, conclusion=conclusion)]
                with self.assertRaisesRegex(ValueError, "latest eligible run"):
                    self.collect()

    def test_rejects_mismatched_job_identity(self):
        job = self.jobs[1][-1]
        for field, invalid in (("head_sha", "b" * 40), ("run_id", 9), ("run_attempt", 1)):
            with self.subTest(field=field):
                original = job[field]
                job[field] = invalid
                with self.assertRaisesRegex(ValueError, "job identity mismatch"):
                    self.collect()
                job[field] = original

    def test_rejects_rerun_started_during_collection(self):
        self.current[1]["run_attempt"] += 1
        with self.assertRaisesRegex(ValueError, "current run identity changed"):
            self.collect()

    def test_new_dispatch_during_collection_supersedes_the_nightly(self):
        def fetch(relative):
            if relative == "actions/runs/5":
                rows = self.runs["core-fuzz.yml"]
                rows.append(dict(rows[-1], id=99, event="workflow_dispatch",
                                 created_at=LAST, status="queued", conclusion=None))
            return self.get(relative)

        with self.assertRaisesRegex(ValueError, "latest eligible run"):
            MODULE.collect_runs(fetch, SHA, self.manifest)

    def test_rejects_missing_required_job(self):
        self.jobs[1].pop()
        with self.assertRaisesRegex(ValueError, "missing required jobs"):
            self.collect()


if __name__ == "__main__":
    unittest.main()
