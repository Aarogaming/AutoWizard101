"""Synthetic decompile text only; no live Ghidra project or game access."""

from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import w101_build_diff as diff


def function(cls, method, address, body="  return 1;\n"):
    return f"// --- {cls}::{method} @ {address}  sig=undefined8 {method}(void) ---\n\n{body}\n\n"


class BuildDiffTests(unittest.TestCase):
    def test_identical_function_at_a_new_address_is_matched(self):
        old = function(
            "GraphicalSpell",
            "GetTemplateId",
            "141b04a30",
            "  return *(int*)(this + 0x78);\n",
        )
        new = function(
            "GraphicalSpell",
            "GetTemplateId",
            "141c05b40",
            "  return *(int*)(this + 0x78);\n",
        )
        findings = diff.diff_builds(old, new)
        self.assertEqual(len(findings), 1)
        self.assertEqual(findings[0].classification, "matched")
        self.assertEqual(findings[0].old_address, "141b04a30")
        self.assertEqual(findings[0].new_address, "141c05b40")

    def test_a_changed_offset_is_a_candidate_not_trusted(self):
        old = function(
            "GraphicalSpell",
            "GetTemplateId",
            "141b04a30",
            "  return *(int*)(this + 0x78);\n",
        )
        new = function(
            "GraphicalSpell",
            "GetTemplateId",
            "141c05b40",
            "  return *(int*)(this + 0x7c);\n",
        )
        findings = diff.diff_builds(old, new)
        self.assertEqual(findings[0].classification, "candidate")
        self.assertIn("not yet trusted", findings[0].detail)

    def test_a_removed_function_is_flagged(self):
        old = function("GraphicalSpell", "GetTemplateId", "141b04a30")
        new = function("GraphicalSpell", "SomethingElse", "141c05b40")
        findings = diff.diff_builds(old, new)
        classifications = {f.classification for f in findings}
        self.assertIn("removed", classifications)
        self.assertIn("added", classifications)
        removed = next(f for f in findings if f.classification == "removed")
        self.assertEqual(removed.method_name, "GetTemplateId")
        self.assertIsNone(removed.new_address)

    def test_an_added_function_is_informational_not_blocking(self):
        old = function("GraphicalSpell", "GetTemplateId", "141b04a30")
        new = old + function("GraphicalSpell", "NewMethod", "141c09999")
        findings = diff.diff_builds(old, new)
        self.assertEqual(diff.summarize(findings), {"matched": 1, "added": 1})
        self.assertEqual(diff.needs_investigation(findings), [])

    def test_multiple_functions_are_each_classified_independently(self):
        old = (
            function("A", "Unchanged", "1000000", "  return 1;\n")
            + function("A", "Changed", "2000000", "  return *(int*)(this + 4);\n")
            + function("A", "Removed", "3000000")
        )
        new = (
            function("A", "Unchanged", "1500000", "  return 1;\n")
            + function("A", "Changed", "2500000", "  return *(int*)(this + 8);\n")
            + function("A", "Added", "4000000")
        )
        findings = diff.diff_builds(old, new)
        self.assertEqual(
            diff.summarize(findings),
            {"matched": 1, "candidate": 1, "removed": 1, "added": 1},
        )

    def test_matched_keys_returns_exactly_the_matched_pairs(self):
        old = function("A", "Stable", "1000000") + function(
            "A", "Moved", "2000000", "  return *(int*)(this+0x10);\n"
        )
        new = function("A", "Stable", "9000000") + function(
            "A", "Moved", "2000000", "  return *(int*)(this+0x20);\n"
        )
        findings = diff.diff_builds(old, new)
        self.assertEqual(diff.matched_keys(findings), {("A", "Stable")})

    def test_needs_investigation_excludes_matched_and_added(self):
        old = function("A", "Stable", "1000000") + function("A", "Gone", "2000000")
        new = function("A", "Stable", "1000000") + function("A", "Fresh", "3000000")
        findings = diff.diff_builds(old, new)
        pending = diff.needs_investigation(findings)
        self.assertEqual({f.classification for f in pending}, {"removed"})

    def test_address_normalization_ignores_short_offset_literals(self):
        # 0x1A4 and 252 are the kind of real field offsets this project cares about and
        # must never be normalized away -- only long (6+ hex digit) address-shaped
        # literals should be stripped.
        old = function(
            "A", "Field", "1000000", "  return *(int*)(this + 0x1A4) + 252;\n"
        )
        new = function(
            "A", "Field", "9999999", "  return *(int*)(this + 0x1A4) + 252;\n"
        )
        findings = diff.diff_builds(old, new)
        self.assertEqual(findings[0].classification, "matched")

        new_changed = function(
            "A", "Field", "9999999", "  return *(int*)(this + 0x1A8) + 252;\n"
        )
        findings_changed = diff.diff_builds(old, new_changed)
        self.assertEqual(findings_changed[0].classification, "candidate")

    def test_duplicate_header_keeps_the_first_occurrence(self):
        text = function("A", "Dup", "1000000", "  return 1;\n") + function(
            "A", "Dup", "2000000", "  return 2;\n"
        )
        parsed = diff.parse_decompile(text)
        self.assertEqual(len(parsed), 1)
        self.assertEqual(parsed[("A", "Dup")].address, "1000000")

    def test_msvc_backtick_names_are_not_folded_into_the_previous_function(self):
        def export(second: str) -> str:
            return function("TMPCT", "Init", "1000000", "  return 1;\n") + function(
                "TMPCT", "`scalar_deleting_destructor'", "2000000", second
            )

        findings = diff.diff_builds(export("  return 2;\n"), export("  return 3;\n"))
        self.assertEqual(
            [(f.method_name, f.classification) for f in findings],
            [("Init", "matched"), ("`scalar_deleting_destructor'", "candidate")],
        )

    def test_a_change_in_any_duplicate_copy_is_not_matched(self):
        def pair(second: str, order: bool = False) -> str:
            copies = [
                function("A", "Dup", "1000000", "  return 1;\n"),
                function("A", "Dup", "2000000", second),
            ]
            return "".join(reversed(copies) if order else copies)

        old = pair("  return 2;\n")
        same = diff.diff_builds(old, pair("  return 2;\n", order=True))
        self.assertEqual([f.classification for f in same], ["matched"])
        changed = diff.diff_builds(old, pair("  return 3;\n"))
        self.assertEqual([f.classification for f in changed], ["candidate"])
        dropped = diff.diff_builds(
            old, function("A", "Dup", "1000000", "  return 1;\n")
        )
        self.assertEqual([f.classification for f in dropped], ["candidate"])

    def test_main_returns_nonzero_when_investigation_is_needed(self, tmp_path=None):
        import tempfile

        with tempfile.TemporaryDirectory() as tmp:
            old_path = Path(tmp) / "old.c"
            new_path = Path(tmp) / "new.c"
            old_path.write_text(
                function("A", "Changed", "1000000", "  return 1;\n"), encoding="utf-8"
            )
            new_path.write_text(
                function("A", "Changed", "2000000", "  return 2;\n"), encoding="utf-8"
            )
            self.assertEqual(diff.main(str(old_path), str(new_path)), 1)

    def test_main_returns_zero_when_everything_matches(self):
        import tempfile

        with tempfile.TemporaryDirectory() as tmp:
            old_path = Path(tmp) / "old.c"
            new_path = Path(tmp) / "new.c"
            body = function("A", "Stable", "1000000", "  return 1;\n")
            old_path.write_text(body, encoding="utf-8")
            new_path.write_text(body, encoding="utf-8")
            self.assertEqual(diff.main(str(old_path), str(new_path)), 0)


if __name__ == "__main__":
    unittest.main()
