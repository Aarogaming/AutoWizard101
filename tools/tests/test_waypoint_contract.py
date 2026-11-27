"""Neutral waypoint/route interchange tests (offline, synthetic geometry)."""

import sys
from pathlib import Path
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from waypoint_contract import (  # noqa: E402
    RouteContract,
    Waypoint,
    from_csharp,
    from_rust,
    from_zone_legs,
)

BUILD = "a" * 64


def route(points):
    return RouteContract("r1", "wizard101", BUILD, "candidate", "saved-plan", points)


class WaypointContractTests(unittest.TestCase):
    def test_cross_language_conversions(self):
        csharp = from_csharp([{"x": 1, "y": 2, "z": 3, "clearance": 10}])
        rust = from_rust([{"x": 1, "y": 2}])
        self.assertEqual(csharp[0], Waypoint(1, 2, 3, 10))
        self.assertEqual(rust[0], Waypoint(1, 2))
        legs = from_zone_legs(
            [
                {
                    "fromZone": "a",
                    "toZone": "b",
                    "anchor": {"approach": {"X": 5, "Y": 6, "Z": 7}},
                }
            ]
        )
        self.assertEqual(legs, (Waypoint(5, 6, 7),))

    def test_export_keeps_qualification(self):
        exported = route((Waypoint(0, 0, 0, 25), Waypoint(100, 0, 0, 25))).export()
        self.assertEqual(exported["schemaVersion"], 1)
        self.assertEqual(exported["grade"], "candidate")
        self.assertEqual(exported["buildSha256"], BUILD)
        self.assertIn("not clearance", exported["note"])
        self.assertEqual(len(exported["waypoints"]), 2)

    def test_invalid_routes_fail_closed(self):
        with self.assertRaises(ValueError):
            route(()).validate()
        with self.assertRaises(ValueError):
            RouteContract(
                "r", "g", "short", "candidate", "s", (Waypoint(0, 0),)
            ).validate()
        with self.assertRaises(ValueError):
            Waypoint(float("nan"), 0).validate()
        with self.assertRaises(ValueError):
            Waypoint(0, 0, clearance=-1).validate()


if __name__ == "__main__":
    unittest.main()
