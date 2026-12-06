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


class RegistryIngestTests(unittest.TestCase):
    def observed(self):
        return {
            "status": "observed",
            "characterKey": KEY,
            "source": "client-object-registry-v1",
        }

    def test_auto_populate_ingests_into_registry(self):
        import io
        import sys as _sys
        import tempfile
        from contextlib import redirect_stdout
        from unittest import mock

        from backend_registry import Registry
        from wizard_onboarding import main

        with tempfile.TemporaryDirectory() as tmp:
            identity = Path(tmp) / "identity.json"
            stats = Path(tmp) / "stats.json"
            registry_path = Path(tmp) / "registry.json"
            identity.write_text(
                json.dumps({**self.observed(), "buildSha256": "build1"})
            )
            stats.write_text(json.dumps({"school": "Fire", "level": 7}))
            argv = [
                "onboard",
                "--identity",
                str(identity),
                "--stats",
                str(stats),
                "--registry",
                str(registry_path),
            ]
            with mock.patch.object(_sys, "argv", argv):
                out = io.StringIO()
                with redirect_stdout(out):
                    code = main()
            self.assertEqual(code, 0, out.getvalue())
            self.assertEqual(json.loads(out.getvalue())["ok"], True)
            registry = Registry.load(registry_path)
            self.assertEqual(
                registry.get("wizard.profile")["Name"], "character:" + KEY[:12]
            )
            self.assertEqual(
                registry.entry("wizard.profile")["qualification"], "observed"
            )
            self.assertEqual(registry.build_sha256, "build1")


if __name__ == "__main__":
    unittest.main()
