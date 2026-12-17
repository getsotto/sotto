"""Exercise the English fallback and the read-only CI check through the contributor command."""

from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
TOOLS = ("mdbook", "mdbook-gettext", "mdbook-xgettext", "msgmerge", "msgfmt", "msgattrib")


@unittest.skipUnless(all(shutil.which(tool) for tool in TOOLS), "requires README translation tools")
class RefreshTest(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.root = Path(work.name)
        shutil.copytree(ROOT / "i18n", self.root / "i18n")
        (self.root / "scripts").mkdir()
        for script in ("refresh-readme-i18n", "check-readme-i18n"):
            shutil.copy2(ROOT / "scripts" / script, self.root / "scripts" / script)
        for pattern in ("README*.md", "COMPATIBILITY*.md", "INSTALLING*.md", "CLI-SCRIPTING*.md", "CLOUD-EMAIL*.md", "CLOUD-BILLING-TRANSFER*.md", "LOCAL-HISTORY*.md", "AGENT-WORKFLOWS*.md"):
            for document in ROOT.glob(pattern):
                shutil.copyfile(document, self.root / document.name)

    def test_compatibility_guide_tracks_changes_to_platform_evidence(self):
        source = self.root / "COMPATIBILITY.md"
        evidence = "A new platform check ran on the release candidate."
        english = source.read_text()
        row = next(line for line in reversed(english.splitlines()) if line.startswith("|"))
        source.write_text(english.replace(row, row.rsplit("|", 1)[0] + evidence + " |"))
        refresh = self.root / "scripts/refresh-readme-i18n"
        stale = subprocess.run([refresh, "--check"], capture_output=True, text=True)
        self.assertEqual(stale.returncode, 1, stale.stderr)
        subprocess.run([refresh], capture_output=True, check=True)
        for lang in ("es", "fr", "de", "pt-BR"):
            with self.subTest(lang=lang):
                name = f"COMPATIBILITY.{lang}.md"
                self.assertIn(f"i18n/po/compatibility/{lang}.po is stale", stale.stdout)
                self.assertIn(f"{name} is stale", stale.stdout)
                guide = (self.root / name).read_text()
                self.assertIn(evidence, guide)
                self.assertIn(f"](AGENT-WORKFLOWS.{lang}.md)", guide)
                self.assertIn(f"]({name})", (self.root / f"README.{lang}.md").read_text())

    def test_cloud_email_guides_keep_interface_labels_and_report_source_changes(self):
        source = self.root / "CLOUD-EMAIL.md"
        english = source.read_text()
        source.write_text(english + "\nA new notice for account holders.\n")
        command = self.root / "scripts/refresh-readme-i18n"
        stale = subprocess.run([command, "--check"], capture_output=True, text=True)
        self.assertEqual(stale.returncode, 1, stale.stderr)
        subprocess.run([command], capture_output=True, check=True)
        labels = re.findall(r"\*\*(.*?)\*\*", english, re.DOTALL)
        for lang in ("es", "fr", "de", "pt-BR"):
            with self.subTest(lang=lang):
                name = f"CLOUD-EMAIL.{lang}.md"
                self.assertIn(f"{name} is stale", stale.stdout)
                self.assertIn(f"i18n/po/cloud-email/{lang}.po is stale", stale.stdout)
                guide = (self.root / name).read_text()
                self.assertIn("A new notice for account holders.", guide)
                for label in labels:
                    self.assertIn("**" + " ".join(label.split()) + "**", guide)
                self.assertIn("](deploy/README.md#cloud-lifecycle-email-contacts)", guide)
                self.assertIn(f"]({name})", (self.root / f"README.{lang}.md").read_text())

    def test_billing_guides_preserve_controls_and_report_source_changes(self):
        source = self.root / "CLOUD-BILLING-TRANSFER.md"
        english = source.read_text()
        source.write_text(english + "\n\nA new notice for the current payer.\n")
        command = self.root / "scripts/refresh-readme-i18n"
        stale = subprocess.run([command, "--check"], capture_output=True, text=True)
        self.assertEqual(stale.returncode, 1, stale.stderr)
        subprocess.run([command], capture_output=True, check=True)
        labels = re.findall(r"\*\*(.*?)\*\*", english, re.DOTALL)
        messages = re.findall(r'"([^"]+)"', english)
        for lang in ("es", "fr", "de", "pt-BR"):
            with self.subTest(lang=lang):
                name = f"CLOUD-BILLING-TRANSFER.{lang}.md"
                self.assertIn(f"{name} is stale", stale.stdout)
                self.assertIn(f"i18n/po/cloud-billing-transfer/{lang}.po is stale", stale.stdout)
                guide = (self.root / name).read_text()
                self.assertIn("A new notice for the current payer.", guide)
                for label in labels:
                    self.assertIn("**" + " ".join(label.split()) + "**", guide)
                for message in messages:
                    self.assertIn(" ".join(message.split()), guide)
                self.assertIn(f"]({name})", (self.root / f"README.{lang}.md").read_text())

    def test_rejects_catalogue_filed_under_another_language(self):
        catalogues = self.root / "i18n/po"
        shutil.copyfile(catalogues / "fr.po", catalogues / "de.po")
        readme = self.root / "README.de.md"
        original = readme.read_bytes()
        for args in ([], ["--check"]):
            with self.subTest(args=args):
                result = subprocess.run([self.root / "scripts/refresh-readme-i18n", *args],
                                        capture_output=True, text=True)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("i18n/po/de.po: expected language 'de', found 'fr'", result.stderr)
                self.assertEqual(readme.read_bytes(), original)

    def test_english_change_can_merge_before_translation(self):
        root = self.root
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

    def test_installation_fallback_preserves_localised_reader_links(self):
        source = self.root / "INSTALLING.md"
        source.write_text(source.read_text().replace(
            "The normal checksum", "The documented checksum", 1
        ))
        command = self.root / "scripts/refresh-readme-i18n"
        stale = subprocess.run([command, "--check"], capture_output=True, text=True)
        self.assertEqual(stale.returncode, 1, stale.stderr)
        updated = subprocess.run([command], check=True, capture_output=True, text=True)
        for lang, expected_anchors in (
            ("de", {"installation", "homebrew-vorschau"}),
            ("es", {"instalación", "homebrew-versión-preliminar"}),
            ("fr", {"installation", "homebrew-aperçu"}),
            ("pt-BR", {"instalação", "homebrew-prévia"}),
        ):
            with self.subTest(lang=lang):
                self.assertIn(f"i18n/po/installing/{lang}.po is stale", stale.stdout)
                self.assertIn(f"INSTALLING.{lang}.md is stale", stale.stdout)
                self.assertNotIn(f"README.{lang}.md is stale", stale.stdout)
                self.assertIn(f"{lang} needs review:", updated.stdout)
                guide = (self.root / f"INSTALLING.{lang}.md").read_text()
                self.assertIn("The documented checksum", guide)
                readme = (self.root / f"README.{lang}.md").read_text()
                self.assertIn(f"](INSTALLING.{lang}.md)", readme)
                anchors = re.findall(rf"\]\(README\.{lang}\.md#([^)]+)\)", guide)
                headings = re.findall(r"^#{1,6} (.+)$", readme, re.MULTILINE)
                slugs = {re.sub(r"[^\w -]", "", h.lower()).replace(" ", "-") for h in headings}
                self.assertEqual(set(anchors), expected_anchors)
                self.assertTrue(expected_anchors <= slugs)
        subprocess.run([command, "--check"], check=True, capture_output=True)

    def test_scripting_reference_keeps_exit_codes_and_reports_changed_meanings(self):
        command = self.root / "scripts/refresh-readme-i18n"
        source = self.root / "CLI-SCRIPTING.md"
        english = source.read_text()
        codes = re.compile(r"^\|\s*(\d+)\s*\|", re.MULTILINE)
        expected_stale = set()
        for lang in ("es", "fr", "de", "pt-BR"):
            guide = self.root / f"CLI-SCRIPTING.{lang}.md"
            self.assertIn(f"]({guide.name})", (self.root / f"README.{lang}.md").read_text())
            self.assertEqual(codes.findall(guide.read_text()), codes.findall(english))
            expected_stale.update((f"i18n/po/cli-scripting/{lang}.po", guide.name))

        # Change only the meaning of exit code 6 in the temporary English table.
        change = "An updated conflict description."
        source.write_text(re.sub(r"^\| 6 \| .*? \|$", f"| 6 | {change} |", english, flags=re.MULTILINE))
        stale = subprocess.run([command, "--check"], capture_output=True, text=True)
        self.assertEqual(stale.returncode, 1, stale.stderr)
        stale_files = {line.split(" is stale.")[0] for line in stale.stdout.splitlines() if " is stale." in line}
        self.assertEqual(stale_files, expected_stale)
        updated = subprocess.run([command], check=True, capture_output=True, text=True)
        for lang in ("es", "fr", "de", "pt-BR"):
            self.assertIn(f'{lang} needs review: "{change}"', updated.stdout)
            guide = self.root / f"CLI-SCRIPTING.{lang}.md"
            self.assertIn(f"|6|{change}|", guide.read_text())
        subprocess.run([command, "--check"], check=True, capture_output=True)

    def test_exported_template_can_initialise_a_readme_catalogue(self):
        source = self.root / "README.md"
        with source.open("a", encoding="utf-8") as readme:
            readme.write("\nA new passage for translators.\n\n```sh\nsotto example-command\n```\n")
        command = self.root / "scripts/refresh-readme-i18n"
        export = subprocess.run([command, "--readme-pot"], capture_output=True)
        self.assertEqual(export.returncode, 0, export.stderr)
        catalogue = self.root / "i18n/po/it.po"
        subprocess.run(["msginit", "--no-translator", "--no-wrap", "--locale=it", "--input=-", "-o", catalogue],
                       input=export.stdout, capture_output=True, check=True)
        text = catalogue.read_text(encoding="utf-8")
        self.assertIn('msgid "A new passage for translators."', text)
        self.assertIn("The English original is authoritative.", text)
        self.assertNotIn("sotto example-command", text)
        self.assertIn("Language: it", text)

    def test_local_history_fallback_keeps_localised_dashboard_links(self):
        source = self.root / "LOCAL-HISTORY.md"
        source.write_text(source.read_text().replace("The dashboard can show", "The dashboard lists"))
        command = self.root / "scripts/refresh-readme-i18n"
        stale = subprocess.run([command, "--check"], capture_output=True, text=True)
        self.assertEqual(stale.returncode, 1, stale.stderr)
        subprocess.run([command], capture_output=True, check=True)
        for lang, dashboard in (
            ("es", "panel-interactivo"),
            ("fr", "tableau-de-bord-interactif"),
            ("de", "interaktives-dashboard"),
            ("pt-BR", "painel-interativo"),
        ):
            with self.subTest(lang=lang):
                name = f"LOCAL-HISTORY.{lang}.md"
                self.assertIn(f"{name} is stale", stale.stdout)
                self.assertIn(f"i18n/po/local-history/{lang}.po is stale", stale.stdout)
                guide = (self.root / name).read_text()
                self.assertIn("The dashboard lists earlier versions", guide)
                self.assertIn(f"[opening the dashboard](README.{lang}.md#{dashboard})", guide)
                readme = (self.root / f"README.{lang}.md").read_text()
                self.assertIn(f"]({name})", readme)
                anchors = re.findall(rf"\]\(README\.{lang}\.md#([^)]+)\)", guide)
                self.assertEqual(len(anchors), 4)
                headings = re.findall(r"^#{1,6} (.+)$", readme, re.MULTILINE)
                slugs = {re.sub(r"[^\w -]", "", h.lower()).replace(" ", "-") for h in headings}
                self.assertTrue(set(anchors) <= slugs)

    def test_agent_guide_tracks_approval_warnings_and_task_examples(self):
        source = self.root / "AGENT-WORKFLOWS.md"
        warning = "Review the executable before approving the task."
        source.write_text(source.read_text().replace("## Security boundary", "## Security boundary\n\n" + warning)
                          .replace("timeout_seconds = 600", "timeout_seconds = 300"))
        refresh = self.root / "scripts/refresh-readme-i18n"
        stale = subprocess.run([refresh, "--check"], capture_output=True, text=True)
        self.assertEqual(stale.returncode, 1, stale.stderr)
        subprocess.run([refresh], capture_output=True, check=True)
        for lang in ("es", "fr", "de", "pt-BR"):
            with self.subTest(lang=lang):
                name = f"AGENT-WORKFLOWS.{lang}.md"
                self.assertIn(f"i18n/po/agent-workflows/{lang}.po is stale", stale.stdout)
                self.assertIn(f"{name} is stale", stale.stdout)
                guide = (self.root / name).read_text()
                self.assertIn(warning, guide)
                self.assertIn("timeout_seconds = 300", guide)
                self.assertIn(f"]({name})", (self.root / f"README.{lang}.md").read_text())
