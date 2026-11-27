"""Optional ctypes bridge tests; skipped when the Rust DLL has not been built."""

import sys
from dataclasses import dataclass
from pathlib import Path
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from mn_ffi import library, direction_heading, route_valid  # noqa: E402


@dataclass
class Point:
    x: float
    y: float
    z: float
    clearance: float


@dataclass
class Influence:
    heading: float
    weight: float
    confidence: float


@unittest.skipUnless(library() is not None, "Rust bridge DLL not built")
class RustBridgeTests(unittest.TestCase):
    def test_route_validation_crosses_the_abi(self):
        self.assertTrue(route_valid([Point(0, 0, 0, 25), Point(100, 0, 0, 25)]))
        self.assertFalse(route_valid([Point(float("nan"), 0, 0, 25)]))

    def test_direction_heading_crosses_the_abi(self):
        heading = direction_heading(0.0, [Influence(1.5708, 1.0, 0.8)])
        self.assertTrue(-3.2 <= heading <= 3.2)


if __name__ == "__main__":
    unittest.main()
