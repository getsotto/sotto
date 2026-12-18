import importlib.machinery
import importlib.util
import json
from pathlib import Path
import subprocess
import tarfile
import tempfile
import unittest
from unittest.mock import call, patch


SCRIPT = Path(__file__).resolve().parents[1] / "publish-images"
loader = importlib.machinery.SourceFileLoader("publish_images", str(SCRIPT))
spec = importlib.util.spec_from_loader(loader.name, loader)
publication = importlib.util.module_from_spec(spec)
loader.exec_module(publication)


class PublicationTests(unittest.TestCase):
    def test_write_runs_gate_first_and_stops_on_failure(self):
        gate = call(["python3", "scripts/check-publication"], check=True)
        with patch.object(publication.subprocess, "run") as run:
            publication.write("cosign", "sign", "image@digest")
            self.assertEqual(
                run.call_args_list, [gate, call(("cosign", "sign", "image@digest"), check=True)]
            )
            run.reset_mock()
            run.side_effect = subprocess.CalledProcessError(1, "check-publication")
            with self.assertRaises(subprocess.CalledProcessError):
                publication.copy("source", "image:tag")
            self.assertEqual(run.call_args_list, [gate])

    def test_recheck_after_clearance_and_confirm_the_written_digest(self):
        for digests, calls in ((["conflict"], 1), ([None, "conflict"], 2)):
            with (
                patch.object(publication, "tag_digest", side_effect=digests),
                patch.object(publication.subprocess, "run") as run,
                self.assertRaises(RuntimeError),
            ):
                publication.promote_tag("image", "v1.0.0", "target")
            self.assertEqual(run.call_count, calls)

    def test_existing_version_is_immutable(self):
        with patch.object(publication, "tag_digest", return_value="existing"):
            with self.assertRaisesRegex(RuntimeError, "Refusing to replace"):
                publication.check_promotion("image", "v1.0.0", "new")
            self.assertFalse(publication.check_promotion("image", "v1.0.0", "existing"))

    def test_latest_uses_numeric_version_order_and_blocks_conflicting_digests(self):
        raw = json.dumps({"annotations": {publication.VERSION_ANNOTATION: "v1.10.0"}}).encode()
        with patch.object(publication, "inspect", return_value=raw):
            self.assertFalse(publication.should_move_latest("image", "v1.9.9", "new"))
            with self.assertRaisesRegex(RuntimeError, "different digest"):
                publication.should_move_latest("image", "v1.10.0", "new")
            self.assertFalse(publication.should_move_latest("image", "v1.10.0", publication.digest(raw)))
            self.assertTrue(publication.should_move_latest("image", "v1.10.1", "new"))

    def test_legacy_latest_is_resolved_by_version_tag_digest(self):
        raw = b"{}"
        tags = b'{"Tags":["latest","v1.12.0","v1.9.0","candidate-a"]}'
        with (
            patch.object(publication.subprocess, "check_output", return_value=tags),
            patch.object(publication, "tag_digest", side_effect=["other", publication.digest(raw)]),
        ):
            self.assertEqual(publication.latest_version("image", raw), (1, 9, 0))

    def test_registry_failures_are_distinguished_from_missing_tags(self):
        with patch.object(publication.subprocess, "run") as run:
            run.return_value = subprocess.CompletedProcess([], 1, stderr=b"denied: access denied")
            with self.assertRaisesRegex(RuntimeError, "access denied"):
                publication.inspect("docker://image:tag", missing_ok=True)
            run.return_value.stderr = b"reading manifest tag: manifest unknown: manifest unknown\n"
            self.assertIsNone(publication.inspect("docker://image:tag", missing_ok=True))
            run.return_value.stderr = (
                b'level=fatal msg="reading manifest v1.0.0 in '
                b'localhost:5000/rehearsal: manifest unknown"'
            )
            self.assertIsNone(
                publication.inspect(
                    "docker://localhost:5000/rehearsal:v1.0.0", missing_ok=True
                )
            )

    def test_multi_descriptor_archive_keeps_image_and_attestation(self):
        image = {"digest": "sha256:image", "mediaType": "application/vnd.oci.image.manifest.v1+json",
                 "platform": {"os": "linux", "architecture": "arm64", "variant": "v8"}}
        attestation = {
            "digest": "sha256:attestation",
            "platform": {"os": "unknown", "architecture": "unknown"},
            "annotations": {
                "vnd.docker.reference.type": "attestation-manifest",
                "vnd.docker.reference.digest": image["digest"],
            },
        }
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            source = root / "source"
            (source / "blobs" / "sha256").mkdir(parents=True)
            index = {"schemaVersion": 2, "manifests": [image, attestation]}
            (source / "index.json").write_text(json.dumps(index))
            archive = root / "image.tar"
            with tarfile.open(archive, "w") as tar:
                tar.add(source, arcname=".")
            layout = root / "layout"
            publication.unpack_layout(archive, layout)
            wrapper = json.loads((layout / "index.json").read_bytes())
            descriptor, = wrapper["manifests"]
            blob = (layout / "blobs" / "sha256" / descriptor["digest"].split(":")[1]).read_bytes()
            self.assertEqual(publication.digest(blob), descriptor["digest"])
            normalised = json.loads(blob)
            self.assertEqual(normalised["manifests"], index["manifests"])
            publication.check_architecture(normalised, "arm64")
            with self.assertRaises(ValueError):
                publication.check_architecture(normalised, "amd64")
            with self.assertRaises(ValueError):
                publication.check_architecture({"manifests": [image]}, "arm64")

    def test_retry_uses_the_latest_available_archive_in_this_run(self):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            for attempt in (1, 3):
                path = root / f"image-{attempt}-sotto-web-arm64" / "image.tar"
                path.parent.mkdir()
                path.touch()
            self.assertEqual(
                publication.find_archive(root, "2", "sotto-web", "arm64").parent.name,
                "image-1-sotto-web-arm64",
            )
            self.assertEqual(publication.find_archive(root, "3", "sotto-web", "arm64"), path)
            with self.assertRaises(FileNotFoundError):
                publication.find_archive(root, "3", "sotto-web", "amd64")

    def test_both_images_are_staged_before_promotion_and_latest_is_last(self):
        env = {
            "GITHUB_RUN_ID": "42", "GITHUB_RUN_ATTEMPT": "2",
            "IMAGE_ARCHIVES": "/archives", "GITHUB_WORKFLOW_REF": "owner/repo/workflow@ref",
            "GITHUB_REPOSITORY_OWNER": "Owner", "GITHUB_EVENT_NAME": "push",
            "RELEASE_TAG": "v1.2.3", "GITHUB_REF": "refs/tags/v1.2.3",
            "GITHUB_SHA": "0123456789abcdef",
        }
        for event, expected in (
            ("push", ["v1.2.3", "v1.2.3", "latest", "latest"]),
            ("workflow_dispatch", ["candidate-0123456789ab-42"] * 2),
        ):
            with (
                self.subTest(event=event),
                patch.dict(publication.os.environ, {**env, "GITHUB_EVENT_NAME": event,
                     "GITHUB_REF": env["GITHUB_REF"] if event == "push" else "refs/heads/main"}),
                patch.object(publication, "stage") as stage,
                patch.object(publication, "check_promotion", return_value=True),
                patch.object(publication, "should_move_latest", return_value=True),
                patch.object(publication, "promote_tag") as promote,
            ):
                promote.side_effect = lambda *_, **kwargs: self.assertEqual(stage.call_count, 2)
                publication.main()
                self.assertEqual([
                    "latest" if kwargs.get("latest") else args[1]
                    for args, kwargs in promote.call_args_list
                ], expected)


if __name__ == "__main__":
    unittest.main()
