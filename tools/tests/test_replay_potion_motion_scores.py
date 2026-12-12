import copy
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from replay_potion_motion_scores import (
    replay_refills,
    review_cascade,
    review_receipt,
    review_terminal_hud,
    review_transition,
)


def slide(cells, before, after, stamp):
    return {
        "Move": {
            "MoveType": "column",
            "MatchedCellCount": cells,
            "AllowWrapping": True,
        },
        "BeforeScore": before,
        "AfterScore": after,
        "Level": 1,
        "Dispatched": stamp,
        "Observed": stamp + 30,
    }


def visit(*slides):
    return {
        "verified": True,
        "naturalEnd": "PotionMotionRewards",
        "attemptedDrags": len(slides),
        "slides": list(slides),
    }


def cascade_fixture():
    colors = ["red", "orange", "yellow", "clover", "green", "cyan"]
    final_board = [
        [colors[(row * 2 + col) % 6] for col in range(7)] for row in range(6)
    ]
    after_shift = copy.deepcopy(final_board)
    after_shift[0][:3] = ["red"] * 3
    return {
        "before_score": 710,
        "before_level": 1,
        "first_hud_score": 740,
        "after_shift": after_shift,
        "refills": [
            [["orange"], ["orange"], ["orange"], [], [], [], []],
            [["red"], ["orange"], ["yellow"], [], [], [], []],
        ],
        "settled": [
            {
                "source": f"synthetic-{stamp}",
                "observed_ms": stamp,
                "palette_rows": copy.deepcopy(final_board),
                "score": 770,
                "level": 2,
            }
            for stamp in (400, 510)
        ],
    }


class PotionMotionScoreReplayTests(unittest.TestCase):
    def partial_terminal_visit(self):
        receipt = visit(slide(3, 0, 30, 100))
        receipt.update(
            allSlidesVerified=False,
            attemptedDrags=2,
            receipt={"Accepted": True, "InputReleased": True},
            dispatched=150,
            lastDragBaseline={"Score": 30, "Level": 1, "Stamp": 140},
            lastDragEvidence=[
                {
                    "CheckedMs": stamp + 10,
                    "frame": {"Score": 60, "Level": 1, "Stamp": stamp},
                }
                for stamp in (165, 245)
            ]
            + [{"CheckedMs": 400, "frame": None}],
        )
        return receipt

    def test_repeated_footer_does_not_settle_last_board(self):
        receipt = self.partial_terminal_visit()
        self.assertEqual(len(review_receipt(receipt)), 1)
        self.assertEqual(
            review_terminal_hud(receipt),
            dict(
                before_score=30,
                observed_score=60,
                observed_level=1,
                matching_fresh_samples=2,
                settled_board_verified=False,
            ),
        )

    def test_terminal_hud_rejects_wrong_release_repeat_and_time(self):
        for fault in ("release", "duplicate", "stale", "disagreement", "single"):
            with self.subTest(fault=fault):
                receipt = self.partial_terminal_visit()
                samples = receipt["lastDragEvidence"]
                if fault == "release":
                    receipt["receipt"]["InputReleased"] = False
                elif fault == "duplicate":
                    samples[1]["frame"]["Stamp"] = samples[0]["frame"]["Stamp"]
                elif fault == "stale":
                    samples[1]["CheckedMs"] += 300
                elif fault == "disagreement":
                    samples[1]["frame"]["Score"] = 90
                else:
                    samples[1]["frame"] = None
                self.assertIsNone(review_terminal_hud(receipt))

    def test_disjoint_matches_settle_in_the_observed_component_order(self):
        board = cascade_fixture()["after_shift"]
        board[3][:3] = ["orange"] * 3
        first = [["red"], ["red"], ["orange"], [], [], [], []]
        second = [["orange"], ["orange"], ["red"], [], [], [], []]
        trace = [
            {"cells": [[0, col] for col in range(3)], "refills": first},
            {"cells": [[3, col] for col in range(3)], "refills": second},
        ]
        expected = copy.deepcopy(board)
        for col in range(3):
            kept = [board[row][col] for row in (1, 2, 4, 5)]
            for row, value in enumerate(second[col] + first[col] + kept):
                expected[row][col] = value
        self.assertEqual(replay_refills(board, trace), (expected, [30, 30]))
        self.assertIsNone(replay_refills(board, [first, second]))
        trace[0]["cells"][0] = [0, 3]
        self.assertIsNone(replay_refills(board, trace))

    def test_known_refills_cross_the_bucket_after_the_first_hud_sample(self):
        result = review_cascade(cascade_fixture())
        self.assertEqual(result["component_awards"], [30, 30])
        self.assertEqual(result["first_hud_score"], 740)
        self.assertFalse(result["first_hud_crossed_bucket"])
        self.assertEqual(result["expected_settled_score"], 770)
        self.assertEqual(result["expected_level"], 2)
        self.assertTrue(result["settled_board_verified"])

    def test_missing_or_uncertain_refills_do_not_predict_a_settled_board(self):
        for fault in ("missing-wave", "unknown-tile", "extra-tile"):
            with self.subTest(fault=fault):
                trace = cascade_fixture()
                if fault == "missing-wave":
                    trace["refills"].pop()
                elif fault == "unknown-tile":
                    trace["refills"][0][0] = ["unknown"]
                else:
                    trace["refills"][1][1].append("red")
                result = review_cascade(trace)
                self.assertIsNone(result["expected_settled_score"])
                self.assertFalse(result["settled_board_verified"])

    def test_hud_threshold_alone_does_not_verify_settlement(self):
        for fault in (
            "missing-frame",
            "same-source",
            "late-frame",
            "wrong-grid",
            "wrong-level",
            "wrong-score",
        ):
            with self.subTest(fault=fault):
                trace = cascade_fixture()
                trace["first_hud_score"] = 751
                first, second = trace["settled"]
                if fault == "missing-frame":
                    trace["settled"].pop()
                elif fault == "same-source":
                    second["source"] = first["source"]
                elif fault == "late-frame":
                    second["observed_ms"] = first["observed_ms"] + 301
                elif fault == "wrong-grid":
                    second["palette_rows"][0][0] = "cyan"
                elif fault == "wrong-level":
                    second["level"] = 1
                else:
                    second["score"] = 771
                result = review_cascade(trace)
                self.assertTrue(result["first_hud_crossed_bucket"])
                self.assertEqual(result["expected_settled_score"], 770)
                self.assertFalse(result["settled_board_verified"])

    def test_immediate_hud_delta_can_lag_the_opening_clear(self):
        for immediate in (6, 46):
            with self.subTest(immediate=immediate):
                opening, following = review_receipt(
                    visit(slide(4, 0, immediate, 100), slide(8, 60, 210, 200))
                )
                self.assertEqual(opening["predicted_single_group_points"], 60)
                self.assertEqual(opening["first_hud_delta"], immediate)
                self.assertEqual(opening["next_before_delta"], 60)
                self.assertTrue(opening["next_before_matches_prediction"])
                self.assertIsNone(following["predicted_single_group_points"])
                self.assertIsNone(following["next_before_delta"])

    def test_aggregate_cell_count_cannot_select_a_group_award(self):
        first, second = review_receipt(
            visit(slide(6, 60, 125, 100), slide(3, 210, 230, 200))
        )
        self.assertEqual(first["next_before_delta"], 150)
        self.assertIsNone(first["predicted_single_group_points"])
        self.assertIsNone(first["next_before_matches_prediction"])
        self.assertEqual(second["predicted_single_group_points"], 30)

    def test_refuses_missing_or_nonsequential_slide_evidence(self):
        reference = visit(slide(4, 0, 46, 100), slide(8, 60, 125, 200))
        for fault in ("count", "unverified", "overlap", "score"):
            with self.subTest(fault=fault):
                receipt = copy.deepcopy(reference)
                if fault == "count":
                    receipt["attemptedDrags"] += 1
                elif fault == "unverified":
                    receipt["verified"] = False
                elif fault == "overlap":
                    receipt["slides"][1]["Dispatched"] = 129
                elif fault == "score":
                    receipt["slides"][1]["BeforeScore"] = 39
                with self.assertRaises(ValueError):
                    review_receipt(receipt)

    def test_transition_keeps_readability_and_hud_timing_independent(self):
        for score, reached in ((1499, False), (1504, True)):
            with self.subTest(score=score):
                palette = [["red"] * 7 for _ in range(6)]
                palette[0][:2] = ["unknown", "unreviewed-color"]
                result = review_transition(
                    {
                        "source": "frame.bmp",
                        "observed_level": 3,
                        "observed_score": score,
                        "palette_rows": palette,
                    }
                )
                self.assertEqual(result["visible_level"], 3)
                self.assertEqual(result["unresolved_cells"], 2)
                self.assertEqual(
                    result["visible_score_reaches_nominal_bucket"], reached
                )
                self.assertFalse(result["settled_board_verified"])
