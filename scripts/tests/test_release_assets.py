"""Offline tests for verification of published release artefacts."""

import hashlib
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import call, patch

with patch.object(sys, "path", [str(Path(__file__).resolve().parents[1]), *sys.path]):
    from release_assets import expected_assets, verify_assets


TAG = "v1.2.3"
SHA = "abcdef0123" * 4
SUBJECTS = {
    "sotto-v1.2.3-aarch64-apple-darwin.tar.gz",
    "sotto-v1.2.3-x86_64-apple-darwin.tar.gz",
    "sotto-v1.2.3-aarch64-unknown-linux-gnu.tar.gz",
    "sotto-v1.2.3-x86_64-unknown-linux-gnu.tar.gz",
    "sotto-v1.2.3-x86_64-pc-windows-msvc.zip",
    "sotto-workspace.spdx.json",
    "sotto-access-v1.openapi.yaml",
}
SIGNED = SUBJECTS | {"SHA256SUMS"}
BUNDLES = {name + ".sigstore.json" for name in SIGNED}


class ReleaseAssetsTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.directory = Path(temporary.name)
        self.manifest = self.directory / "SHA256SUMS"
        records = []
        for name in sorted(SUBJECTS):
            data = name.encode()
            (self.directory / name).write_bytes(data)
            records.append(f"{hashlib.sha256(data).hexdigest()}  {name}\n".encode())
        self.records = records
        self.manifest.write_bytes(b"".join(records))
        for name in BUNDLES:
            (self.directory / name).write_bytes(b"mock bundle")
        runner = patch("release_assets.subprocess.run")
        self.addCleanup(runner.stop)
        self.run = runner.start()

    def verify(self):
        return verify_assets(self.directory, TAG, SHA)

    def test_exact_inventory_and_verifier_commands(self):
        self.assertEqual(expected_assets(TAG), SIGNED | BUNDLES)
        self.assertEqual(self.verify(), {
            name: hashlib.sha256(name.encode()).hexdigest()
            for name in SUBJECTS - {"sotto-workspace.spdx.json", "sotto-access-v1.openapi.yaml"}
        })
        workflow = "getsotto/sotto/.github/workflows/release.yml"
        ref = "refs/tags/v1.2.3"
        self.assertEqual(self.run.call_args_list, [
            call(
                ["cosign", "verify-blob", "--bundle", str(self.directory / f"{name}.sigstore.json"),
                 "--certificate-identity", f"https://github.com/{workflow}@{ref}",
                 "--certificate-oidc-issuer", "https://token.actions.githubusercontent.com",
                 "--certificate-github-workflow-sha", SHA, str(self.directory / name)],
                check=True, stdout=subprocess.DEVNULL,
            )
            for name in sorted(SIGNED)
        ] + [
            call(
                ["gh", "attestation", "verify", str(self.directory / name),
                 "--repo", "getsotto/sotto", "--source-digest", SHA,
                 "--source-ref", ref, "--signer-workflow", workflow],
                check=True, stdout=subprocess.DEVNULL,
            )
            for name in sorted(SUBJECTS)
        ])

    def test_rejects_missing_extra_and_non_regular_assets(self):
        asset = self.directory / "SHA256SUMS.sigstore.json"
        extra = self.directory / "extra"
        original = asset.read_bytes()
        asset.unlink()
        with self.assertRaisesRegex(ValueError, "missing"):
            self.verify()
        asset.symlink_to(self.manifest)
        with self.assertRaisesRegex(ValueError, "regular release asset"):
            self.verify()
        asset.unlink()
        asset.mkdir()
        with self.assertRaisesRegex(ValueError, "regular release asset"):
            self.verify()
        asset.rmdir()
        asset.write_bytes(original)
        extra.write_bytes(b"extra")
        with self.assertRaisesRegex(ValueError, "extra"):
            self.verify()
        self.run.assert_not_called()

    def test_rejects_malformed_and_incorrect_checksums(self):
        first, *rest = self.records
        cases = {
            "missing": b"".join(rest),
            "duplicate": b"".join([first, first, *rest]),
            "unknown name": first.replace(b"sotto-", b"other-", 1) + b"".join(rest),
            "uppercase digest": first[:64].upper() + first[64:] + b"".join(rest),
            "incorrect separator": first.replace(b"  ", b" *", 1) + b"".join(rest),
            "missing newline": b"".join(self.records).rstrip(b"\n"),
            "incorrect digest": b"0" * 64 + first[64:] + b"".join(rest),
        }
        for kind, manifest in cases.items():
            with self.subTest(kind=kind):
                self.manifest.write_bytes(manifest)
                with self.assertRaises(ValueError):
                    self.verify()
        self.run.assert_not_called()

    def test_rejects_invalid_tag_and_commit(self):
        with self.assertRaises(ValueError):
            expected_assets("refs/tags/v1.2.3")
        with self.assertRaises(ValueError):
            verify_assets(self.directory, TAG, "abcdef0")
        self.run.assert_not_called()

    def test_propagates_each_verifier_failure(self):
        for verifier, calls in (("cosign", 1), ("gh", 9)):
            with self.subTest(verifier=verifier):
                self.run.reset_mock()
                failure = subprocess.CalledProcessError(1, [verifier])
                self.run.side_effect = [None] * (calls - 1) + [failure]
                with self.assertRaises(subprocess.CalledProcessError) as raised:
                    self.verify()
                self.assertIs(raised.exception, failure)
                self.assertEqual(self.run.call_count, calls)
