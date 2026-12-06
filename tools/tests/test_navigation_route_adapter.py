"""Neutral navigation route adapter tests: candidate qualification, bounded inputs."""

import json
from pathlib import Path
import sys
import tempfile
import unittest

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))

from navigation_route_adapter import entries  # noqa: E402
from backend_registry import Registry  # noqa: E402


class NavigationRouteAdapterTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)

    def test_contract_entry_always_present(self):
        result = entries()
        self.assertEqual(
            result["navigation.route_contract"]["qualification"], "documented"
        )
        self.assertIn("clearance", result["navigation.route_contract"]["value"]["note"])

    def test_summary_becomes_candidate_graph_entries(self):
        summary = Path(self.directory.name) / "summary.json"
        summary.write_text(
            json.dumps(
                {
                    "results": [
                        {
                            "archive": "WizardCity-WC_Hub.wad",
                            "vertices": 290,
                            "edges": 1147,
                            "coordinateBounds": {
                                "minimum": [0, 0, 0],
                                "maximum": [1, 1, 1],
                            },
                            "exactPayloadConsumed": True,
                            "qualifiedWalkableGraph": False,
                        }
                    ]
                }
            ),
            encoding="utf-8",
        )
        result = entries(summary_path=summary, build="b")
        graph = result["navigation.graph.WizardCity-WC_Hub"]
        self.assertEqual(graph["qualification"], "candidate")
        self.assertEqual(graph["value"]["vertices"], 290)
        self.assertFalse(graph["value"]["qualifiedWalkableGraph"])
        self.assertEqual(
            result["navigation.graph_index"]["value"], ["WizardCity-WC_Hub.wad"]
        )

    def test_route_plan_becomes_candidate_route(self):
        route = Path(self.directory.name) / "route.json"
        route.write_text(
            json.dumps(
                {
                    "found": True,
                    "legs": [{"from": "Commons", "to": "Pavilion"}],
                    "runtimeEnabled": False,
                }
            ),
            encoding="utf-8",
        )
        result = entries(route_path=route, build="b")
        planned = result["navigation.route.planned"]
        self.assertEqual(planned["qualification"], "candidate")
        self.assertTrue(planned["value"]["found"])
        self.assertFalse(planned["value"]["runtimeEnabled"])

    def test_ingests_into_registry_with_qualification_gate(self):
        summary = Path(self.directory.name) / "summary.json"
        summary.write_text(
            json.dumps({"results": [{"archive": "A.wad", "vertices": 1}]}),
            encoding="utf-8",
        )
        registry = Registry("w101", build_sha256="b")
        events = registry.ingest(
            entries(summary_path=summary, build="b"), "navigation_route_adapter", "b"
        )
        self.assertIn("navigation.graph.A", {e["key"] for e in events})
        self.assertEqual(
            registry.entry("navigation.graph.A")["qualification"], "candidate"
        )


if __name__ == "__main__":
    unittest.main()
