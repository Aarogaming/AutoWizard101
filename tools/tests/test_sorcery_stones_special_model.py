"""Offline parity tests for the independent Sorcery Stones model."""

import json
from pathlib import Path
import sys
import unittest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
from sorcery_stones_special_model import generate  # noqa: E402

FIXTURE = (
    ROOT
    / "ProjectMaelstrom"
    / "ProjectMaelstrom.Tests"
    / "TestData"
    / "SorceryStones"
    / "special-cases.json"
)


class SorceryStonesSpecialModelTests(unittest.TestCase):
    def test_generate_is_deterministic(self):
        first = generate(2026, 8)
        self.assertEqual(first, generate(2026, 8))
        self.assertNotEqual(first, generate(2027, 8))
        self.assertEqual(8, len(first))

    def test_generated_cases_match_native_fixture(self):
        expected = json.loads(FIXTURE.read_text(encoding="utf-8"))
        self.assertEqual(400, len(expected))
        self.assertEqual(expected, generate(2026, 400))


if __name__ == "__main__":
    unittest.main()
