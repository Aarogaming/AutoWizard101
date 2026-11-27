"""World registry adapter tests (synthetic artifacts, no live/client reads)."""

import json
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from backend_registry import Registry  # noqa: E402
from world_registry_adapter import entries  # noqa: E402


class WorldRegistryAdapterTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        root = Path(self.directory.name)
        self.zone_map = root / "zone-map.json"
        self.route = root / "route.json"
        self.zone_map.write_text(
            json.dumps(
                {
                    "header": 2,
                    "runtimeEnabled": False,
                    "commonsPavilion": {
                        "nodes": [
                            {"id": 1, "zone": "WizardCity/WC_Hub"},
                            {"id": 2, "zone": "WizardCity/WC_PET_Park"},
                        ]
                    },
                }
            ),
            encoding="utf-8",
        )
        self.route.write_text(
            json.dumps(
                {
                    "found": True,
                    "runtimeEnabled": False,
                    "destination": "Pet Pavilion",
                    "destinationZone": "WizardCity/WC_PET_Park",
                    "zoneSequence": ["WizardCity/WC_Hub", "WizardCity/WC_PET_Park"],
                    "legs": [
                        {
                            "fromZone": "WizardCity/WC_Hub",
                            "toZone": "WizardCity/WC_PET_Park",
                            "anchor": {
                                "approach": {"X": 1},
                                "arrival": {"X": 2},
                                "evidenceSha256": ["a" * 64],
                            },
                        }
                    ],
                    "finalInteractionVerified": False,
                }
            ),
            encoding="utf-8",
        )

    def test_entries_are_candidate_and_qualified(self):
        result = entries(self.zone_map, self.route, build="b")
        self.assertEqual(result["world.evidence"]["qualification"], "candidate")
        self.assertFalse(result["world.evidence"]["value"]["runtimeEnabled"])
        self.assertIn("world.zone.wizardcity.wc_hub", result)
        self.assertEqual(
            result["world.alias.commons"]["value"]["zone"], "WizardCity/WC_Hub"
        )
        connector = result["world.connector.wizardcity.wc_hub--wizardcity.wc_pet_park"]
        self.assertTrue(connector["value"]["requiresLocalAtlas"])
        self.assertEqual(connector["value"]["evidenceSha256"], ["a" * 64])

    def test_ingests_into_registry(self):
        from backend_adapter import apply

        registry = Registry("w101", build_sha256="b")
        events = registry.ingest(
            entries(self.zone_map, self.route, build="b"), "world_registry_adapter", "b"
        )
        self.assertIn("world.evidence", {e["key"] for e in events})
        self.assertEqual(registry.entry("world.evidence")["qualification"], "candidate")

    def test_missing_artifacts_fail_closed(self):
        with self.assertRaises(ValueError):
            entries(None, None)
        # A route artifact with no route fields adds no route entries; never invents a plan.
        self.assertFalse(
            any(
                k.startswith("world.route.")
                for k in entries(self.zone_map, self.zone_map)
            )
        )


if __name__ == "__main__":
    unittest.main()
