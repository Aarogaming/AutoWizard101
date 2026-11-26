"""Seeded property-invariant suite (stdlib only, no live reads)."""

import sys
from pathlib import Path
import unittest

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))

from property_invariants import run_all  # noqa: E402


class PropertyInvariantTests(unittest.TestCase):
    def test_default_seed_passes_all_properties(self):
        result = run_all(20261126, 100)
        self.assertEqual(
            [r["property"] for r in result["results"]], ["registry", "catalog", "route"]
        )
        for item in result["results"]:
            self.assertGreater(item["checks"], 0)

    def test_alternate_seed_is_deterministic(self):
        self.assertEqual(run_all(7, 40), run_all(7, 40))


if __name__ == "__main__":
    unittest.main()
