"""Offline acceptance tests for the local release assurance verdict."""

from copy import deepcopy
from datetime import datetime, timedelta, timezone
import hashlib
import json
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[2]
MANIFEST_PATH = ROOT / ".ci" / "assurance-checks.json"
RELEASE_SCRIPT = ROOT / "scripts" / "check-release-assurance"
MANIFEST = json.loads(MANIFEST_PATH.read_text(encoding="utf-8"))
ASSURANCE = runpy.run_path(str(ROOT / "scripts" / "check-assurance"))
RELEASE = runpy.run_path(str(RELEASE_SCRIPT))
EXPECTED_SHA = "a" * 40
UTC = timezone.utc
NO_EVIDENCE = object()


def timestamp(value):
    return value.astimezone(UTC).strftime("%Y-%m-%dT%H:%M:%SZ")


def make_evidence(now=None):
    now = (now or datetime.now(UTC)).astimezone(UTC).replace(microsecond=0)
    runs = []
    for index, (group, config) in enumerate(MANIFEST["groups"].items()):
        jobs = [
            {"name": name, "conclusion": "success"}
            for name in config["required_jobs"]
        ]
        jobs.extend(
            {"name": name, "conclusion": "skipped"}
            for name in config.get("ignored_jobs", [])
        )
        jobs.append({"name": config["completion"], "conclusion": "success"})
        runs.append(
            {
                "group": group,
                "run": {
                    "id": 1000 + index,
                    "run_attempt": 1,
                    "head_sha": EXPECTED_SHA,
                    "workflow_path": config["workflow"],
                    "status": "completed",
                    "conclusion": "success",
                },
                "tested_sha": EXPECTED_SHA,
                "completed_at": timestamp(now - timedelta(minutes=1)),
                "jobs": jobs,
            }
        )
    return {
        "version": 1,
        "manifest_sha256": hashlib.sha256(MANIFEST_PATH.read_bytes()).hexdigest(),
        "runs": runs,
        "holds": {
            "checked_at": timestamp(now),
            "unresolved_critical": 0,
        },
    }


def run_for(evidence, group):
    return next(entry for entry in evidence["runs"] if entry["group"] == group)


class ReleaseAssuranceCliTests(unittest.TestCase):
    def run_cli(self, evidence=NO_EVIDENCE, raw=None):
        with tempfile.TemporaryDirectory() as directory:
            evidence_path = Path(directory) / "evidence.json"
            if evidence is not NO_EVIDENCE or raw is not None:
                content = raw if raw is not None else json.dumps(evidence)
                evidence_path.write_bytes(
                    content.encode("utf-8") if isinstance(content, str) else content
                )
            return subprocess.run(
                [
                    sys.executable,
                    "-B",
                    str(RELEASE_SCRIPT),
                    "--expected-sha",
                    EXPECTED_SHA,
                    "--evidence",
                    str(evidence_path),
                ],
                cwd=ROOT,
                capture_output=True,
                text=True,
                timeout=15,
            )

    def assert_blocked(self, evidence=NO_EVIDENCE, raw=None):
        result = self.run_cli(evidence, raw)
        self.assertNotEqual(result.returncode, 0, result.stdout)
        try:
            verdict = json.loads(result.stdout)
        except ValueError:
            self.fail(f"blocked verdict was not JSON: {result.stdout!r}")
        self.assertEqual(verdict.get("status"), "blocked")
        self.assertEqual(set(verdict), {"status", "reason"})
        self.assertIsInstance(verdict["reason"], str)
        self.assertTrue(verdict["reason"])

    def test_manifest_groups_and_required_leaves_pass_offline(self):
        self.assertTrue({"codec", "codec-nightly"} <= set(MANIFEST["groups"]))
        now = datetime.now(UTC).replace(microsecond=0)
        evidence = make_evidence(now)

        for entry in evidence["runs"]:
            with self.subTest(group=entry["group"]):
                verdict = ASSURANCE["validate_run"](
                    MANIFEST,
                    entry["group"],
                    entry["run"],
                    entry["jobs"],
                    expected_sha=EXPECTED_SHA,
                    tested_sha=entry["tested_sha"],
                )
                self.assertEqual(verdict["status"], "passed")

        self.assertEqual(
            RELEASE["evaluate"](evidence, EXPECTED_SHA, now),
            {"status": "passed", "commit": EXPECTED_SHA},
        )
        result = self.run_cli(evidence)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(
            json.loads(result.stdout),
            {"status": "passed", "commit": EXPECTED_SHA},
        )

    def test_group_set_rejects_missing_and_duplicate_groups(self):
        evidence = make_evidence()
        evidence["runs"].pop()
        self.assert_blocked(evidence)

        evidence = make_evidence()
        first, second = evidence["runs"][:2]
        second["group"] = first["group"]
        self.assert_blocked(evidence)

    def test_run_ids_and_attempts_must_be_unique_positive_integers(self):
        evidence = make_evidence()
        evidence["runs"][1]["run"]["id"] = evidence["runs"][0]["run"]["id"]
        self.assert_blocked(evidence)

        for field, value in (
            ("id", 0),
            ("id", True),
            ("run_attempt", 0),
            ("run_attempt", True),
        ):
            with self.subTest(field=field, value=value):
                evidence = make_evidence()
                run_for(evidence, "ci")["run"][field] = value
                self.assert_blocked(evidence)

    def test_run_must_be_completed_successfully_and_match_both_shas(self):
        for field, value in (("status", "queued"), ("conclusion", "failure")):
            with self.subTest(field=field):
                evidence = make_evidence()
                run_for(evidence, "ci")["run"][field] = value
                self.assert_blocked(evidence)

        for field in ("head_sha", "tested_sha"):
            with self.subTest(field=field):
                evidence = make_evidence()
                entry = run_for(evidence, "ci")
                target = entry["run"] if field == "head_sha" else entry
                target[field] = "b" * 40
                self.assert_blocked(evidence)

    def test_required_jobs_must_succeed_and_ignored_jobs_must_be_skipped(self):
        required = MANIFEST["groups"]["ci"]["required_jobs"][0]
        for conclusion in ("skipped", "neutral", "failure", "cancelled", "timed_out"):
            with self.subTest(conclusion=conclusion):
                evidence = make_evidence()
                ci = run_for(evidence, "ci")
                job = next(job for job in ci["jobs"] if job["name"] == required)
                job["conclusion"] = conclusion
                self.assert_blocked(evidence)

        evidence = make_evidence()
        ignored = MANIFEST["groups"]["codec"]["ignored_jobs"][0]
        codec = next(entry for entry in evidence["runs"] if entry["group"] == "codec")
        next(job for job in codec["jobs"] if job["name"] == ignored)["conclusion"] = "success"
        self.assert_blocked(evidence)

    def test_inactive_jobs_may_be_omitted_but_never_duplicated(self):
        evidence = make_evidence()
        codec = run_for(evidence, "codec")
        inactive = MANIFEST["groups"]["codec"]["ignored_jobs"]
        skipped = next(job for job in codec["jobs"] if job["name"] in inactive)
        codec["jobs"].append(deepcopy(skipped))
        self.assert_blocked(evidence)

        codec["jobs"] = [job for job in codec["jobs"] if job["name"] not in inactive]
        result = self.run_cli(evidence)
        self.assertEqual(result.returncode, 0, result.stdout)

    def test_exactly_one_successful_completion_job_is_required(self):
        completion = MANIFEST["groups"]["ci"]["completion"]
        for change in ("missing", "duplicate", "failed"):
            with self.subTest(change=change):
                evidence = make_evidence()
                jobs = run_for(evidence, "ci")["jobs"]
                index = next(i for i, job in enumerate(jobs) if job["name"] == completion)
                if change == "missing":
                    jobs.pop(index)
                elif change == "duplicate":
                    jobs.append(deepcopy(jobs[index]))
                else:
                    jobs[index]["conclusion"] = "failure"
                self.assert_blocked(evidence)

    def test_holds_and_run_timestamps_must_be_fresh_and_not_future(self):
        now = datetime.now(UTC).replace(microsecond=0)
        evidence = make_evidence(now)
        evidence["holds"]["unresolved_critical"] = 1
        self.assert_blocked(evidence)

        for field, value in (
            ("checked_at", timestamp(now - timedelta(minutes=16))),
            ("checked_at", timestamp(now + timedelta(minutes=5))),
            ("unresolved_critical", True),
        ):
            with self.subTest(field=field, value=value):
                evidence = make_evidence(now)
                evidence["holds"][field] = value
                self.assert_blocked(evidence)

        for completed_at in (
            timestamp(now - timedelta(hours=24, seconds=1)),
            timestamp(now + timedelta(hours=1)),
        ):
            with self.subTest(completed_at=completed_at):
                evidence = make_evidence(now)
                run_for(evidence, "ci")["completed_at"] = completed_at
                self.assert_blocked(evidence)

    def test_manifest_digest_and_workflow_path_must_match(self):
        evidence = make_evidence()
        evidence["manifest_sha256"] = "0" * 64
        self.assert_blocked(evidence)

        evidence = make_evidence()
        entry = run_for(evidence, "ci")
        entry["run"]["workflow_path"] += ".unexpected"
        self.assert_blocked(evidence)

    def test_strict_shape_duplicate_keys_and_invalid_constants_are_rejected(self):
        evidence = make_evidence()
        evidence["unexpected"] = "private"
        self.assert_blocked(evidence)

        evidence = make_evidence()
        raw = json.dumps(evidence).replace('"version": 1,', '"version": 1, "version": 1,', 1)
        self.assert_blocked(raw=raw)

        evidence = make_evidence()
        raw = json.dumps(evidence).replace('"unresolved_critical": 0', '"unresolved_critical": NaN', 1)
        self.assert_blocked(raw=raw)

    def test_missing_and_malformed_private_evidence_return_only_public_verdict(self):
        missing = self.run_cli()
        self.assertNotEqual(missing.returncode, 0)
        missing_verdict = json.loads(missing.stdout)
        self.assertEqual(missing_verdict["status"], "blocked")

        secret = "PRIVATE_EVIDENCE_SENTINEL"
        malformed = self.run_cli(raw='{"private":"' + secret + '",')
        self.assertNotEqual(malformed.returncode, 0)
        malformed_verdict = json.loads(malformed.stdout)
        self.assertEqual(malformed_verdict["status"], "blocked")
        self.assertEqual(set(malformed_verdict), {"status", "reason"})
        self.assertNotEqual(malformed_verdict["reason"], missing_verdict["reason"])
        self.assertNotIn(secret, malformed.stdout + malformed.stderr)


if __name__ == "__main__":
    unittest.main()
