"""G11 authoring flow exercised with saved fixtures and no game process."""

import io
from contextlib import redirect_stdout, redirect_stderr
from pathlib import Path
import shutil
import sys
import tempfile
import unittest

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))

from pack_authoring_flow import main


class PackAuthoringFlowTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.pack = self.root / "fixture-pack"
        self.pack.mkdir()
        fixtures = TOOLS / "fixtures" / "game_packs"
        for source in (
            fixtures / "potion-motion" / "pack.json",
            fixtures / "potion-motion" / "expected.json",
            fixtures / "session.json",
            fixtures / "events.jsonl",
        ):
            shutil.copyfile(source, self.pack / source.name)

    def run_flow(self, *args):
        output, errors = io.StringIO(), io.StringIO()
        with redirect_stdout(output), redirect_stderr(errors):
            code = main(list(args))
        return code, output.getvalue(), errors.getvalue()

    def test_guide_lists_every_flow_step(self):
        code, output, _ = self.run_flow("guide")
        self.assertEqual(code, 0)
        for step in (
            "Game library",
            "Attach/observe",
            "Record",
            "Review/label",
            "Draft pack",
            "Test on a separate session",
            "Inspect results",
            "Live qualification",
        ):
            self.assertIn(step, output)

    def test_new_creates_immutable_draft_and_points_to_check(self):
        library = self.root / "library"
        code, output, _ = self.run_flow(
            "new", "my-pack", "My pack", "my-game", "--library", str(library)
        )
        self.assertEqual(code, 0)
        self.assertTrue((library / "my-pack" / "0.1.0" / "pack.json").is_file())
        self.assertIn("pack_authoring_flow.py check", output)
        code, _, errors = self.run_flow(
            "new", "my-pack", "My pack", "my-game", "--library", str(library)
        )
        self.assertEqual(code, 2)  # immutable versions: no overwrite
        self.assertIn("already exists", errors)

    def test_new_rejects_invalid_id(self):
        code, _, errors = self.run_flow(
            "new", "Bad ID!", "Title", "game", "--library", str(self.root / "lib")
        )
        self.assertEqual(code, 2)
        self.assertIn("ERROR", errors)

    def test_check_passes_gates_and_gives_next_step(self):
        code, output, _ = self.run_flow(
            "check", str(self.pack), "--expect", str(self.pack / "expected.json")
        )
        self.assertEqual(code, 0, output)
        self.assertIn("G1_static_dump_audit", output)
        self.assertIn("G4_live_qualification", output)
        self.assertIn("Offline gates passed", output)

    def test_check_failure_gives_repair_guidance(self):
        (self.pack / "expected.json").write_text("[]", encoding="utf-8")
        code, output, _ = self.run_flow(
            "check", str(self.pack), "--expect", str(self.pack / "expected.json")
        )
        self.assertEqual(code, 1)
        self.assertIn("Offline gates failed", output)


if __name__ == "__main__":
    unittest.main()
