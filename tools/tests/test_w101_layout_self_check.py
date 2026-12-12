"""Offline only; no process, window or game access."""

from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import w101_layout_self_check as check
from w101_combat_reader import _Layout, _LAYOUTS


class LayoutSelfCheckTests(unittest.TestCase):
    def test_every_reviewed_layout_currently_passes(self):
        results = check.check_all_layouts()
        self.assertEqual(set(results), set(_LAYOUTS))
        for layout_id, issues in results.items():
            self.assertEqual(issues, [], f"{layout_id}: {issues}")

    def test_duplicate_offset_is_caught(self):
        broken = _Layout(100, 100, None, 200, 300, 400, 500, 600, False)
        issues = check.check_layout("broken", broken)
        reasons = {issue.reason for issue in issues}
        self.assertIn("duplicate-offset", reasons)
        duplicate = next(i for i in issues if i.reason == "duplicate-offset")
        self.assertIn("spell_pointer", duplicate.detail)
        self.assertIn("grayed", duplicate.detail)

    def test_negative_offset_is_caught(self):
        broken = _Layout(-5, 100, None, 200, 300, 400, 500, 600, False)
        issues = check.check_layout("broken", broken)
        self.assertEqual(
            [i for i in issues if i.reason == "negative-offset"][0].detail,
            "spell_pointer=-5",
        )

    def test_offset_past_read_budget_is_caught(self):
        broken = _Layout(70000, 100, None, 200, 300, 400, 500, 600, False)
        issues = check.check_layout("broken", broken)
        reasons = {issue.reason for issue in issues}
        self.assertIn("offset-exceeds-read-budget", reasons)

    def test_none_checked_field_is_not_flagged_as_an_offset(self):
        # "archived-wizwalker" has checked=None; that must not read as offset 0 or be
        # compared against anything else.
        issues = check.check_layout(
            "archived-wizwalker", _LAYOUTS["archived-wizwalker"]
        )
        self.assertEqual(issues, [])

    def test_pip_pointer_flag_is_never_treated_as_an_offset(self):
        offsets = dict(check._offsets(_LAYOUTS["deimos-development-df2283f"]))
        self.assertNotIn("pip_pointer", offsets)

    def test_main_returns_nonzero_on_a_broken_layout(self):
        original = dict(check._LAYOUTS)
        check._LAYOUTS["broken-for-test"] = _Layout(1, 1, None, 2, 3, 4, 5, 6, False)
        try:
            self.assertEqual(check.main(), 1)
        finally:
            check._LAYOUTS.clear()
            check._LAYOUTS.update(original)

    def test_main_returns_zero_when_every_layout_passes(self):
        self.assertEqual(check.main(), 0)


if __name__ == "__main__":
    unittest.main()
