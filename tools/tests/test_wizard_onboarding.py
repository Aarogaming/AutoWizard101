"""wizard onboarding auto-populate tests (synthetic reviewed data; no live)."""

import json
from pathlib import Path
import sys
import tempfile
import unittest

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))

from wizard_onboarding import populate

KEY = "a" * 64


class PopulateTests(unittest.TestCase):
    def observed(self):
        return {
            "status": "observed",
            "characterKey": KEY,
            "source": "client-object-registry-v1",
        }

    def test_auto_populates_from_reviewed_identity_and_backend_stats(self):
        result = populate(self.observed(), {"school": "Fire", "level": 7})
        self.assertTrue(result["ok"], result)
        p = result["profile"]
        self.assertEqual(p["Id"], KEY[:32])
        self.assertEqual(p["Name"], "character:" + KEY[:12])
        self.assertEqual(p["VerifiedCharacterId"], KEY)
        self.assertEqual((p["School"], p["LastKnownLevel"]), ("Fire", 7))
        self.assertEqual(p["SchemaVersion"], 1)

    def test_missing_backend_stats_reports_reason(self):
        result = populate(self.observed(), None)
        self.assertFalse(result["ok"])
        self.assertEqual(result["reason"], "backend-stats-unavailable")

    def test_unreviewed_identity_rejected(self):
        self.assertEqual(
            populate({"status": "unknown"}, {"school": "Fire", "level": 7})["reason"],
            "identity-not-observed",
        )
        bad = dict(self.observed(), characterKey="not-hex")
        self.assertEqual(
            populate(bad, {"school": "Fire", "level": 7})["reason"],
            "characterKey-unqualified",
        )

    def test_unqualified_backend_data_rejected(self):
        self.assertEqual(
            populate(self.observed(), {"school": "Plasma", "level": 7})["reason"],
            "backend-school-unqualified",
        )
        self.assertEqual(
            populate(self.observed(), {"school": "Fire", "level": 0})["reason"],
            "backend-level-unqualified",
        )


if __name__ == "__main__":
    unittest.main()
