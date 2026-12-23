import copy
import hashlib
import io
import json
from pathlib import Path
import runpy
import subprocess
import sys
import unittest
from contextlib import redirect_stderr, redirect_stdout
from unittest.mock import Mock, patch


SCRIPTS = Path(__file__).resolve().parents[1]
TAG = "v1.2.3"
SHA = "a" * 40
TAG_SHA = "b" * 40
REPO = "getsotto/sotto"
BASES = ("ghcr.io/getsotto/sotto-server", "ghcr.io/getsotto/sotto-web")
PREDICATES = ("https://spdx.dev/Document", "https://slsa.dev/provenance/v1")


class VerifyReleaseTests(unittest.TestCase):
    def setUp(self):
        with patch.object(sys, "path", [str(SCRIPTS), *sys.path]):
            self.verify = runpy.run_path(str(SCRIPTS / "verify-release"))["main"]
        self.namespace = self.verify.__globals__
        self.responses = {}
        self.commands = []
        self.downloads = []
        self.release = {
            "databaseId": 10, "tagName": TAG, "isDraft": False, "isPrerelease": False,
            "assets": [
                {"name": name, "id": str(i), "size": 42}
                for i, name in enumerate(sorted(self.namespace["expected_assets"](TAG)))
            ],
        }
        self.ref = ["gh", "api", f"repos/{REPO}/git/ref/tags/{TAG}"]
        self.reply(self.ref, {"object": {"type": "commit", "sha": SHA}})
        self.view = ["gh", "release", "view", TAG, "--repo", REPO,
                     "--json", "databaseId,tagName,isDraft,isPrerelease,assets"]
        self.reply(self.view, self.release)
        self.indexes = {}
        self.attestations = {}
        self.digests = {}
        for base in BASES:
            index = {"annotations": {"org.opencontainers.image.version": TAG}, "manifests": []}
            for arch, image_digit, attestation_digit in (("amd64", "1", "2"), ("arm64", "3", "4")):
                image_digest = "sha256:" + image_digit * 64
                attestation_digest = "sha256:" + attestation_digit * 64
                index["manifests"].extend([
                    {"digest": image_digest, "platform": {"os": "linux", "architecture": arch}},
                    {"digest": attestation_digest,
                     "platform": {"os": "unknown", "architecture": "unknown"},
                     "annotations": {"vnd.docker.reference.type": "attestation-manifest",
                                     "vnd.docker.reference.digest": image_digest}},
                ])
                command = self.inspect(f"{base}@{attestation_digest}")
                self.attestations[base, arch] = command
                self.reply(command, self.attestation(PREDICATES))
            self.set_index(base, index)
        self.archives = {
            name: hashlib.sha256(name.encode()).hexdigest()
            for name in self.namespace["expected_assets"](TAG)
            if name.endswith((".tar.gz", ".zip"))
        }
        self.asset_check = Mock(return_value=self.archives)
        self.enterContext(patch.dict(self.namespace, {"verify_assets": self.asset_check}))
        self.enterContext(patch.object(subprocess, "run", side_effect=self.run_command))

    def reply(self, command, *documents):
        self.responses[tuple(command)] = [json.dumps(document).encode() for document in documents]

    @staticmethod
    def inspect(reference):
        return ["skopeo", "inspect", "--raw", f"docker://{reference}"]

    @staticmethod
    def attestation(predicates):
        return {"layers": [{"annotations": {"in-toto.io/predicate-type": predicate}}
                           for predicate in predicates]}

    def set_index(self, base, index):
        self.indexes[base] = index
        self.digests[base] = "sha256:" + hashlib.sha256(json.dumps(index).encode()).hexdigest()
        for alias in (TAG, "latest"):
            self.reply(self.inspect(f"{base}:{alias}"), index)

    def cosign(self, base):
        return [
            "cosign", "verify", "--certificate-identity",
            f"https://github.com/{REPO}/.github/workflows/images.yml@refs/tags/{TAG}",
            "--certificate-github-workflow-sha", SHA,
            "--certificate-oidc-issuer", "https://token.actions.githubusercontent.com",
            f"{base}@{self.digests[base]}",
        ]

    def run_command(self, command, *, check=False, **kwargs):
        self.commands.append(command)
        if command[:7] == ["gh", "release", "download", TAG, "--repo", REPO, "--dir"]:
            self.assertTrue(check)
            self.assertEqual(len(command), 8)
            directory = Path(command[7])
            self.assertTrue(directory.is_dir())
            self.downloads.append(directory)
            return subprocess.CompletedProcess(command, 0)
        if command[0] == "cosign":
            self.assertTrue(check)
            self.assertIn(command, [self.cosign(base) for base in BASES])
            if tuple(command) not in self.responses:
                return subprocess.CompletedProcess(command, 0)
        self.assertIn(tuple(command), self.responses)
        replies = self.responses[tuple(command)]
        output = replies.pop(0) if len(replies) > 1 else replies[0]
        if output is None:
            self.assertTrue(check)
            raise subprocess.CalledProcessError(1, command)
        return subprocess.CompletedProcess(command, 0, stdout=output, stderr=b"")

    def invoke(self, *flags, sha=SHA):
        stdout, stderr = io.StringIO(), io.StringIO()
        with (
            patch.object(sys, "argv", ["verify-release", "--tag", TAG, "--sha", sha, *flags]),
            redirect_stdout(stdout),
            redirect_stderr(stderr),
        ):
            status = self.verify()
        return status, json.loads(stdout.getvalue()), stderr.getvalue()

    def assert_blocked(self, *flags, sha=SHA):
        status, result, error = self.invoke(*flags, sha=sha)
        self.assertEqual(status, 1)
        self.assertEqual(result, {"status": "blocked"})
        self.assertIn("Release verification failed", error)

    def assert_verified(self, *flags):
        latest = "--require-latest" in flags
        expected = {
            "status": "verified", "tag": TAG, "sha": SHA, "images": self.digests,
            "checked_latest": latest,
        }
        if "--include-archive-hashes" in flags:
            expected["archives"] = self.archives
        self.assertEqual(self.invoke(*flags), (0, expected, ""))
        directory, = self.downloads
        self.asset_check.assert_called_once_with(directory, TAG, SHA)
        self.assertFalse(directory.exists())
        self.assertEqual([cmd for cmd in self.commands if cmd[0] == "cosign"],
                         [self.cosign(base) for base in BASES])
        for command in self.attestations.values():
            self.assertEqual(self.commands.count(command), 1)
        for base in BASES:
            self.assertEqual(self.commands.count(self.inspect(f"{base}:{TAG}")), 2)
            self.assertEqual(self.commands.count(self.inspect(f"{base}:latest")), int(latest))
        self.assertEqual(self.commands.count(self.view), 2)
        self.assertEqual(self.commands.count(self.ref), 2)

    def test_lightweight_tag(self):
        self.assert_verified()

    def test_includes_archive_hashes_after_complete_verification(self):
        self.assert_verified("--require-latest", "--include-archive-hashes")

    def test_annotated_tag_and_latest(self):
        self.reply(self.ref, {"object": {"type": "tag", "sha": TAG_SHA}})
        peel = ["gh", "api", f"repos/{REPO}/git/tags/{TAG_SHA}"]
        self.reply(peel, {"object": {"type": "commit", "sha": SHA}})
        self.assert_verified("--require-latest")
        self.assertEqual(self.commands.count(peel), 2)

    def test_wrong_sha(self):
        self.assert_blocked(sha=TAG_SHA)
        self.assertEqual(self.commands, [self.ref])

    def test_draft_release(self):
        self.reply(self.view, dict(self.release, isDraft=True))
        self.assert_blocked()
        self.assertEqual(self.commands, [self.ref, self.view])

    def test_malformed_asset_inventory(self):
        assets = self.release["assets"]
        for malformed in (assets[:-1], [*assets, assets[0]], [{}]):
            with self.subTest(assets=malformed):
                self.reply(self.view, dict(self.release, assets=malformed))
                self.assert_blocked()
        self.assertEqual(self.downloads, [])

    def test_requires_both_platforms(self):
        base = BASES[0]
        index = copy.deepcopy(self.indexes[base])
        index["manifests"] = index["manifests"][:2]
        self.set_index(base, index)
        self.assert_blocked()

    def test_requires_sbom_and_provenance_for_each_platform(self):
        for command in self.attestations.values():
            for predicate in PREDICATES:
                with self.subTest(command=command, remaining_predicate=predicate):
                    self.reply(command, self.attestation([predicate]))
                    self.assert_blocked()
                    self.reply(command, self.attestation(PREDICATES))

    def test_version_tag_changes_after_signature_verification(self):
        base = BASES[0]
        self.reply(self.inspect(f"{base}:{TAG}"), self.indexes[base], {})
        self.assert_blocked()
        self.assertIn(self.cosign(base), self.commands)

    def test_git_tag_moves_during_verification(self):
        self.reply(self.ref, {"object": {"type": "commit", "sha": SHA}},
                   {"object": {"type": "commit", "sha": TAG_SHA}})
        self.assert_blocked("--include-archive-hashes")
        self.assertEqual(self.commands[-1], self.ref)

    def test_latest_mismatch_when_required(self):
        self.reply(self.inspect(f"{BASES[0]}:latest"), {})
        self.assert_blocked("--require-latest")
        self.assertEqual(self.commands[-1], self.inspect(f"{BASES[0]}:latest"))

    def test_failed_asset_verification(self):
        self.asset_check.side_effect = ValueError("asset digest mismatch")
        self.assert_blocked("--include-archive-hashes")
        self.assertFalse(any(command[0] == "skopeo" for command in self.commands))
        directory, = self.downloads
        self.assertFalse(directory.exists())

    def test_failed_signature_verification(self):
        command = self.cosign(BASES[0])
        self.responses[tuple(command)] = [None]
        self.assert_blocked()
        self.assertEqual(self.commands[-1], command)


if __name__ == "__main__":
    unittest.main()
