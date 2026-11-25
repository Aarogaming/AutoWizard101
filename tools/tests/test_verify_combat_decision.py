"""M4 join: engine decision cross-checked against a reader observation (offline)."""

import io
import json
from contextlib import redirect_stdout, redirect_stderr
from pathlib import Path
import sys
import tempfile
import unittest

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))

from verify_combat_decision import main, normalize_decision, verify


def observation(cards):
    return {
        "schemaVersion": 1,
        "layoutId": "deimos-development-df2283f",
        "qualification": "source-layout-only",
        "metadataQualified": False,
        "phase": "planning",
        "round": 3,
        "cards": cards,
        "participants": [],
        "rejected": [],
    }


def card(index, name, castable=True):
    return {
        "controlIndex": index,
        "templateName": name,
        "spellType": "Attack",
        "castableCandidate": castable,
        "grayedCandidate": not castable,
        "selected": None,
    }


class NormalizeDecisionTests(unittest.TestCase):
    def test_rust_shape(self):
        self.assertEqual(
            normalize_decision({"slot_index": 2, "spell_name": "Firecat"}),
            {"slot": 2, "name": "Firecat"},
        )

    def test_csharp_shape(self):
        self.assertEqual(
            normalize_decision(
                {
                    "ActionType": "LethalStrike",
                    "PrimaryCard": {"Name": "Firecat", "HandIndex": 1},
                }
            ),
            {"slot": 1, "name": "Firecat"},
        )

    def test_missing_or_invalid_fields_rejected(self):
        with self.assertRaises(ValueError):
            normalize_decision({"slot_index": -1, "spell_name": "Firecat"})
        with self.assertRaises(ValueError):
            normalize_decision({"foo": 1})
        with self.assertRaises(ValueError):
            normalize_decision("not-a-dict")


class VerifyTests(unittest.TestCase):
    def test_matching_decision_passes(self):
        verdict = verify(
            observation([card(0, "Firecat"), card(1, "Fire Elf")]),
            normalize_decision({"slot_index": 0, "spell_name": "Firecat"}),
        )
        self.assertTrue(verdict["ok"], verdict)
        self.assertEqual(
            [c["check"] for c in verdict["checks"]],
            [
                "observation_has_cards",
                "qualification_present",
                "slot_observed",
                "name_match",
                "castable",
            ],
        )

    def test_name_mismatch_fails(self):
        verdict = verify(
            observation([card(0, "Firecat")]),
            normalize_decision({"slot_index": 0, "spell_name": "Scorpion"}),
        )
        self.assertFalse(verdict["ok"])
        failed = {c["check"] for c in verdict["checks"] if not c["ok"]}
        self.assertEqual(failed, {"name_match"})

    def test_unobserved_slot_fails(self):
        verdict = verify(
            observation([card(0, "Firecat")]),
            normalize_decision({"slot_index": 5, "spell_name": "Firecat"}),
        )
        self.assertFalse(verdict["ok"])
        failed = {c["check"] for c in verdict["checks"] if not c["ok"]}
        self.assertEqual(failed, {"slot_observed", "name_match", "castable"})

    def test_uncastable_card_fails_only_castable(self):
        verdict = verify(
            observation([card(0, "Firecat", castable=False)]),
            normalize_decision({"slot_index": 0, "spell_name": "Firecat"}),
        )
        self.assertFalse(verdict["ok"])
        failed = {c["check"] for c in verdict["checks"] if not c["ok"]}
        self.assertEqual(failed, {"castable"})

    def test_empty_observation_fails(self):
        verdict = verify(
            observation([]),
            normalize_decision({"slot_index": 0, "spell_name": "Firecat"}),
        )
        self.assertFalse(verdict["ok"])


class CliTests(unittest.TestCase):
    def _run(self, observation_doc, decision_doc):
        with tempfile.TemporaryDirectory() as tmp:
            obs = Path(tmp) / "obs.json"
            dec = Path(tmp) / "dec.json"
            obs.write_text(json.dumps(observation_doc), encoding="utf-8")
            dec.write_text(json.dumps(decision_doc), encoding="utf-8")
            out, err = io.StringIO(), io.StringIO()
            with redirect_stdout(out), redirect_stderr(err):
                code = main(["--observation", str(obs), "--decision", str(dec)])
            return code, out.getvalue(), err.getvalue()

    def test_pass_exit_zero(self):
        code, out, _ = self._run(
            observation([card(0, "Firecat")]),
            {"slot_index": 0, "spell_name": "Firecat"},
        )
        self.assertEqual(code, 0)
        self.assertTrue(json.loads(out)["ok"])

    def test_fail_exit_one(self):
        code, out, _ = self._run(
            observation([card(0, "Firecat")]),
            {"slot_index": 0, "spell_name": "Scorpion"},
        )
        self.assertEqual(code, 1)
        self.assertFalse(json.loads(out)["ok"])

    def test_bad_input_exit_two(self):
        with tempfile.TemporaryDirectory() as tmp:
            obs = Path(tmp) / "obs.json"
            obs.write_text("{not json", encoding="utf-8")
            dec = Path(tmp) / "dec.json"
            dec.write_text("{}", encoding="utf-8")
            err = io.StringIO()
            with redirect_stderr(err):
                code = main(["--observation", str(obs), "--decision", str(dec)])
            self.assertEqual(code, 2)
            self.assertIn("ERROR", err.getvalue())


if __name__ == "__main__":
    unittest.main()
