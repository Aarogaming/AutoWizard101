import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from turn_calibration import TurnObservation, calibrate


class TurnCalibrationTests(unittest.TestCase):
    def test_visible_hand_without_context_and_disconnected_windows(self):
        samples = [
            [
                TurnObservation(10, True, False, False, False),
                TurnObservation(20, None, False, False, False),
            ],
            [TurnObservation(1000, True, True, True, True)],
        ]
        result = calibrate(samples, 1)
        self.assertEqual(result["decision_visible"], 2)
        self.assertEqual(result["complete_context"], 1)
        self.assertEqual(result["visibility_unknown"], 1)
        self.assertEqual(result["max_within_window_ms"], 10)

    def test_repeated_timestamp_is_rejected(self):
        sample = TurnObservation(10, True, True, True, True)
        with self.assertRaises(ValueError):
            calibrate([[sample, sample]], 1)

    def test_hand_and_actors_do_not_require_a_round_number(self):
        coverage = calibrate([[TurnObservation(10, True, False, True, True)]], 1)
        self.assertEqual(coverage["hand_and_actors_known"], 1)
        self.assertEqual(coverage["round_known"], 0)
