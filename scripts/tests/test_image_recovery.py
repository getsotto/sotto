import os
from pathlib import Path
import runpy
import subprocess
import unittest
from unittest.mock import patch


SCRIPT = Path(__file__).resolve().parents[1] / "publish-images"
TAG = "v1.0.0"


class ImageRecoveryTests(unittest.TestCase):
    def setUp(self):
        publisher = runpy.run_path(str(SCRIPT))
        self.publish = publisher["main"]
        self.bases = [f"docker://ghcr.io/example/{image}" for image in publisher["IMAGES"]]
        self.manifests = {base: f'{{"image": "{base}"}}'.encode() for base in self.bases}
        self.registry = {
            f"{base}@{publisher['digest'](raw)}": raw
            for base, raw in self.manifests.items()
        }
        self.writes = []
        self.failure = None
        self.enterContext(patch.dict(os.environ, {
            "GITHUB_RUN_ID": "1",
            "GITHUB_RUN_ATTEMPT": "1",
            "IMAGE_ARCHIVES": "/unused",
            "GITHUB_WORKFLOW_REF": f"example/project/.github/workflows/images.yml@refs/tags/{TAG}",
            "GITHUB_REPOSITORY_OWNER": "Example",
            "GITHUB_EVENT_NAME": "push",
            "GITHUB_REF": f"refs/tags/{TAG}",
            "RELEASE_TAG": TAG,
        }, clear=True))
        self.enterContext(patch.dict(self.publish.__globals__, {
            "stage": lambda base, *_: publisher["digest"](self.manifests[f"docker://{base}"]),
        }))
        self.enterContext(patch.object(subprocess, "run", side_effect=self.run_command))

    def run_command(self, command, **kwargs):
        match list(command):
            case ["python3", "scripts/check-publication"]:
                if len(self.writes) == 1 and self.failure is not None:
                    raise self.failure
                return subprocess.CompletedProcess(command, 0)
            case ["skopeo", "inspect", "--raw", reference]:
                if reference in self.registry:
                    return subprocess.CompletedProcess(command, 0, stdout=self.registry[reference])
                return subprocess.CompletedProcess(command, 1, stderr=b"manifest unknown")
            case ["skopeo", "copy", "--all", "--preserve-digests", source, destination]:
                self.registry[destination] = self.registry[source]
                self.writes.append(destination)
                return subprocess.CompletedProcess(command, 0)
            case _:
                self.fail(f"Unexpected command: {command!r}")

    def interrupt(self, error):
        self.failure = error
        with self.assertRaises(type(error)):
            self.publish()
        self.assertEqual(self.writes, [f"{self.bases[0]}:{TAG}"])
        self.assertEqual(self.tags(), {self.writes[0]: self.manifests[self.bases[0]]})
        self.failure = None
        os.environ["GITHUB_RUN_ATTEMPT"] = "2"

    def tags(self):
        return {reference: raw for reference, raw in self.registry.items() if "@" not in reference}

    def test_interruption_retry_and_idempotent_replay(self):
        self.interrupt(KeyboardInterrupt())
        self.publish()
        expected_writes = [f"{base}:{tag}" for tag in (TAG, "latest") for base in self.bases]
        expected_tags = {
            f"{base}:{tag}": self.manifests[base]
            for base in self.bases for tag in (TAG, "latest")
        }
        self.assertEqual(self.writes, expected_writes)
        self.assertEqual(self.tags(), expected_tags)

        self.publish()
        self.assertEqual(self.writes, expected_writes)
        self.assertEqual(self.tags(), expected_tags)

    def test_lost_clearance_stops_before_second_version(self):
        self.interrupt(subprocess.CalledProcessError(1, ["python3", "scripts/check-publication"]))

    def test_retry_preserves_latest_advanced_during_interruption(self):
        self.interrupt(KeyboardInterrupt())
        newer = b'{"annotations": {"org.opencontainers.image.version": "v1.1.0"}}'
        for base in self.bases:
            self.registry[f"{base}:latest"] = newer

        self.publish()

        self.assertEqual(self.writes, [f"{base}:{TAG}" for base in self.bases])
        for base in self.bases:
            self.assertEqual(self.registry[f"{base}:latest"], newer)
            self.assertEqual(self.registry[f"{base}:{TAG}"], self.manifests[base])

    def test_conflict_after_interruption_blocks_retry_before_any_writes(self):
        self.interrupt(KeyboardInterrupt())
        self.registry[f"{self.bases[0]}:{TAG}"] = b'{"image": "conflict"}'
        before = self.tags()
        with self.assertRaisesRegex(RuntimeError, "Refusing to replace"):
            self.publish()
        self.assertEqual(self.writes, [f"{self.bases[0]}:{TAG}"])
        self.assertEqual(self.tags(), before)


if __name__ == "__main__":
    unittest.main()
