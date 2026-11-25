"""Replay acceptance gates exercised with saved fixtures and no game process."""

import io
from contextlib import redirect_stdout
from pathlib import Path
import shutil
import sys
import tempfile
import unittest

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))

from check_core_pack_contract_gates import main


class PackReplayGateTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.pack = Path(temporary.name)
        fixtures = TOOLS / "fixtures" / "game_packs"
        for source in (
            fixtures / "potion-motion" / "pack.json",
            fixtures / "potion-motion" / "expected.json",
            fixtures / "session.json",
            fixtures / "events.jsonl",
        ):
            shutil.copyfile(source, self.pack / source.name)

    def run_gate(self, *args):
        output = io.StringIO()
        with redirect_stdout(output):
            exit_code = main([str(self.pack), *args])
        return exit_code, output.getvalue()

    def test_expected_proposals_are_compared(self):
        code, output = self.run_gate("--expect", str(self.pack / "expected.json"))
        self.assertEqual(code, 0, output)
        self.assertRegex(output, r"G2_synthetic_fixture_tests\s+PASS")
        self.assertRegex(output, r"G3_recorded_replay\s+PASS")
        self.assertRegex(output, r"G4_live_qualification\s+SKIP")

    def test_unexpected_proposal_fails_the_gate(self):
        (self.pack / "expected.json").write_text("[]", encoding="utf-8")
        code, output = self.run_gate("--expect", str(self.pack / "expected.json"))
        self.assertEqual(code, 1, output)
        self.assertRegex(output, r"G2_synthetic_fixture_tests\s+FAIL")
        self.assertRegex(output, r"G3_recorded_replay\s+FAIL")

    def test_invalid_session_fails_the_gate(self):
        (self.pack / "session.json").write_text('{"malformed":true}', encoding="utf-8")
        code, output = self.run_gate()
        self.assertEqual(code, 1, output)
        self.assertRegex(output, r"G3_recorded_replay\s+FAIL")

    def test_missing_session_is_skipped_unless_replay_was_requested(self):
        (self.pack / "session.json").unlink()
        code, output = self.run_gate()
        self.assertEqual(code, 0, output)
        self.assertRegex(output, r"G3_recorded_replay\s+SKIP")
        code, output = self.run_gate("--expect", str(self.pack / "expected.json"))
        self.assertEqual(code, 1, output)
        self.assertRegex(output, r"G3_recorded_replay\s+FAIL")


if __name__ == "__main__":
    unittest.main()
