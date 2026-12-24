"""Offline tests for verification of the native release installer."""

import json
import os
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
TAG = "v1.2.3"
PIN = "0123456789abcdef" * 4
POSIX = "x86_64-unknown-linux-gnu"
WINDOWS = "x86_64-pc-windows-msvc"
POSIX_ARCHIVE = f"sotto-{TAG}-{POSIX}.tar.gz"
WINDOWS_ARCHIVE = f"sotto-{TAG}-{WINDOWS}.zip"


class ReleaseInstallTests(unittest.TestCase):
    def setUp(self):
        self.check = runpy.run_path(str(ROOT / "scripts/check-release-install"))["check"]
        self.install = self.enterContext(patch.object(subprocess, "run"))
        self.version = self.enterContext(
            patch.object(subprocess, "check_output", return_value="sotto 1.2.3\n")
        )
        self.report = self.enterContext(patch("builtins.print"))
        self.enterContext(patch.dict(os.environ, {"PATH": os.defpath}, clear=True))
        self.install.side_effect = self.record_install
        self.work = None

    def record_install(self, command, *, cwd, env, check):
        self.work = Path(cwd)
        self.assertTrue(self.work.is_dir())
        (self.work / "bin").mkdir()
        (self.work / "bin" / "installer-marker").touch()

    def assert_verified(self, target, archive, installer, executable):
        archives = {POSIX_ARCHIVE: "a" * 64, WINDOWS_ARCHIVE: "b" * 64}
        archives[archive] = PIN
        self.check(target, TAG, archives)

        work = self.work
        self.assertTrue(work.is_absolute())
        env = {
            "PATH": os.defpath,
            "HOME": str(work),
            "USERPROFILE": str(work),
            "SOTTO_VERSION": TAG,
            "SOTTO_INSTALL_DIR": str(work / "bin"),
            "SOTTO_REQUIRE_SIGNATURE": "1",
            "SOTTO_ARCHIVE_SHA256": PIN,
            "SOTTO_DATA_DIR": str(work / "data"),
        }
        self.install.assert_called_once_with(installer, cwd=str(work), env=env, check=True)
        self.version.assert_called_once_with(
            [work / "bin" / executable, "--version"], cwd=str(work), env=env, text=True
        )
        self.report.assert_called_once_with(f"Verified installation of {archive} ({PIN})")
        self.assertFalse(work.exists())

    def test_posix_install_uses_pinned_archive_and_temporary_binary(self):
        self.assert_verified(POSIX, POSIX_ARCHIVE, ["sh", ROOT / "install.sh"], "sotto")

    def test_windows_install_uses_pinned_archive_and_temporary_binary(self):
        self.assert_verified(
            WINDOWS,
            WINDOWS_ARCHIVE,
            ["pwsh", "-NoProfile", "-NonInteractive", "-File", ROOT / "install.ps1"],
            "sotto.exe",
        )

    def run_cli(self, *args):
        env = {"SOTTO_VERSION": TAG, "ARCHIVE_HASHES": json.dumps({POSIX_ARCHIVE: PIN})}
        script = str(ROOT / "scripts/check-release-install")
        with patch.dict(os.environ, env), patch.object(sys, "argv", [script, POSIX, *args]):
            runpy.run_path(script, run_name="__main__")

    def test_cli_writes_receipt_after_version_check(self):
        with tempfile.TemporaryDirectory() as work:
            receipt = Path(work) / "receipt.json"

            def report_version(*args, **kwargs):
                self.assertFalse(receipt.exists())
                return "sotto 1.2.3\n"

            self.version.side_effect = report_version
            self.run_cli("--receipt", str(receipt))
            self.assertEqual(list(Path(work).iterdir()), [receipt])
            self.assertEqual(json.loads(receipt.read_text(encoding="utf-8")), {
                "target": POSIX,
                "tag": TAG,
                "archive": POSIX_ARCHIVE,
                "sha256": PIN,
                "version": "sotto 1.2.3",
            })

    def test_cli_leaves_existing_receipt_unchanged(self):
        with tempfile.TemporaryDirectory() as work:
            receipt = Path(work) / "receipt.json"
            receipt.write_bytes(b"existing receipt")
            with self.assertRaises(FileExistsError):
                self.run_cli("--receipt", str(receipt))
            self.assertEqual(receipt.read_bytes(), b"existing receipt")
            self.version.assert_called_once()

    def test_cli_without_receipt_does_not_open_an_output_file(self):
        with patch.object(Path, "open") as open_file:
            self.run_cli()
        open_file.assert_not_called()
        self.report.assert_called_once()

    def test_missing_pin_is_rejected_before_install(self):
        with self.assertRaises(KeyError):
            self.check(POSIX, TAG, {WINDOWS_ARCHIVE: PIN})
        self.assert_no_install()

    def test_malformed_pin_is_rejected_before_install(self):
        for pin in ("", PIN[:-1], "g" * 64):
            with self.subTest(pin=pin):
                with self.assertRaisesRegex(ValueError, "malformed archive digest"):
                    self.check(POSIX, TAG, {POSIX_ARCHIVE: pin})
                self.assert_no_install()

    def assert_no_install(self):
        self.install.assert_not_called()
        self.version.assert_not_called()
        self.report.assert_not_called()

    def test_wrong_version_is_rejected_and_temporary_files_removed(self):
        self.version.return_value = "sotto 1.2.4\n"
        with tempfile.TemporaryDirectory() as work:
            receipt = Path(work) / "receipt.json"
            with self.assertRaisesRegex(ValueError, "wrong version"):
                self.run_cli("--receipt", str(receipt))
            self.assertFalse(receipt.exists())
        self.assertFalse(self.work.exists())
        self.report.assert_not_called()

    def test_failed_installer_is_rejected_and_temporary_files_removed(self):
        def fail(command, **kwargs):
            self.record_install(command, **kwargs)
            raise subprocess.CalledProcessError(1, command)

        self.install.side_effect = fail
        with tempfile.TemporaryDirectory() as work:
            receipt = Path(work) / "receipt.json"
            with self.assertRaises(subprocess.CalledProcessError):
                self.run_cli("--receipt", str(receipt))
            self.assertFalse(receipt.exists())
        self.assertFalse(self.work.exists())
        self.version.assert_not_called()
        self.report.assert_not_called()

    def test_missing_temporary_binary_does_not_fall_back_to_path(self):
        self.version.side_effect = FileNotFoundError
        with self.assertRaises(FileNotFoundError):
            self.check(POSIX, TAG, {POSIX_ARCHIVE: PIN})
        self.version.assert_called_once_with(
            [self.work / "bin" / "sotto", "--version"],
            cwd=str(self.work),
            env=self.install.call_args.kwargs["env"],
            text=True,
        )
        self.assertFalse(self.work.exists())
        self.report.assert_not_called()
