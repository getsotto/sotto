"""A matching digest must not let an empty assurance policy approve a release."""

from datetime import datetime, timezone
from hashlib import sha256
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest


class ReleaseManifestTests(unittest.TestCase):
    def test_empty_or_unsupported_policy_blocks_even_with_matching_digest(self):
        source = Path(__file__).resolve().parents[2]
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "scripts").mkdir()
            (root / ".ci").mkdir()
            for script in ("check-assurance", "check-release-assurance"):
                shutil.copyfile(source / "scripts" / script, root / "scripts" / script)
            evidence = root / "evidence.json"
            for version in (1, 2):
                with self.subTest(version=version):
                    raw = json.dumps({"schema_version": version, "groups": {}}).encode()
                    (root / ".ci/assurance-checks.json").write_bytes(raw)
                    evidence.write_text(json.dumps({
                        "version": 1,
                        "manifest_sha256": sha256(raw).hexdigest(),
                        "runs": [],
                        "holds": {
                            "checked_at": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
                            "unresolved_critical": 0,
                        },
                    }), encoding="utf-8")
                    result = subprocess.run(
                        [sys.executable, root / "scripts/check-release-assurance",
                         "--expected-sha", "a" * 40, "--evidence", evidence],
                        capture_output=True, text=True, timeout=10,
                    )
                    self.assertEqual(result.returncode, 1, result)
                    self.assertEqual(json.loads(result.stdout), {
                        "status": "blocked", "reason": "invalid_local_config"
                    })
