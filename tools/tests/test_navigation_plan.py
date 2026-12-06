"""Offline navigation planner tests: candidate zone legs, aliases, registry context."""

import json
from pathlib import Path
import sys
import tempfile
import unittest

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))

from backend_adapter import apply  # noqa: E402
from backend_registry import Registry  # noqa: E402
from navigation_plan import build_plan  # noqa: E402


def graph() -> dict:
    return {
        "nodes": [
            {"id": 0, "zone": "WizardCity/WC_Hub"},
            {"id": 1, "zone": "WizardCity/WC_Streets/Interiors/WC_PET_Park"},
        ],
        "edges": [[0, 1]],
        "evidenceGrade": "archive-candidate",
        "runtimeEnabled": False,
    }


class NavigationPlanTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.path = Path(self.directory.name) / "graph.json"
        self.path.write_text(json.dumps(graph()), encoding="utf-8")

    def test_alias_resolution_produces_candidate_route(self):
        result = build_plan(self.path, "Commons", "Pet Dance")
        self.assertTrue(result["found"])
        self.assertEqual(result["qualification"], "candidate")
        self.assertFalse(result["runtimeEnabled"])
        self.assertEqual(result["evidenceGrade"], "archive-candidate")
        self.assertIn("not clearance", result["note"])
        self.assertEqual(len(result["graphSha256"]), 64)

    def test_unknown_destination_is_not_found(self):
        result = build_plan(self.path, "Commons", "Nowhere")
        self.assertFalse(result["found"])
        self.assertIn("unknown or ambiguous destination", result["reason"])

    def test_registry_supplies_location_and_destination(self):
        registry_path = Path(self.directory.name) / "registry.json"
        registry = Registry("w101", build_sha256="b")
        registry.ingest(
            {
                "navigation.location.zone": {
                    "value": "Commons",
                    "qualification": "candidate",
                },
                "navigation.destination.name": {
                    "value": "Pet Pavilion",
                    "qualification": "candidate",
                },
            },
            "test",
            "b",
        )
        registry.save(registry_path)
        result = build_plan(self.path, "ignored", "ignored", registry_path)
        self.assertTrue(result["found"])
        self.assertEqual(result["start"], "Commons")
        self.assertEqual(result["destination"], "Pet Pavilion")

    def test_bad_graph_rejected(self):
        bad = Path(self.directory.name) / "bad.json"
        bad.write_text(json.dumps({"schemaVersion": 1}), encoding="utf-8")
        with self.assertRaises(ValueError):
            build_plan(bad, "Commons", "Pet Dance")


if __name__ == "__main__":
    unittest.main()
