"""Offline tests for the publication gate's live-evidence orchestration."""

from contextlib import redirect_stderr, redirect_stdout
from copy import deepcopy
from datetime import datetime, timedelta, timezone
from io import StringIO
from pathlib import Path
import json
import runpy
import subprocess as real_subprocess
import sys
import unittest
from types import SimpleNamespace
from unittest.mock import patch


ROOT = Path(__file__).resolve().parents[2]
SCRIPTS = ROOT / "scripts"
TESTS = Path(__file__).resolve().parent
PUBLICATION_SCRIPT = SCRIPTS / "check-publication"

# The publication script imports release_runs by name, while the shared
# acceptance fixture lives beside this test. Keep both import paths temporary.
with patch.object(sys, "path", [str(SCRIPTS), str(TESTS), *sys.path]):
    from test_release_assurance import EXPECTED_SHA, make_evidence, timestamp

    PUBLICATION = runpy.run_path(str(PUBLICATION_SCRIPT))


ACTOR_LOGIN = "release-admin"
ACTOR_ID = 2468
CONTEXT = "sotto/release-clearance"
NO_ERROR = object()


class ReleasePublicationTests(unittest.TestCase):
    def run_publication(
        self,
        *,
        evidence=None,
        sha=EXPECTED_SHA,
        head=None,
        event="workflow_dispatch",
        ref="refs/heads/main",
        statuses=None,
        permission=None,
        snapshot=None,
        comparison_sha=None,
        tag_target_sha=None,
        api_error=NO_ERROR,
        api_error_on=None,
    ):
        now = datetime.now(timezone.utc).replace(microsecond=0)
        evidence = deepcopy(evidence if evidence is not None else make_evidence(now))
        head = sha if head is None else head
        comparison_sha = sha if comparison_sha is None else comparison_sha
        if statuses is None:
            statuses = [
                {
                    "context": CONTEXT,
                    "state": "success",
                    "description": f"clear {sha}",
                    "creator": {
                        "type": "User",
                        "login": ACTOR_LOGIN,
                        "id": ACTOR_ID,
                    },
                    "created_at": evidence["holds"]["checked_at"],
                }
            ]
        if permission is None:
            permission = {
                "permission": "admin",
                "user": {"id": ACTOR_ID},
            }

        calls = []

        def get(relative):
            calls.append(relative)
            if api_error is not NO_ERROR and (
                api_error_on is None or api_error_on in relative
            ):
                raise OSError(api_error)
            if relative.startswith("compare/"):
                return {"merge_base_commit": {"sha": comparison_sha}}
            if relative.startswith("git/ref/"):
                return {
                    "object": {
                        "type": "commit",
                        "sha": tag_target_sha if tag_target_sha is not None else sha,
                    }
                }
            if "/statuses?" in relative:
                return statuses
            if relative.endswith("/permission"):
                return permission
            raise AssertionError(f"unexpected fake API request: {relative}")

        def collect_runs(_fetch, requested_sha, _manifest):
            self.assertEqual(requested_sha, sha)
            return deepcopy(evidence["runs"])

        def check_output(args, *, text):
            self.assertEqual(args, ["git", "rev-parse", "HEAD"])
            self.assertTrue(text)
            return f"{head}\n"

        class FrozenDateTime:
            @classmethod
            def now(cls, tz=None):
                self.assertEqual(tz, timezone.utc)
                return now

        env = {
            "RELEASE_ADMINS": json.dumps(snapshot or {
                "after": "2020-01-01T00:00:00Z", "ids": [ACTOR_ID],
            }),
            "GITHUB_SHA": sha,
            "GITHUB_REPOSITORY": "getsotto/sotto",
            "GITHUB_EVENT_NAME": event,
            "GITHUB_REF": ref,
        }
        subprocess_stub = SimpleNamespace(
            check_output=check_output,
            SubprocessError=real_subprocess.SubprocessError,
        )
        main = PUBLICATION["main"]
        stdout, stderr = StringIO(), StringIO()
        with patch.dict(
            main.__globals__,
            {
                "os": SimpleNamespace(environ=env),
                "subprocess": subprocess_stub,
                "datetime": FrozenDateTime,
                "get": get,
                "collect_runs": collect_runs,
            },
        ):
            with redirect_stdout(stdout), redirect_stderr(stderr):
                result = main()
        return result, stdout.getvalue(), stderr.getvalue(), calls

    def assert_blocked(self, result):
        self.assertNotEqual(result[0], 0, result[1])
        self.assertEqual(result[1], "")
        self.assertIn("Publication blocked at", result[2])

    def test_publication_passes_with_shared_release_assurance_evidence(self):
        evidence = make_evidence(datetime.now(timezone.utc).replace(microsecond=0))

        result = self.run_publication(evidence=evidence)

        self.assertEqual(result[0], 0, result[2])
        self.assertEqual(result[1], f"Publication checks passed for {EXPECTED_SHA}\n")
        self.assertEqual(result[2], "")
        self.assertTrue(any("/statuses?" in call for call in result[3]))
        self.assertTrue(any(call.endswith("/permission") for call in result[3]))

    def test_missing_expired_future_and_malformed_clearance_evidence_blocks(self):
        now = datetime.now(timezone.utc).replace(microsecond=0)
        evidence = make_evidence(now)
        valid_status = {
            "context": CONTEXT,
            "state": "success",
            "description": f"clear {EXPECTED_SHA}",
            "creator": {"type": "User", "login": ACTOR_LOGIN, "id": ACTOR_ID},
            "created_at": evidence["holds"]["checked_at"],
        }
        cases = (
            ("missing", [], "administrator clearance"),
            (
                "expired",
                [{**valid_status, "created_at": timestamp(now - timedelta(minutes=16))}],
                "stale_holds",
            ),
            (
                "future",
                [{**valid_status, "created_at": timestamp(now + timedelta(minutes=1))}],
                "future_timestamp",
            ),
            (
                "malformed timestamp",
                [{**valid_status, "created_at": "not-a-GitHub-timestamp"}],
                "invalid_timestamp",
            ),
            ("malformed response", {"private": "do not print"}, "administrator clearance"),
        )
        for name, statuses, reason in cases:
            with self.subTest(case=name):
                result = self.run_publication(evidence=evidence, statuses=statuses)
                self.assert_blocked(result)
                self.assertIn(reason, result[2])

    def test_snapshot_only_includes_human_admins(self):
        rows = [
            {"id": 1, "type": "User", "permissions": {"admin": True}},
            {"id": 2, "type": "Bot", "permissions": {"admin": True}},
            {"id": 3, "type": "User", "permissions": {"admin": False}},
        ]
        self.assertEqual(PUBLICATION["snapshot"](lambda _: rows)["ids"], [1])
        with self.assertRaises(ValueError):
            PUBLICATION["snapshot"](lambda _: rows[1:])

    def test_status_must_follow_admin_snapshot_and_come_from_a_listed_admin(self):
        for snapshot in (
            {"after": "2020-01-01T00:00:00Z", "ids": [ACTOR_ID + 1]},
            {"after": "2099-01-01T00:00:00Z", "ids": [ACTOR_ID]},
        ):
            self.assert_blocked(self.run_publication(snapshot=snapshot))

    def test_wrong_checkout_or_workflow_sha_blocks(self):
        checkout_mismatch = self.run_publication(head="b" * 40)
        self.assert_blocked(checkout_mismatch)
        self.assertIn("checkout", checkout_mismatch[2])

        evidence = make_evidence(datetime.now(timezone.utc).replace(microsecond=0))
        evidence["runs"][0]["tested_sha"] = "b" * 40
        wrong_run_sha = self.run_publication(evidence=evidence)
        self.assert_blocked(wrong_run_sha)
        self.assertIn("sha_mismatch", wrong_run_sha[2])

    def test_newer_hold_supersedes_an_older_success(self):
        evidence = make_evidence(datetime.now(timezone.utc).replace(microsecond=0))
        success = {
            "context": CONTEXT,
            "state": "success",
            "description": f"clear {EXPECTED_SHA}",
            "creator": {"type": "User", "login": ACTOR_LOGIN, "id": ACTOR_ID},
            "created_at": evidence["holds"]["checked_at"],
        }
        hold = {
            **success,
            "state": "failure",
            "description": "publication held",
        }

        result = self.run_publication(evidence=evidence, statuses=[hold, success])

        self.assert_blocked(result)
        self.assertIn("administrator clearance", result[2])

    def test_clearance_actor_must_be_an_admin_with_the_same_user_id(self):
        evidence = make_evidence(datetime.now(timezone.utc).replace(microsecond=0))
        cases = (
            ("insufficient permission", {"permission": "write", "user": {"id": ACTOR_ID}}),
            ("different account id", {"permission": "admin", "user": {"id": ACTOR_ID + 1}}),
        )
        for name, permission in cases:
            with self.subTest(case=name):
                result = self.run_publication(evidence=evidence, permission=permission)
                self.assert_blocked(result)
                self.assertIn("administrator clearance", result[2])

    def test_changed_release_refs_or_main_comparison_block(self):
        evidence = make_evidence(datetime.now(timezone.utc).replace(microsecond=0))
        cases = (
            {
                "event": "workflow_dispatch",
                "ref": "refs/heads/release-candidate",
            },
            {
                "event": "workflow_dispatch",
                "ref": "refs/heads/main",
                "comparison_sha": "b" * 40,
            },
            {
                "event": "push",
                "ref": "refs/tags/v1.2.3",
                "tag_target_sha": "b" * 40,
            },
        )
        for options in cases:
            with self.subTest(ref=options["ref"], comparison=options.get("comparison_sha")):
                result = self.run_publication(evidence=evidence, **options)
                self.assert_blocked(result)
                self.assertIn("release ref", result[2])

    def test_api_failure_blocks_publication(self):
        evidence = make_evidence(datetime.now(timezone.utc).replace(microsecond=0))

        result = self.run_publication(
            evidence=evidence,
            api_error="GitHub API unavailable",
            api_error_on="compare/",
        )

        self.assert_blocked(result)
        self.assertIn("release ref", result[2])

    def test_secret_from_api_error_is_never_echoed(self):
        secret = "PRIVATE_API_TOKEN_SENTINEL"
        evidence = make_evidence(datetime.now(timezone.utc).replace(microsecond=0))

        result = self.run_publication(
            evidence=evidence,
            api_error=f"request failed with {secret}",
            api_error_on="/statuses?",
        )

        self.assert_blocked(result)
        self.assertNotIn(secret, result[1] + result[2])


if __name__ == "__main__":
    unittest.main()
