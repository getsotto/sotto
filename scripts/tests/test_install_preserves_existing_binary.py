"""Offline regression tests for the download/verify/install sequence in install.sh.

install.sh fetches a release archive and a SHA256SUMS manifest, checks the checksum, and only then
replaces the installed binary. That ordering is the entire safety story: a failed download or a bad
checksum must leave an existing install byte-for-byte alone. There was no automated coverage for it
under scripts/tests, so a future edit that moved the install ahead of the verify, or dropped the
`|| fail`, would merge unnoticed.

The suite runs the real installer against a synthetic release archive built to the layout install.sh
expects. Only the download and platform boundaries are mocked; the checksum itself stays real. It
never reaches the network, never executes the installed fixture, and writes nothing outside a
disposable temporary directory, so it is safe on a developer machine. This mirrors the shell-stub
approach already used by test_rotate_deletion_tokens.py.
"""

import gzip
import hashlib
import os
import shutil
import subprocess
import tarfile
import tempfile
import unittest
import io
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
INSTALL_SH = ROOT / "install.sh"

VERSION = "v9.9.9-test"
TARGET = "x86_64-unknown-linux-gnu"          # pinned by the uname stub, so the host never matters
ASSET = f"sotto-{VERSION}-{TARGET}.tar.gz"
INNER_DIR = f"sotto-{VERSION}-{TARGET}"      # the directory install.sh extracts and reads from
FIXTURE_BINARY = b"sotto test fixture - not a real executable\n" * 4
NEW_PATH_PROBE = b'#!/bin/sh\n: > "$HOME/new-sotto-ran"\n'
OTHER_PATH_PROBE = b'#!/bin/sh\n: > "$HOME/other-sotto-ran"\n'
FIXTURE_FISH_COMPLETION = b"# fish completion fixture\ncomplete -c sotto\n"

# install.sh is POSIX sh. Run it with the first shell we can find; SOTTO_TEST_SHELL lets a developer
# point the suite at a specific binary. If no shell is present the tests skip rather than fail.
SHELL = (
    os.environ.get("SOTTO_TEST_SHELL")
    or shutil.which("sh")
    or shutil.which("bash")
    or ""
)

# uname is mocked so the resolved target is identical on every machine, including ones whose real
# uname (for example MSYS_NT-* ) matches none of the release targets.
UNAME_STUB = """#!/bin/sh
case "$1" in
  -s) printf 'Linux\\n' ;;
  -m) printf 'x86_64\\n' ;;
  *)  printf 'Linux\\n' ;;
esac
"""

# curl answers only from the fixture directory (referenced relative to the workspace, so no absolute
# host paths leak into the shell) or fails on command. It never touches the network. SOTTO_ARCHIVE_FAIL
# and SOTTO_MANIFEST_FAIL switch the two download-failure cases on.
CURL_STUB = """#!/bin/sh
dest=""
url=""
while [ $# -gt 0 ]; do
  case "$1" in
    -o)    dest="$2"; shift 2 ;;
    http*) url="$1";  shift ;;
    *)     shift ;;
  esac
done
name="${url##*/}"
case "$name" in
  SHA256SUMS) [ -n "${SOTTO_MANIFEST_FAIL:-}" ] && exit 22 ;;
  *)          [ -n "${SOTTO_ARCHIVE_FAIL:-}" ]  && exit 22 ;;
esac
src="${SOTTO_FIXTURE_DIR:?}/$name"
[ -f "$src" ] || exit 22
cp "$src" "$dest"
"""

# A signed fixture is accepted only with the exact identity, issuer and asset arguments.
COSIGN_STUB = f"""#!/bin/sh
[ "$#" -eq 8 ] &&
[ "$1" = verify-blob ] &&
[ "$2" = --bundle ] &&
[ "$3" = "$8.sigstore.json" ] &&
[ "$4" = --certificate-identity ] &&
[ "$5" = "https://github.com/getsotto/sotto/.github/workflows/release.yml@refs/tags/{VERSION}" ] &&
[ "$6" = --certificate-oidc-issuer ] &&
[ "$7" = https://token.actions.githubusercontent.com ] &&
[ "$(cat "$3")" = valid ]
"""


def _archive_bytes(fish_completion=None, binary=FIXTURE_BINARY):
    """A synthetic release archive holding the layout install.sh expects: INNER_DIR/sotto."""
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode="w", format=tarfile.GNU_FORMAT) as tar:
        info = tarfile.TarInfo(f"{INNER_DIR}/sotto")
        info.size = len(binary)
        info.mode = 0o755
        tar.addfile(info, io.BytesIO(binary))
        if fish_completion is not None:
            comp_info = tarfile.TarInfo(f"{INNER_DIR}/completions/sotto.fish")
            comp_info.size = len(fish_completion)
            comp_info.mode = 0o644
            tar.addfile(comp_info, io.BytesIO(fish_completion))
    return gzip.compress(buf.getvalue(), mtime=0)


class InstallerPreservesExisting(unittest.TestCase):
    """Each case runs the real install.sh in a disposable directory and asserts on the outcome."""

    def setUp(self):
        if not SHELL:
            self.skipTest("no POSIX shell (sh or bash) available; cannot run install.sh")
        if not INSTALL_SH.is_file():
            self.skipTest(f"installer not found at {INSTALL_SH}")

    def run_installer(
        self,
        *,
        wrong_digest=False,
        omit_asset=False,
        fail_archive=False,
        fail_manifest=False,
        seed_existing=True,
        fish_completion=None,
        prepare=None,
        path_order=(),
    ):
        work = Path(self.enterContext(tempfile.TemporaryDirectory()))
        (work / "bin").mkdir()
        (work / "fixtures").mkdir()
        (work / "home").mkdir()
        install_dir = work / "install dir with spaces"      # acceptance: a destination with spaces

        archive = work / "fixtures" / ASSET
        archive_bytes = _archive_bytes(
            fish_completion=fish_completion,
            binary=NEW_PATH_PROBE if path_order else FIXTURE_BINARY,
        )
        archive.write_bytes(archive_bytes)
        digest = hashlib.sha256(archive_bytes).hexdigest()
        if wrong_digest:
            digest = hashlib.sha256(b"a digest that is not the archive").hexdigest()
        listed = ASSET if not omit_asset else f"sotto-0.0.0.0-{TARGET}.tar.gz"
        # GNU coreutils checksum format: "<hex>  <name>"
        (work / "fixtures" / "SHA256SUMS").write_text(f"{digest}  {listed}\n", newline="\n")

        for name, body in (("uname", UNAME_STUB), ("curl", CURL_STUB), ("cosign", COSIGN_STUB)):
            stub = work / "bin" / name
            stub.write_text(body, newline="\n")
            stub.chmod(0o755)

        # Copy the real installer into the disposable directory and run it from there.
        shutil.copyfile(INSTALL_SH, work / "install.sh")

        pre_existing = None
        if seed_existing:
            install_dir.mkdir(parents=True)
            pre_existing = b"THE PREVIOUS RELEASE - A FAILED INSTALL MUST NOT TOUCH THIS\n"
            (install_dir / "sotto").write_bytes(pre_existing)

        # Restrict PATH to the installer dependencies so cosign can be reliably absent.
        for name in ("cat", "cp", "grep", "install", "mkdir", "mktemp", "rm", "tar", "gzip",
                     "sha256sum", "shasum"):
            if executable := shutil.which(name):
                (work / "bin" / name).symlink_to(executable)

        path_parts = [str(work / "bin")]
        if path_order:
            other_dir = work / "other install with spaces"
            other_dir.mkdir()
            other = other_dir / "sotto"
            other.write_bytes(OTHER_PATH_PROBE)
            other.chmod(0o755)
            directories = {"new": install_dir, "other": other_dir}
            path_parts.extend(str(directories[entry]) for entry in path_order)

        env = dict(os.environ)
        env["PATH"] = os.pathsep.join(path_parts)
        env.pop("SOTTO_REQUIRE_SIGNATURE", None)
        env.pop("SOTTO_ARCHIVE_SHA256", None)
        env["HOME"] = str(work / "home")
        env["SOTTO_VERSION"] = VERSION
        env["SOTTO_INSTALL_DIR"] = str(install_dir)
        env["SOTTO_FIXTURE_DIR"] = "./fixtures"
        if fail_archive:
            env["SOTTO_ARCHIVE_FAIL"] = "1"
        if fail_manifest:
            env["SOTTO_MANIFEST_FAIL"] = "1"
        env.pop("XDG_CONFIG_HOME", None)
        if prepare is not None:
            prepare(work, env)

        result = subprocess.run(
            [SHELL, "./install.sh"], cwd=str(work), env=env, capture_output=True, text=True
        )
        return result, work, install_dir, pre_existing

    def _installed(self, install_dir):
        target = install_dir / "sotto"
        return target.read_bytes() if target.is_file() else None

    def test_valid_archive_installs_into_a_destination_with_spaces(self):
        result, work, install_dir, _ = self.run_installer()
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("checksum verified", result.stderr)
        self.assertEqual(self._installed(install_dir), FIXTURE_BINARY)
        self.assertIn("'sotto completions bash'", result.stderr)
        self.assertIn("standard output", result.stderr)
        self.assertIn("zsh or fish", result.stderr)
        # Nothing was written into the fake HOME: no completions land outside the disposable dir.
        self.assertEqual(list((work / "home").iterdir()), [], "no writes to the user HOME")

    def test_missing_cosign_or_bundle_only_allows_default_install(self):
        for strict in (False, True):
            for missing, diagnostic in (
                ("cosign", "cosign is required" if strict else "cosign not installed"),
                ("bundle", "could not download" if strict else "no signature bundle found"),
            ):
                with self.subTest(strict=strict, missing=missing):
                    def prepare(work, env):
                        if strict:
                            env["SOTTO_REQUIRE_SIGNATURE"] = "1"
                        if missing == "cosign":
                            (work / "bin" / "cosign").unlink()

                    result, _, install_dir, previous = self.run_installer(prepare=prepare)
                    self.assertEqual(result.returncode, int(strict), result.stderr)
                    self.assertIn(diagnostic, result.stderr)
                    self.assertEqual(self._installed(install_dir), previous if strict else FIXTURE_BINARY)

    def test_bundle_requires_exact_identity_and_successful_verification(self):
        for strict in (False, True):
            for bundle in ("valid", "invalid"):
                with self.subTest(strict=strict, bundle=bundle):
                    def prepare(work, env):
                        if strict:
                            env["SOTTO_REQUIRE_SIGNATURE"] = "1"
                        (work / "fixtures" / f"{ASSET}.sigstore.json").write_text(bundle)

                    result, _, install_dir, previous = self.run_installer(prepare=prepare)
                    if bundle == "valid":
                        self.assertEqual(result.returncode, 0, result.stderr)
                        self.assertIn("signature verified", result.stderr)
                        self.assertEqual(self._installed(install_dir), FIXTURE_BINARY)
                    else:
                        self.assertNotEqual(result.returncode, 0)
                        self.assertIn("Sigstore verification FAILED", result.stderr)
                        self.assertEqual(self._installed(install_dir), previous)

    def test_mismatched_checksum_fails_and_leaves_the_existing_install_unchanged(self):
        result, _, install_dir, pre_existing = self.run_installer(wrong_digest=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("checksum verification FAILED", result.stderr)
        self.assertEqual(self._installed(install_dir), pre_existing, "existing bytes preserved")

    def test_matching_archive_pin_still_requires_a_valid_manifest(self):
        def prepare(work, env):
            archive = work / "fixtures" / ASSET
            env["SOTTO_ARCHIVE_SHA256"] = hashlib.sha256(archive.read_bytes()).hexdigest()

        for wrong_digest in (False, True):
            with self.subTest(wrong_digest=wrong_digest):
                result, _, install_dir, previous = self.run_installer(
                    wrong_digest=wrong_digest, prepare=prepare
                )
                self.assertEqual(result.returncode, int(wrong_digest), result.stderr)
                if wrong_digest:
                    self.assertIn("checksum verification FAILED", result.stderr)
                self.assertEqual(self._installed(install_dir), previous if wrong_digest else FIXTURE_BINARY)

    def test_invalid_archive_pins_fail_with_a_valid_manifest(self):
        for pin, diagnostic in (
            ("0" * 64, "SOTTO_ARCHIVE_SHA256 does not match"),
            ("", "SOTTO_ARCHIVE_SHA256 must be"),
            ("a" * 63, "SOTTO_ARCHIVE_SHA256 must be"),
            ("A" * 64, "SOTTO_ARCHIVE_SHA256 must be"),
            ("a" * 63 + "\n", "SOTTO_ARCHIVE_SHA256 must be"),
        ):
            with self.subTest(pin=pin):
                def prepare(work, env):
                    env["SOTTO_ARCHIVE_SHA256"] = pin

                result, _, install_dir, previous = self.run_installer(prepare=prepare)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(diagnostic, result.stderr)
                self.assertEqual(self._installed(install_dir), previous)

    def test_warns_when_another_copy_is_first_on_path(self):
        result, work, install_dir, _ = self.run_installer(path_order=("other", "new"))
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(self._installed(install_dir), NEW_PATH_PROBE)
        self.assertFalse((work / "home" / "new-sotto-ran").exists())
        self.assertFalse((work / "home" / "other-sotto-ran").exists())
        self.assertIn(f"sotto currently resolves to {work / 'other install with spaces' / 'sotto'}", result.stderr)
        self.assertIn(f"move {install_dir} earlier on your PATH", result.stderr)
        self.assertNotIn("get started: sotto init", result.stderr)

    def test_keeps_normal_guidance_when_the_new_copy_is_first_on_path(self):
        result, work, install_dir, _ = self.run_installer(path_order=("new", "other"))
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(self._installed(install_dir), NEW_PATH_PROBE)
        self.assertFalse((work / "home" / "new-sotto-ran").exists())
        self.assertFalse((work / "home" / "other-sotto-ran").exists())
        self.assertIn("get started: sotto init", result.stderr)
        self.assertNotIn("sotto currently resolves to", result.stderr)

    def test_manifest_that_omits_the_archive_fails_without_installing(self):
        result, _, install_dir, pre_existing = self.run_installer(omit_asset=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("is not listed in SHA256SUMS", result.stderr)
        self.assertEqual(self._installed(install_dir), pre_existing, "existing bytes preserved")

    def test_failed_archive_download_preserves_the_existing_install(self):
        result, _, install_dir, pre_existing = self.run_installer(fail_archive=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("download failed", result.stderr)
        self.assertEqual(self._installed(install_dir), pre_existing, "existing bytes preserved")

    def test_failed_manifest_download_preserves_the_existing_install(self):
        result, _, install_dir, pre_existing = self.run_installer(fail_manifest=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("download failed", result.stderr)
        self.assertIn("SHA256SUMS", result.stderr)
        self.assertEqual(self._installed(install_dir), pre_existing, "existing bytes preserved")

    def test_fish_completion_installs_into_xdg_config_home_with_spaces(self):
        def prepare(work, env):
            xdg = work / "xdg config with spaces"
            (xdg / "fish" / "completions").mkdir(parents=True)
            env["XDG_CONFIG_HOME"] = str(xdg)

        result, work, _, _ = self.run_installer(
            fish_completion=FIXTURE_FISH_COMPLETION,
            prepare=prepare,
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        comp = work / "xdg config with spaces" / "fish" / "completions" / "sotto.fish"
        self.assertTrue(comp.is_file())
        self.assertEqual(comp.read_bytes(), FIXTURE_FISH_COMPLETION)
        self.assertIn("installed shell completions for: fish", result.stderr)

    def test_fish_completion_uses_default_home_config_when_xdg_config_home_unset_or_empty(self):
        for xdg_value in (None, ""):
            with self.subTest(xdg_config_home=xdg_value):
                def prepare(work, env, val=xdg_value):
                    (work / "home" / ".config" / "fish" / "completions").mkdir(parents=True)
                    if val is not None:
                        env["XDG_CONFIG_HOME"] = val

                result, work, _, _ = self.run_installer(
                    fish_completion=FIXTURE_FISH_COMPLETION,
                    prepare=prepare,
                )
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                comp = work / "home" / ".config" / "fish" / "completions" / "sotto.fish"
                self.assertTrue(comp.is_file())
                self.assertEqual(comp.read_bytes(), FIXTURE_FISH_COMPLETION)

    def test_fish_completion_skips_without_creating_directory_when_absent(self):
        for use_xdg in (False, True):
            with self.subTest(use_xdg=use_xdg):
                def prepare(work, env, with_xdg=use_xdg):
                    if with_xdg:
                        xdg = work / "xdg empty"
                        xdg.mkdir()
                        env["XDG_CONFIG_HOME"] = str(xdg)

                result, work, _, _ = self.run_installer(
                    fish_completion=FIXTURE_FISH_COMPLETION,
                    prepare=prepare,
                )
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                self.assertFalse((work / "home" / ".config").exists())
                self.assertFalse((work / "xdg empty" / "fish").exists())
                self.assertNotIn("installed shell completions for:", result.stderr)

    def test_fish_completion_prefers_xdg_config_home_when_both_directories_exist(self):
        def prepare(work, env):
            xdg = work / "xdg config"
            (xdg / "fish" / "completions").mkdir(parents=True)
            (work / "home" / ".config" / "fish" / "completions").mkdir(parents=True)
            env["XDG_CONFIG_HOME"] = str(xdg)

        result, work, _, _ = self.run_installer(
            fish_completion=FIXTURE_FISH_COMPLETION,
            prepare=prepare,
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        xdg_comp = work / "xdg config" / "fish" / "completions" / "sotto.fish"
        home_comp = work / "home" / ".config" / "fish" / "completions" / "sotto.fish"
        self.assertTrue(xdg_comp.is_file())
        self.assertEqual(xdg_comp.read_bytes(), FIXTURE_FISH_COMPLETION)
        self.assertFalse(home_comp.exists())


if __name__ == "__main__":
    unittest.main()
