import os
from pathlib import Path
import stat
import subprocess
import sys
import tarfile
import tempfile
import unittest
import zipfile


PACKAGER = Path(__file__).resolve().parents[1] / "package-release"


class PackageReleaseTest(unittest.TestCase):
    def package(self, cwd, *options):
        return subprocess.run(
            [sys.executable, str(PACKAGER), "stage", *options],
            cwd=cwd,
            capture_output=True,
            text=True,
        )

    def check_archive(self, root, binary, suffix):
        stage = root / "stage"
        stage.mkdir()
        (stage / binary).write_bytes(b"binary")
        (stage / binary).chmod(0o751)
        (stage / "empty").mkdir()
        document = stage / "README"
        document.write_bytes(b"original")
        document.chmod(0o600)
        archive = root / ("stage" + suffix)
        result = self.package(root)
        self.assertEqual(result.returncode, 0, result.stderr)
        original = archive.read_bytes()
        names = ["stage/", "stage/README", "stage/empty/", f"stage/{binary}"]
        modes = [0o755, 0o644, 0o755, 0o755]

        if suffix == ".zip":
            with zipfile.ZipFile(archive) as package:
                entries = package.infolist()
                self.assertEqual(package.namelist(), names)
                self.assertEqual([stat.S_IMODE(e.external_attr >> 16) for e in entries], modes)
                self.assertTrue(all(e.date_time == (1980, 1, 1, 0, 0, 0) for e in entries))
        else:
            self.assertEqual(original[3:8], bytes(5))
            with tarfile.open(archive) as package:
                entries = package.getmembers()
                self.assertEqual([e.name + ("/" if e.isdir() else "") for e in entries], names)
                self.assertEqual([e.mode for e in entries], modes)
                self.assertTrue(all((e.uid, e.gid, e.mtime) == (0, 0, 0) for e in entries))

        for path in [stage, *stage.iterdir()]:
            os.utime(path, (1234567890, 1234567890))
        os.utime(archive, (1234567890, 1234567890))
        archive_mtime = archive.stat().st_mtime_ns
        result = self.package(root, "--verify")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(archive.stat().st_mtime_ns, archive_mtime)
        result = self.package(root)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(archive.read_bytes(), original)

        document.write_bytes(b"modified")
        result = self.package(root, "--verify")
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn("archive differs", result.stderr)
        self.assertEqual(archive.read_bytes(), original)
        result = self.package(root)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertNotEqual(archive.read_bytes(), original)

    def test_zip(self):
        with tempfile.TemporaryDirectory() as temp_dir:
            self.check_archive(Path(temp_dir), "sotto.exe", ".zip")

    @unittest.skipIf(os.name == "nt", "requires POSIX executable permissions")
    def test_tar_gzip(self):
        with tempfile.TemporaryDirectory() as temp_dir:
            self.check_archive(Path(temp_dir), "sotto", ".tar.gz")

    def test_rejects_symlinks(self):
        with tempfile.TemporaryDirectory() as temp_dir:
            root = Path(temp_dir)
            stage = root / "stage"
            stage.mkdir()
            try:
                (stage / "link").symlink_to(stage / "missing")
            except (OSError, NotImplementedError):
                self.skipTest("symlink creation unavailable")
            result = self.package(root)
            self.assertEqual(result.returncode, 1, result.stderr)
            self.assertIn("unsupported staged entry", result.stderr)
            self.assertFalse((root / "stage.tar.gz").exists())


if __name__ == "__main__":
    unittest.main()
