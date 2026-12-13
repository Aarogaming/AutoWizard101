"""Guard the physical MaelstromNavigation layout and its compatibility shims."""

from pathlib import Path
import sys
import unittest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))

MODULES = {
    "contracts": ["waypoint_contract"],
    "neutral": [
        "navigation_plan",
        "navigation_route_adapter",
        "world_geocoder",
        "arrival_prompt_registry",
    ],
    "w101": [
        "w101_nav_graph",
        "w101_zone_route",
        "w101_connector",
        "w101_shape_clearance",
        "world_registry_adapter",
        "automatus_topology",
    ],
    "research": ["path_navigator", "steered_walker", "zone_routes", "route_landmarks"],
}


class MaelstromNavigationLayoutTests(unittest.TestCase):
    def test_implementations_live_in_the_new_tree(self):
        for group, names in MODULES.items():
            for name in names:
                implementation = (
                    ROOT / "MaelstromNavigation" / "bridge" / "python" / f"{name}.py"
                )
                self.assertTrue(implementation.is_file(), str(implementation))

    def test_old_paths_are_thin_shims(self):
        for names in MODULES.values():
            for name in names:
                shim = ROOT / "tools" / f"{name}.py"
                text = shim.read_text(encoding="utf-8")
                self.assertIn("MaelstromNavigation/bridge/python", text)
                self.assertLess(len(text.splitlines()), 30, name)


if __name__ == "__main__":
    unittest.main()
