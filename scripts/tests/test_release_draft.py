import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


CHECKER = Path(__file__).resolve().parents[1] / "check-release-draft"
TAG = "v1.2.3"
PAYLOADS = (
    "sotto-v1.2.3-aarch64-apple-darwin.tar.gz",
    "sotto-v1.2.3-x86_64-apple-darwin.tar.gz",
    "sotto-v1.2.3-aarch64-unknown-linux-gnu.tar.gz",
    "sotto-v1.2.3-x86_64-unknown-linux-gnu.tar.gz",
    "sotto-v1.2.3-x86_64-pc-windows-msvc.zip",
    "sotto-access-v1.openapi.yaml",
    "sotto-workspace.spdx.json",
)
UNSIGNED = (*PAYLOADS, "SHA256SUMS")
BUNDLES = tuple(f"{name}.sigstore.json" for name in UNSIGNED)
EXPECTED = set(UNSIGNED + BUNDLES)


class ReleaseDraftTests(unittest.TestCase):
    def setUp(self):
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.original = root / "original"
        self.downloaded = root / "downloaded"
        self.metadata = root / "metadata.json"
        self.original.mkdir()
        self.downloaded.mkdir()
        self.draft = {"isDraft": True, "tagName": TAG, "assets": []}
        checksums = []
        for name in PAYLOADS:
            content = name.encode()
            (self.original / name).write_bytes(content)
            checksums.append(f"{hashlib.sha256(content).hexdigest()}  {name}\n")
        (self.original / "SHA256SUMS").write_text("".join(checksums))
        for name in BUNDLES:
            (self.original / name).write_text(json.dumps({"fixture": name}))

    def download(self, names):
        for name in names:
            source = self.original / name
            shutil.copyfile(source, self.downloaded / name)
            self.draft["assets"].append({
                "name": name, "size": source.stat().st_size, "state": "uploaded",
            })

    def run_checker(self, raw_metadata=None, tag=TAG):
        self.metadata.write_text(
            json.dumps(self.draft) if raw_metadata is None else raw_metadata
        )
        result = subprocess.run(
            [str(CHECKER), "--tag", tag, "--metadata", str(self.metadata),
             "--original", str(self.original), "--downloaded", str(self.downloaded)],
            capture_output=True, text=True, check=False,
        )
        self.assertEqual(result.stderr, "")
        return result.returncode, json.loads(result.stdout)

    def assert_blocked(self, **kwargs):
        status, result = self.run_checker(**kwargs)
        self.assertNotEqual(status, 0)
        self.assertEqual(result["result"], "blocked")
        self.assertNotIn("sensitive-fixture", json.dumps(result))

    def test_partial_and_complete(self):
        self.assertEqual(self.run_checker(), (
            0, {"result": "matching_subset", "missing": sorted(EXPECTED)},
        ))
        partial = {PAYLOADS[0], BUNDLES[0], "SHA256SUMS"}
        self.download(partial)
        self.assertEqual(self.run_checker(), (
            0, {"result": "matching_subset", "missing": sorted(EXPECTED - partial)},
        ))
        self.download(EXPECTED - partial)
        self.assertEqual(self.run_checker(), (
            0, {"result": "matching_subset", "missing": []},
        ))

    def test_interrupted_download(self):
        name = PAYLOADS[0]
        self.download([name])
        target = self.downloaded / name
        target.write_bytes(b"partial")
        self.assert_blocked()
        target.unlink()
        self.assert_blocked()

    def test_same_size_divergence_in_payload_manifest_and_bundle(self):
        for name in (PAYLOADS[0], "SHA256SUMS", BUNDLES[-1]):
            with self.subTest(name=name):
                self.download([name])
                target = self.downloaded / name
                original = target.read_bytes()
                target.write_bytes(bytes([original[0] ^ 1]) + original[1:])
                self.assert_blocked()
                target.write_bytes(original)

    def test_corrupt_original_without_downloads(self):
        (self.original / PAYLOADS[0]).write_bytes(b"bad")
        self.assert_blocked()

    def test_duplicate_checksum(self):
        manifest = self.original / "SHA256SUMS"
        records = manifest.read_bytes().splitlines(keepends=True)
        manifest.write_bytes(b"".join(records[:-1] + records[:1]))
        self.assert_blocked()

    def test_metadata_identity_duplicates_and_invalid_entries(self):
        for raw in (
            '{"isDraft": true, "isDraft": true, "tagName": "v1.2.3", "assets": []}',
            '{"isDraft": false, "tagName": "v1.2.3", "assets": []}',
            '{"isDraft": true, "tagName": "v9.9.9", "assets": []}',
            '{"isDraft": true, "tagName": "v1.2.3", "assets": [NaN]}',
            '{"sensitive-fixture":',
        ):
            with self.subTest(raw=raw):
                self.assert_blocked(raw_metadata=raw)
        self.assert_blocked(tag="sensitive-fixture")
        self.download([PAYLOADS[0]])
        asset = self.draft["assets"][0]
        for assets in (
            [asset, asset], [{"name": asset["name"], "size": asset["size"]}],
            [dict(asset, size=True)], [dict(asset, size=1)],
            [dict(asset, state="starter")], [dict(asset, name="../sensitive-fixture")],
        ):
            with self.subTest(assets=assets):
                self.draft["assets"] = assets
                self.assert_blocked()

    def test_extra_entries_and_links(self):
        for directory in (self.original, self.downloaded):
            extra = directory / "sensitive-fixture"
            extra.mkdir()
            self.assert_blocked()
            extra.rmdir()

        name = BUNDLES[0]
        self.download([name])
        target = self.downloaded / name
        target.unlink()
        target.symlink_to(self.original / name)
        self.assert_blocked()
        target.unlink()
        os.link(self.original / name, target)
        self.assert_blocked()
        target.unlink()

        self.draft["assets"] = []
        source = self.original / name
        source.unlink()
        source.symlink_to(self.original / BUNDLES[1])
        self.assert_blocked()


if __name__ == "__main__":
    unittest.main()
