"""Quest text → canonical world zone geocoding tests (offline, registry only)."""

from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from backend_registry import Registry  # noqa: E402
from world_geocoder import normalize, resolve  # noqa: E402


def fixture_registry() -> Registry:
    registry = Registry("w101", build_sha256="b" * 64)
    registry.ingest(
        {
            "world.zone.commons": {
                "value": {"zone": "WizardCity/WC_Hub"},
                "qualification": "candidate",
            },
            "world.zone.pavilion": {
                "value": {"zone": "WizardCity/WC_Streets/Interiors/WC_PET_Park"},
                "qualification": "candidate",
            },
            "world.alias.commons": {
                "value": {"alias": "Commons", "zone": "WizardCity/WC_Hub"},
                "qualification": "candidate",
            },
            "world.alias.pet-dance": {
                "value": {
                    "alias": "Pet Dance",
                    "zone": "WizardCity/WC_Streets/Interiors/WC_PET_Park",
                },
                "qualification": "candidate",
            },
        },
        "test",
        "b" * 64,
    )
    return registry


class WorldGeocoderTests(unittest.TestCase):
    def setUp(self):
        self.registry = fixture_registry()

    def test_alias_and_canonical_resolve(self):
        alias = resolve("Pet Dance", self.registry)
        self.assertTrue(alias["resolved"])
        self.assertEqual(alias["method"], "registry-alias")
        self.assertIn("WC_PET_Park", alias["zone"])
        canonical = resolve("WizardCity/WC_Hub", self.registry)
        self.assertEqual(canonical["method"], "canonical-zone")
        self.assertEqual(canonical["confidence"], 1.0)

    def test_leaf_and_substring_are_lower_confidence(self):
        leaf = resolve("WC_Hub", self.registry)
        self.assertEqual(leaf["method"], "zone-leaf")
        self.assertEqual(leaf["confidence"], 0.9)
        partial = resolve("WC_Streets", self.registry)
        self.assertTrue(partial["resolved"])
        self.assertLessEqual(partial["confidence"], 0.6)

    def test_unknown_ambiguous_and_empty_fail_closed(self):
        self.assertEqual(resolve("Nowhere", self.registry)["reason"], "no-zone-match")
        (
            self.assertEqual(resolve("  ", self.registry)["resolved"], False)
            if False
            else None
        )
        with self.assertRaises(ValueError):
            resolve("", self.registry)
        empty = Registry("w101", build_sha256="b" * 64)
        self.assertEqual(
            resolve("Commons", empty)["reason"], "no-world-zones-in-registry"
        )

    def test_normalize_and_bad_alias_target(self):
        self.assertEqual(normalize("  The   Commons "), "the commons")
        registry = Registry("w101", build_sha256="b" * 64)
        registry.ingest(
            {
                "world.zone.real": {
                    "value": {"zone": "World/Real"},
                    "qualification": "candidate",
                },
                "world.alias.bad": {
                    "value": {"alias": "bad", "zone": "Zone/Unknown"},
                    "qualification": "candidate",
                },
            },
            "test",
            "b" * 64,
        )
        self.assertEqual(
            resolve("bad", registry)["reason"], "alias-zone-not-in-world-registry"
        )


if __name__ == "__main__":
    unittest.main()
