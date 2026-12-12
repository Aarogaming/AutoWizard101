"""Skull Riders motion calibration tests (offline).

Synthetic logs check the measurement rules.
"""

import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import skull_riders_motion_calibration as cal  # noqa: E402


def sample(t, x, y, action=None):
    return {"t": t, "p": {"X": x, "Y": y, "Width": 40, "Height": 30}, "a": action}


class MeasurementRules(unittest.TestCase):
    def test_flap_displacement_is_measured_at_the_horizon(self):
        samples = [sample(0, 100, 300, "UP")] + [
            sample(t, 100, 300 - t // 5) for t in range(20, 300, 20)
        ]
        moves = cal.measure_samples(samples, 250)
        self.assertEqual(moves["UP"][0], (0, -52))

    def test_clean_drops_windows_with_another_key_inside(self):
        samples = [
            sample(0, 100, 300, "UP"),
            sample(100, 100, 280, "LEFT"),
            sample(260, 80, 260),
        ]
        self.assertEqual(len(cal.measure_samples(samples, 250)["UP"]), 1)
        self.assertEqual(len(cal.measure_samples(samples, 250, clean=True)["UP"]), 0)

    def test_tracker_swaps_are_dropped(self):
        samples = [
            sample(0, 100, 300, "RIGHT"),
            sample(100, 600, 100),  # identity swap to another red sprite
            sample(260, 130, 300),
        ]
        self.assertEqual(len(cal.measure_samples(samples, 250)["RIGHT"]), 1)
        self.assertEqual(
            len(cal.measure_samples(samples, 250, max_step=96)["RIGHT"]), 0
        )

    def test_sweep_rounds_outward_and_always_contains_zero(self):
        env = {"dx_lo": 3, "dx_hi": 41, "dy_lo": -93, "dy_hi": -5}
        self.assertEqual(cal.sweep(env), [0, 44, -96, 0])

    def test_conservative_sweeps_cover_each_split_half(self):
        with tempfile.TemporaryDirectory() as folder:
            paths = []
            for i, rise in enumerate((40, 80)):
                rows = []
                for k in range(10):
                    t0 = k * 1000
                    rows.append(sample(t0, 100, 300, "UP"))
                    rows.append(sample(t0 + 250, 100, 300 - rise))
                path = Path(folder) / f"log{i}.json"
                path.write_text(json.dumps({"samples": rows}), encoding="utf-8")
                paths.append(str(path))
            up = cal.conservative_sweeps(paths, 250)["UP"]
            self.assertEqual(up[2], -80)  # the larger half wins, not the pooled middle


if __name__ == "__main__":
    unittest.main()
