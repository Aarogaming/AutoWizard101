"""Read-only desktop package manifest checker tests."""

from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from check_desktop_package import check  # noqa: E402


class DesktopPackageTests(unittest.TestCase):
    def test_parses_explicit_list_and_reports_gaps(self):
        with tempfile.TemporaryDirectory() as tmp:
            script = Path(tmp) / "build.ps1"
            script.write_text(
                "$tools = Join-Path $release 'tools'\n"
                "foreach ($name in @('game_packs.py', 'game_data.py')) {\n"
                '  Copy-Item -LiteralPath (Join-Path $repo "tools/$name") -Destination $tools\n}\n',
                encoding="utf-8",
            )
            result = check(script)
            self.assertEqual(
                result["packaged_tools"], ["game_data.py", "game_packs.py"]
            )
            self.assertEqual(result["missing_files"], [])
            self.assertTrue(result["absent_required"])
            self.assertTrue(
                any(
                    item["tool"] == "post_patch_gate.py"
                    for item in result["absent_required"]
                )
            )

    def test_missing_list_fails_closed(self):
        with tempfile.TemporaryDirectory() as tmp:
            script = Path(tmp) / "bad.ps1"
            script.write_text("Write-Output 'no list'\n", encoding="utf-8")
            with self.assertRaises(ValueError):
                check(script)

    def test_real_build_script(self):
        script = Path(__file__).resolve().parents[2] / "scripts" / "build_desktop.ps1"
        result = check(script)
        self.assertIn("game_pack_workshop.py", result["packaged_tools"])
        self.assertEqual(result["missing_files"], [])
        self.assertTrue(
            any(
                item["tool"] == "check_core_pack_contract_gates.py"
                for item in result["absent_required"]
            )
        )


if __name__ == "__main__":
    unittest.main()
