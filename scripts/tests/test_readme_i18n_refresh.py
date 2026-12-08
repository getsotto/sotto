"""Exercise the English fallback and the read-only CI check through the contributor command."""

from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
TOOLS = ("mdbook", "mdbook-gettext", "mdbook-xgettext", "msgmerge", "msgfmt", "msgattrib")


@unittest.skipUnless(all(shutil.which(tool) for tool in TOOLS), "requires README translation tools")
class RefreshTest(unittest.TestCase):
    def test_english_change_can_merge_before_translation(self):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            shutil.copytree(ROOT / "i18n", root / "i18n")
            (root / "scripts").mkdir()
            for script in ("refresh-readme-i18n", "check-readme-i18n"):
                shutil.copy2(ROOT / "scripts" / script, root / "scripts" / script)
            for readme in ROOT.glob("README*.md"):
                shutil.copyfile(readme, root / readme.name)

            command = root / "scripts/refresh-readme-i18n"
            source = root / "README.md"
            change = "A new English warning for this test."
            original = source.read_text(encoding="utf-8")
            self.assertIn("> [!WARNING]\n", original)
            source.write_text(original.replace("> [!WARNING]\n> ", f"> [!WARNING]\n> {change} "), encoding="utf-8")
            files = [*root.glob("README.*.md"), *(root / "i18n/po").glob("*.po")]
            before = {path: path.read_bytes() for path in files}

            stale = subprocess.run([command, "--check"], capture_output=True, text=True)
            self.assertEqual(stale.returncode, 1, stale.stderr)
            for path, data in before.items():
                self.assertIn(path.name, stale.stdout)
                self.assertEqual(path.read_bytes(), data)

            subprocess.run([command], check=True, capture_output=True)
            clean = subprocess.run([command, "--check"], check=True, capture_output=True, text=True)
            for catalogue in (root / "i18n/po").glob("*.po"):
                lang = catalogue.stem
                report = [line for line in clean.stdout.splitlines() if line.startswith(f"{lang} needs review")]
                self.assertTrue(any(change in line for line in report), clean.stdout)
                markdown = (root / f"README.{lang}.md").read_text(encoding="utf-8")
                self.assertIn(f"> [!WARNING]\n> {change}", markdown)
