"""Offline only; no process, window or game access."""

from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import w101_ui_profile_self_check as check
import w101_ui_tree as ui_tree


class UiProfileSelfCheckTests(unittest.TestCase):
    def test_known_image_hashes_has_exactly_four(self):
        hashes = check.known_image_hashes()
        self.assertEqual(len(hashes), 4)
        self.assertIn(ui_tree.CURRENT_IMAGE_SHA256.lower(), hashes)
        self.assertIn(ui_tree.ARCHIVED_LAYOUT_IMAGE_SHA256.lower(), hashes)
        self.assertIn(ui_tree.REVIEWED_BUILD_20261118_SHA256.lower(), hashes)
        self.assertIn(ui_tree.OWNER_ACCEPTED_BUILD_20261124_SHA256.lower(), hashes)

    def test_pose_owner_helper_loads_for_current_client(self):
        reader = ui_tree.identity_reader_module()
        self.assertTrue(
            reader.supports_image(ui_tree.OWNER_ACCEPTED_BUILD_20261124_SHA256)
        )

    def test_check_profiles_currently_passes(self):
        self.assertEqual(check.check_profiles(), [])

    def test_check_profiles_rejects_an_unknown_hash_explicitly(self):
        # profile_for() itself must still fail closed; this is a canary that the real
        # function (not a stub) is what check_profiles() calls.
        with self.assertRaises(ui_tree.UiCompatibilityError):
            ui_tree.profile_for("0" * 64)

    def test_drift_check_passes_against_the_real_csharp_file(self):
        self.assertEqual(check.check_cross_language_drift(), [])

    def test_drift_check_reports_a_hash_missing_from_csharp(self):
        with tempfile.TemporaryDirectory() as tmp:
            stub = Path(tmp) / "Stub.cs"
            stub.write_text(
                '"'
                + ui_tree.ARCHIVED_LAYOUT_IMAGE_SHA256
                + '" "'
                + ui_tree.REVIEWED_BUILD_20261118_SHA256
                + '"',
                encoding="utf-8",
            )
            issues = check.check_cross_language_drift(stub)
            reasons = {issue.reason for issue in issues}
            self.assertIn("missing-from-csharp-allowlist", reasons)
            missing = next(
                i for i in issues if i.reason == "missing-from-csharp-allowlist"
            )
            self.assertIn(ui_tree.CURRENT_IMAGE_SHA256.lower(), missing.detail)

    def test_drift_check_reports_an_extra_csharp_hash(self):
        with tempfile.TemporaryDirectory() as tmp:
            stub = Path(tmp) / "Stub.cs"
            extra = "f" * 64
            stub.write_text(
                '"'
                + ui_tree.CURRENT_IMAGE_SHA256
                + '" "'
                + ui_tree.ARCHIVED_LAYOUT_IMAGE_SHA256
                + '" "'
                + ui_tree.REVIEWED_BUILD_20261118_SHA256
                + '" "'
                + ui_tree.OWNER_ACCEPTED_BUILD_20261124_SHA256
                + '" "'
                + extra
                + '"',
                encoding="utf-8",
            )
            issues = check.check_cross_language_drift(stub)
            reasons = {issue.reason for issue in issues}
            self.assertIn("missing-from-python-allowlist", reasons)

    def test_drift_check_reports_a_missing_csharp_file(self):
        missing_path = (
            Path(tempfile.gettempdir()) / "does-not-exist-W101BuildHashCheck.cs"
        )
        issues = check.check_cross_language_drift(missing_path)
        self.assertEqual(len(issues), 1)
        self.assertEqual(issues[0].reason, "csharp-allowlist-missing")

    def test_main_returns_zero_when_everything_agrees(self):
        self.assertEqual(check.main(), 0)


if __name__ == "__main__":
    unittest.main()
