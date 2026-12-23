"""Rehearse published release verification and installation entirely offline."""

import hashlib
import io
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest
import zipfile


SCRIPTS = Path(__file__).resolve().parents[1]
CLIENT = Path(__file__).with_name("fixtures") / "release/client.py"
TAG = "v1.2.3"
SHA = "a" * 40
REPO = "getsotto/sotto"
REF = f"refs/tags/{TAG}"
ISSUER = "https://token.actions.githubusercontent.com"
WORKFLOW = f"{REPO}/.github/workflows/release.yml"
TARGET = "x86_64-unknown-linux-gnu"
ARCHIVE = f"sotto-{TAG}-{TARGET}.tar.gz"
BASES = [f"ghcr.io/{REPO.split('/')[0]}/sotto-{name}" for name in ("server", "web")]


def digest(data):
    return hashlib.sha256(data).hexdigest()


class ReleaseRehearsalTests(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory())).resolve()
        self.assets = self.root / "assets"
        bin_dir = self.root / "bin"
        self.assets.mkdir()
        bin_dir.mkdir()
        self.env = {
            "PATH": str(bin_dir), "HOME": str(self.root), "TMPDIR": str(self.root),
            "REHEARSAL": str(self.root), "LC_ALL": "C", "PYTHONDONTWRITEBYTECODE": "1",
        }
        for name in ("gh", "cosign", "skopeo", "curl", "uname"):
            stub = bin_dir / name
            stub.write_bytes(f"#!{sys.executable}\n".encode() + CLIENT.read_bytes())
            stub.chmod(0o755)

        self.replies = {}
        self.archives = self.make_assets()
        self.reply(["gh", "api", f"repos/{REPO}/git/ref/tags/{TAG}"],
                   {"object": {"type": "commit", "sha": SHA}})
        assets = [{"name": path.name, "id": index, "size": path.stat().st_size}
                  for index, path in enumerate(sorted(self.assets.iterdir()), 1)]
        self.assertEqual(len(assets), 16)
        self.reply(["gh", "release", "view", TAG, "--repo", REPO, "--json",
                    "databaseId,tagName,isDraft,isPrerelease,assets"],
                   {"databaseId": 42, "tagName": TAG, "isDraft": False,
                    "isPrerelease": False, "assets": assets})
        self.images = {base: self.make_index(base) for base in BASES}

    def reply(self, command, document):
        raw = json.dumps(document)
        self.replies[json.dumps(command)] = raw
        return digest(raw.encode())

    def make_assets(self):
        binary = b'#!/bin/sh\n[ "$#" -eq 1 ] && [ "$1" = --version ] || exit 2\nprintf "sotto 1.2.3\\n"\n'
        archives = {}
        for target in (TARGET, "aarch64-unknown-linux-gnu", "x86_64-apple-darwin",
                       "aarch64-apple-darwin"):
            stem = f"sotto-{TAG}-{target}"
            path = self.assets / f"{stem}.tar.gz"
            with tarfile.open(path, "w:gz") as archive:
                member = tarfile.TarInfo(f"{stem}/sotto")
                member.mode = 0o755
                member.size = len(binary)
                archive.addfile(member, io.BytesIO(binary))
            archives[path.name] = digest(path.read_bytes())
        stem = f"sotto-{TAG}-x86_64-pc-windows-msvc"
        path = self.assets / f"{stem}.zip"
        with zipfile.ZipFile(path, "w") as archive:
            archive.writestr(f"{stem}/sotto.exe", b"synthetic Windows executable")
        archives[path.name] = digest(path.read_bytes())
        digests = dict(archives)
        for name, contents in {
            "sotto-workspace.spdx.json": '{"spdxVersion":"SPDX-2.3"}\n',
            "sotto-access-v1.openapi.yaml": "openapi: 3.1.0\n",
        }.items():
            (self.assets / name).write_text(contents)
            digests[name] = digest(contents.encode())
        (self.assets / "SHA256SUMS").write_text(
            "".join(f"{value}  {name}\n" for name, value in sorted(digests.items()))
        )
        for name in (*digests, "SHA256SUMS"):
            bundle = name + ".sigstore.json"
            (self.assets / bundle).write_text(json.dumps({"fixtureDigest": digest(
                (self.assets / name).read_bytes()
            )}))
            command = ["cosign", "verify-blob", "--bundle", bundle,
                       "--certificate-identity", f"https://github.com/{WORKFLOW}@{REF}",
                       "--certificate-oidc-issuer", ISSUER]
            self.reply([*command, "--certificate-github-workflow-sha", SHA, name], [])
            if name == ARCHIVE:
                self.reply([*command, name], [])
        for name in digests:
            self.reply(self.attestation(name), {"verificationResult": {"sourceDigest": SHA}})
        return archives

    @staticmethod
    def attestation(name):
        return ["gh", "attestation", "verify", name, "--repo", REPO, "--source-digest", SHA,
                "--source-ref", REF, "--signer-workflow", WORKFLOW]

    @staticmethod
    def inspect(reference):
        return ["skopeo", "inspect", "--raw", f"docker://{reference}"]

    @staticmethod
    def image_signature(base, pin):
        return ["cosign", "verify", "--certificate-identity",
                f"https://github.com/{REPO}/.github/workflows/images.yml@{REF}",
                "--certificate-github-workflow-sha", SHA,
                "--certificate-oidc-issuer", ISSUER, f"{base}@{pin}"]

    def make_index(self, base):
        manifests = []
        for arch in ("amd64", "arm64"):
            image = "sha256:" + digest(f"{base}/{arch}".encode())
            evidence = {"layers": [
                {"annotations": {"in-toto.io/predicate-type": predicate}}
                for predicate in ("https://spdx.dev/Document", "https://slsa.dev/provenance/v1")
            ]}
            evidence["annotations"] = {"fixture.architecture": arch}
            attestation = "sha256:" + digest(json.dumps(evidence).encode())
            self.reply(self.inspect(f"{base}@{attestation}"), evidence)
            manifests.extend([
                {"digest": image, "platform": {"os": "linux", "architecture": arch}},
                {"digest": attestation, "platform": {"os": "unknown", "architecture": "unknown"},
                 "annotations": {"vnd.docker.reference.type": "attestation-manifest",
                                 "vnd.docker.reference.digest": image}},
            ])
        index = {"schemaVersion": 2, "annotations": {"org.opencontainers.image.version": TAG},
                 "manifests": manifests}
        pin = "sha256:" + self.reply(self.inspect(f"{base}:{TAG}"), index)
        self.reply(self.inspect(f"{base}:latest"), index)
        self.reply(self.image_signature(base, pin), [])
        return pin

    def run_script(self, script, *args, **extra_env):
        (self.root / "replies.json").write_text(json.dumps(self.replies))
        result = subprocess.run(
            [sys.executable, SCRIPTS / script, *args], cwd=self.root,
            env=self.env | extra_env, capture_output=True, text=True, timeout=30,
        )
        unexpected = self.root / "unexpected"
        if unexpected.exists():
            self.fail(f"Unexpected offline command: {unexpected.read_text()}")
        return result

    def verify(self):
        return self.run_script("verify-release", "--tag", TAG, "--sha", SHA,
                               "--include-archive-hashes", "--require-latest")

    def assert_blocked(self, step):
        result = self.verify()
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertEqual(json.loads(result.stdout), {"status": "blocked"})
        self.assertEqual(result.stderr, f"Release verification failed at {step}\n")

    def test_verified_report_drives_native_installation(self):
        result = self.verify()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stderr, "")
        report = json.loads(result.stdout)
        self.assertEqual(report, {
            "status": "verified", "tag": TAG, "sha": SHA, "checked_latest": True,
            "archives": self.archives, "images": self.images,
        })

        for name in ("sh", "grep", "mktemp", "rm", "tar", "gzip", "mkdir", "install",
                     "sha256sum", "shasum"):
            executable = shutil.which(name, path=os.defpath)
            if executable:
                (self.root / "bin" / name).symlink_to(executable)
        self.replies[json.dumps(["uname", "-s"])] = "Linux\n"
        self.replies[json.dumps(["uname", "-m"])] = "x86_64\n"
        result = self.run_script("check-release-install", TARGET, SOTTO_VERSION=report["tag"],
                                 ARCHIVE_HASHES=json.dumps(report["archives"]))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout, f"Verified installation of {ARCHIVE} ({self.archives[ARCHIVE]})\n")
        self.assertIn("signature verified (Sigstore)", result.stderr)

    def test_tampered_archive(self):
        path = self.assets / ARCHIVE
        contents = path.read_bytes()
        path.write_bytes(bytes([contents[0] ^ 1]) + contents[1:])
        self.assert_blocked("release download, checksums and signatures")

    def test_failed_attestation(self):
        self.replies[json.dumps(self.attestation(ARCHIVE))] = None
        self.assert_blocked("release download, checksums and signatures")

    def test_failed_image_signature(self):
        base = BASES[0]
        self.replies[json.dumps(self.image_signature(base, self.images[base]))] = None
        self.assert_blocked("sotto-server signature and platform evidence")

    def test_moved_latest_alias(self):
        self.replies[json.dumps(self.inspect(f"{BASES[0]}:latest"))] = (
            self.replies[json.dumps(self.inspect(f"{BASES[1]}:{TAG}"))]
        )
        self.assert_blocked(f"{BASES[0]}:latest digest")
