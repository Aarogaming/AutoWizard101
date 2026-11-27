"""Skull Riders motion calibration tests (offline).

Synthetic logs check the measurement rules; the opt-in check compares the native planner's
W101SkullRidersPlay.Sweeps table against envelopes measured from real saved logs.
"""

import json
import os
import re
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import skull_riders_motion_calibration as cal  # noqa: E402

NATIVE = (
    Path(__file__).resolve().parents[2]
    / "ProjectMaelstrom"
    / "ProjectMaelstrom"
    / "Utilities"
    / "W101SkullRidersPlay.cs"
)
MOVE_TO_ACTION = {"Hold": "HOLD", "Lift": "UP", "Left": "LEFT", "Right": "RIGHT"}


def sample(t, x, y, action=None):
    return {"t": t, "p": {"X": x, "Y": y, "Width": 40, "Height": 30}, "a": action}


def native_sweeps():
    """(early, late) envelopes per action parsed from the C# Sweeps table."""
    text = NATIVE.read_text(encoding="utf-8")
    pattern = re.compile(
        r"\[SkullRidersMove\.(\w+)\]\s*=\s*\(new\(([^)]*)\),\s*new\(([^)]*)\)"
    )
    parse = lambda body: [float(v) for v in body.split(",")]
    return {
        MOVE_TO_ACTION[m.group(1)]: (parse(m.group(2)), parse(m.group(3)))
        for m in pattern.finditer(text)
    }


def contains(outer, inner):
    return (
        outer[0] <= inner[0]
        and outer[1] >= inner[1]
        and outer[2] <= inner[2]
        and outer[3] >= inner[3]
    )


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

    def test_native_table_is_parseable_and_late_covers_early(self):
        table = native_sweeps()
        self.assertEqual(set(table), set(cal.ACTIONS))
        for action, (early, late) in table.items():
            self.assertTrue(contains(late, early), action)


class SavedLogs(unittest.TestCase):
    """Opt-in: MAELSTROM_SKULL_RIDERS_LOGS lists skull-riders-play.json files (os.pathsep-separated)."""

    def test_native_sweeps_cover_measured_motion(self):
        listed = os.environ.get("MAELSTROM_SKULL_RIDERS_LOGS")
        if not listed:
            self.skipTest("MAELSTROM_SKULL_RIDERS_LOGS not set")
        logs = sorted(p for p in listed.split(os.pathsep) if p)
        table = native_sweeps()
        early = cal.conservative_sweeps(logs, 125)
        late = cal.conservative_sweeps(logs, 250)
        for action in cal.ACTIONS:
            native_early, native_late = table[action]
            measured_late = cal.union(early[action], late[action])
            self.assertTrue(
                contains(native_early, early[action]), (action, early[action])
            )
            self.assertTrue(
                contains(native_late, measured_late), (action, measured_late)
            )


if __name__ == "__main__":
    unittest.main()
