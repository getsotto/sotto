"""README i18n checker behaviour; the shipped translations are fixtures."""

import importlib.machinery
import importlib.util
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
LOADER = importlib.machinery.SourceFileLoader(
    "readme_i18n", str(ROOT / "scripts/check-readme-i18n")
)
SPEC = importlib.util.spec_from_loader(LOADER.name, LOADER)
checker = importlib.util.module_from_spec(SPEC)
LOADER.exec_module(checker)

SOURCE = """# Title

Text with `sotto init` and a [link](docs/CLI.md) plus https://example.com/x.

```sh
sotto init   # comment
```

## Section

| A | B |
| --- | --- |
| c | d |

> [!WARNING]
> Careful.

[en](README.md) | [es](README.es.md)
"""

TRANSLATION = SOURCE.replace("# Title", "# Título").replace(
    "Text with", "Texto con"
)


class HelperTest(unittest.TestCase):
    def test_agent_guides_link_to_the_matching_scripting_guide(self):
        for locale in ("de", "es", "fr", "pt-BR"):
            with self.subTest(locale=locale):
                self.assertEqual(
                    checker.localise_links("[CLI](CLI-SCRIPTING.md)", f"AGENT-WORKFLOWS.{locale}.md"),
                    f"[CLI](CLI-SCRIPTING.{locale}.md)",
                )

    def test_installation_link_mapping_preserves_examples_and_english_links(self):
        link = "[guide](INSTALLING.md)"
        examples = f"\n\n`{link}`\n\n```md\n{link}\n```"
        self.assertEqual(checker.localise_links(link + examples, "README.es.md"),
                         "[guide](INSTALLING.es.md)" + examples)
        self.assertEqual(checker.localise_links(link + examples, "README.md"), link + examples)

    def test_installation_link_to_wrong_readme_section_fails(self):
        errors = checker.check_translation(
            "[Install](README.md#install)", "[Instalación](README.es.md#otro)",
            "INSTALLING.es.md", "INSTALLING.md",
        )
        self.assertIn("INSTALLING.es.md: link destinations differ from INSTALLING.md", errors)

    def test_identical_translation_passes(self):
        self.assertEqual(checker.check_translation(SOURCE, TRANSLATION, "T"), [])

    def test_changed_code_block_fails(self):
        bad = TRANSLATION.replace(
            "sotto init   # comment",
            "sotto init   # comentario",
        )
        errors = checker.check_translation(SOURCE, bad, "T")
        self.assertTrue(any("code blocks" in e for e in errors))

    def test_translated_command_fails(self):
        bad = TRANSLATION.replace("`sotto init`", "`sotto inicio`", 1)
        errors = checker.check_translation(SOURCE, bad, "T")
        self.assertTrue(any("inline code" in e for e in errors))

    def test_extra_code_span_fails(self):
        bad = TRANSLATION.replace("Texto con", "Texto `nuevo` con")
        errors = checker.check_translation(SOURCE, bad, "T")
        self.assertTrue(any("inline code" in e for e in errors))

    def test_changed_url_fails(self):
        bad = TRANSLATION.replace(
            "https://example.com/x",
            "https://example.com/y",
        )
        errors = checker.check_translation(SOURCE, bad, "T")
        self.assertTrue(any("URLs" in e for e in errors))

    def test_changed_destination_fails(self):
        bad = TRANSLATION.replace("docs/CLI.md", "docs/AUTRE.md")
        errors = checker.check_translation(SOURCE, bad, "T")
        self.assertTrue(any("destinations" in e for e in errors))

    def test_fragment_and_nav_links_ignored(self):
        text = SOURCE + (
            "\n[en](README.md) | [es](README.es.md) | [Sec](#sección)\n"
        )
        self.assertEqual(
            checker.link_destinations(text),
            checker.link_destinations(SOURCE),
        )

    def test_important_downgraded_to_tip_fails(self):
        source = SOURCE.replace("[!WARNING]", "[!IMPORTANT]")
        tip = source.replace("[!IMPORTANT]", "[!TIP]")
        self.assertEqual(checker.check_translation(source, source, "T"), [])
        errors = checker.check_translation(source, tip, "T")
        self.assertEqual(len(errors), 1, errors)
        self.assertIn("[!IMPORTANT] 1 in README.md vs 0 in T", errors[0])
        restored = tip.replace("[!TIP]", "[!IMPORTANT]")
        self.assertEqual(checker.check_translation(source, restored, "T"), [])

    def test_changed_heading_structure_fails(self):
        bad = TRANSLATION.replace("## Section", "### Section")
        errors = checker.check_translation(SOURCE, bad, "T")
        self.assertTrue(any("heading" in e for e in errors))

    def test_merged_table_cells_fail(self):
        # Removing one separator leaves both pieces of text in the first column and the
        # second blank. The number of rows starting with a pipe is unchanged, so counting
        # rows alone lets that translation through.
        bad = TRANSLATION.replace("| c | d |", "| c  d |")
        errors = checker.check_translation(SOURCE, bad, "T")
        self.assertTrue(any("cells" in e for e in errors), errors)

    def test_extra_cell_separator_fails(self):
        bad = TRANSLATION.replace("| c | d |", "| c | d | e |")
        errors = checker.check_translation(SOURCE, bad, "T")
        self.assertTrue(any("cells" in e for e in errors), errors)

    def test_escaped_pipe_inside_a_cell_is_not_a_separator(self):
        source = "| A | B |\n| --- | --- |\n| `a|b` | x \\| y |\n"
        self.assertEqual(checker.tables(source), [[2, 2, 2]])
        translated = "| Ä | B |\n| --- | --- |\n| `a|b` | z \\| w |\n"
        self.assertEqual(checker.tables(translated), checker.tables(source))

    def test_dropped_table_row_fails(self):
        bad = TRANSLATION.replace("| c | d |\n", "")
        errors = checker.check_translation(SOURCE, bad, "T")
        self.assertTrue(any("table" in e for e in errors))

    def test_missing_backlink_fails(self):
        bad = TRANSLATION.replace("(README.md)", "(readme.md)")
        errors = [
            e for e in checker.check_translation(SOURCE, bad, "T")
            if "back" in e
        ]
        self.assertEqual(len(errors), 1)

    def test_unclosed_fence_raises(self):
        with self.assertRaises(ValueError):
            checker.fenced_blocks("```sh\nnever closed\n")


class MissingGuideTest(unittest.TestCase):
    """A guide linked from every README must exist."""

    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.tmp)
        for path in ROOT.rglob("*.md"):
            destination = self.tmp / path.relative_to(ROOT)
            destination.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(path, destination)
        for name in (checker.SOURCE,) + checker.TRANSLATIONS:
            text = (ROOT / name).read_text(encoding="utf-8")
            (self.tmp / name).write_text(text + "\n[Guide](MISSING-GUIDE.md#setup)\n", encoding="utf-8")

    def test_missing_guide_names_each_readme_and_path(self):
        errors = checker.check_root(self.tmp)
        for name in (checker.SOURCE,) + checker.TRANSLATIONS:
            self.assertIn(f"{name}: linked guide not found: MISSING-GUIDE.md", errors)

    def test_command_exits_nonzero_for_missing_guide(self):
        out = subprocess.run(
            [sys.executable, str(ROOT / "scripts/check-readme-i18n"), "--root", str(self.tmp)],
            capture_output=True, text=True,
        )
        self.assertEqual(out.returncode, 1)
        self.assertIn("README.fr.md: linked guide not found: MISSING-GUIDE.md", out.stdout)

    def test_creating_the_guide_passes_again(self):
        self.assertNotEqual(checker.check_root(self.tmp), [])
        (self.tmp / "MISSING-GUIDE.md").write_text("# Guide\n", encoding="utf-8")
        self.assertEqual(checker.check_root(self.tmp), [])

    def test_links_in_fences_urls_and_fragments_are_ignored(self):
        text = "[a](https://example.com/x.md) [b](#top)\n```md\n[c](nope.md)\n```\n"
        self.assertEqual(checker.missing_local_guides(text, self.tmp), [])

    def test_inline_code_and_percent_encoding(self):
        (self.tmp / "my g.md").write_text("x", encoding="utf-8")
        text = "`[a](nope.md)` [b](my%20g.md)"
        self.assertEqual(checker.missing_local_guides(text, self.tmp), [])

    def test_fragment_is_stripped_before_checking(self):
        (self.tmp / "docs").mkdir(exist_ok=True)
        (self.tmp / "docs/guide.md").write_text("x", encoding="utf-8")
        self.assertEqual(checker.missing_local_guides("[g](docs/guide.md#setup)", self.tmp), [])


class UnclosedFenceTest(unittest.TestCase):
    """An unmatched fence is a validation message, not a traceback."""

    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.tmp)
        for path in ROOT.rglob("*.md"):
            destination = self.tmp / path.relative_to(ROOT)
            destination.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(path, destination)
        self.assertEqual(checker.check_root(self.tmp), [])

    def append_fence(self, name):
        path = self.tmp / name
        text = path.read_text(encoding="utf-8")
        path.write_text(text + "\n```\n", encoding="utf-8")
        return len(text.splitlines()) + 2

    def test_fence_error_reports_line_number(self):
        with self.assertRaisesRegex(ValueError, "opened on line 2"):
            checker.fenced_blocks("text\n```sh\nnever closed\n")

    def test_unclosed_fence_in_translation_names_file_and_line(self):
        line = self.append_fence("README.fr.md")
        self.assertEqual(
            checker.check_root(self.tmp),
            [f"README.fr.md: unclosed fenced code block opened on line {line}"],
        )

    def test_unclosed_fence_in_source_names_file_and_line(self):
        line = self.append_fence("README.md")
        self.assertEqual(
            checker.check_root(self.tmp),
            [f"README.md: unclosed fenced code block opened on line {line}"],
        )

    def test_command_exits_nonzero_without_traceback(self):
        self.append_fence("README.fr.md")
        out = subprocess.run(
            [sys.executable, str(ROOT / "scripts/check-readme-i18n"), "--root", str(self.tmp)],
            capture_output=True, text=True,
        )
        self.assertEqual(out.returncode, 1)
        self.assertIn("README.fr.md: unclosed fenced code block opened on line", out.stdout)
        self.assertNotIn("Traceback", out.stdout + out.stderr)

    def test_closing_the_fence_passes_again(self):
        self.append_fence("README.de.md")
        self.assertNotEqual(checker.check_root(self.tmp), [])
        shutil.copy(ROOT / "README.de.md", self.tmp / "README.de.md")
        self.assertEqual(checker.check_root(self.tmp), [])


class NonUtf8Test(unittest.TestCase):
    """A legacy-encoded README is named in the report, not a traceback."""

    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.tmp)
        for path in ROOT.rglob("*.md"):
            destination = self.tmp / path.relative_to(ROOT)
            destination.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(path, destination)
        self.assertEqual(checker.check_root(self.tmp), [])

    def test_cp1252_translation_names_file_and_utf8(self):
        path = self.tmp / "README.fr.md"
        path.write_bytes(path.read_bytes() + "café\n".encode("cp1252"))
        errors = checker.check_root(self.tmp)
        self.assertEqual(len(errors), 1)
        self.assertIn("README.fr.md: not valid UTF-8", errors[0])
        self.assertIn("save the file as UTF-8", errors[0])

    def test_cp1252_source_names_file_and_stops(self):
        path = self.tmp / checker.SOURCE
        path.write_bytes(path.read_bytes() + "café\n".encode("cp1252"))
        errors = checker.check_root(self.tmp)
        self.assertEqual(len(errors), 1)
        self.assertIn(f"{checker.SOURCE}: not valid UTF-8", errors[0])
        self.assertIn("save the file as UTF-8", errors[0])


class RepoTest(unittest.TestCase):
    def test_shipped_translations_in_sync(self):
        self.assertEqual(checker.check_root(ROOT), [])

    def test_source_links_every_translation(self):
        source = (ROOT / "README.md").read_text(encoding="utf-8")
        first_line = source.splitlines()[0]

        for name in checker.TRANSLATIONS:
            self.assertIn(f"]({name})", first_line)

    def test_missing_nav_link_in_translation_fails(self):
        nav = " | ".join(
            f"[{name}]({name})" for name in checker.NAV_FILES
        )
        fixture = f"{nav}\n\n# Title\n"

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)

            for name in checker.NAV_FILES:
                (root / name).write_text(fixture, encoding="utf-8")

            french = root / "README.fr.md"
            text = french.read_text(encoding="utf-8")
            text = text.replace(
                "[README.de.md](README.de.md)", "", 1
            )
            french.write_text(text, encoding="utf-8")

            errors = checker.check_root(root)

        self.assertIn(
            "README.fr.md: missing nav link to README.de.md",
            errors,
        )


if __name__ == "__main__":
    unittest.main()
