"""Temporal tracking tests: stable IDs, lost/reappeared, label gating (pure, offline)."""

import sys
from pathlib import Path
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from temporal_tracker import (
    Detection,
    TemporalTracker,
    TRACK_ACTIVE,
    TRACK_LOST,
    iou,
)  # noqa: E402


class TemporalTrackerTests(unittest.TestCase):
    def test_smooth_motion_keeps_one_track_id(self):
        tracker = TemporalTracker()
        first = tracker.update([Detection("enemy", (0, 0, 20, 20))], 0)
        second = tracker.update([Detection("enemy", (5, 0, 25, 20))], 100)
        third = tracker.update([Detection("enemy", (10, 0, 30, 20))], 200)
        ids = [[t.track_id for t in frame] for frame in (first, second, third)]
        self.assertEqual(ids, [[1], [1], [1]])
        self.assertEqual(third[0].hits, 3)
        self.assertEqual(third[0].state, TRACK_ACTIVE)

    def test_disappears_then_reappears_same_id(self):
        tracker = TemporalTracker(maximum_lost=3)
        tracker.update([Detection("enemy", (0, 0, 20, 20))], 0)
        missing = tracker.update([], 100)
        self.assertEqual(missing[0].state, TRACK_LOST)
        self.assertEqual(missing[0].lost, 1)
        back = tracker.update([Detection("enemy", (1, 0, 21, 20))], 200)
        self.assertEqual(back[0].track_id, 1)
        self.assertEqual(back[0].lost, 0)

    def test_removed_after_maximum_lost(self):
        tracker = TemporalTracker(maximum_lost=1)
        tracker.update([Detection("enemy", (0, 0, 20, 20))], 0)
        self.assertTrue(tracker.update([], 100))
        self.assertEqual(tracker.update([], 200), [])

    def test_different_labels_never_merge(self):
        tracker = TemporalTracker()
        tracker.update([Detection("enemy", (0, 0, 20, 20))], 0)
        result = tracker.update([Detection("button", (1, 0, 21, 20))], 100)
        self.assertEqual([t.track_id for t in result], [1, 2])

    def test_iou_and_invalid_inputs(self):
        self.assertEqual(iou((0, 0, 10, 10), (0, 0, 10, 10)), 1.0)
        self.assertEqual(iou((0, 0, 10, 10), (20, 20, 30, 30)), 0.0)
        with self.assertRaises(ValueError):
            TemporalTracker(maximum_distance=0)
        with self.assertRaises(ValueError):
            tracker = TemporalTracker()
            tracker.update([Detection("", (0, 0, 1, 1))], 0)

    def test_orb_candidate_records_feed_tracker(self):
        tracker = TemporalTracker()
        first = tracker.update(
            [
                Detection.from_record(
                    {
                        "label": "Creeper",
                        "box": [0, 0, 20, 20],
                        "confidence": 0.9,
                        "frameId": "f0",
                        "source": "orb+ransac",
                    }
                )
            ],
            0,
        )
        second = tracker.update(
            [
                Detection.from_record(
                    {
                        "label": "Creeper",
                        "box": [3, 0, 23, 20],
                        "confidence": 0.8,
                        "frameId": "f1",
                        "source": "orb+ransac",
                    }
                )
            ],
            100,
        )
        self.assertEqual(first[0].track_id, second[0].track_id)
        with self.assertRaises(ValueError):
            Detection.from_record({"label": "x", "box": [0, 0], "confidence": 9})


if __name__ == "__main__":
    unittest.main()
