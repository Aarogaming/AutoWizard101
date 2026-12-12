"""Neutral detection contract tests (offline records only, no live vision)."""

import sys
from pathlib import Path
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from detection_contract import (  # noqa: E402
    CandidateDetection,
    document,
    from_conjuration,
    from_diego,
    from_orb,
    from_track,
    from_visual_exemplar,
)

BUILD = "b" * 64
COMMON = dict(build_sha256=BUILD, frame_id="f0", observed_at_ms=100)


class DetectionContractTests(unittest.TestCase):
    def test_all_four_detector_shapes_normalize(self):
        candidates = [
            from_orb(
                {
                    "label": "enemy",
                    "inliers": 12,
                    "frameId": "f0",
                    "buildSha256": BUILD,
                    "confidence": 0.9,
                    "score": 0.9,
                    "box": [0, 0, 10, 10],
                },
                observed_at_ms=100,
            ),
            from_diego(
                {"label": "doodle", "box": (0, 0, 20, 20), "similarity": 0.8},
                example_sha256="e" * 64,
                **COMMON,
            ),
            from_conjuration(
                {
                    "slot": "1",
                    "state": "unknown",
                    "identity": "card",
                    "similarity": 0.7,
                },
                board_id="board-1",
                **COMMON,
            ),
            from_visual_exemplar(
                {"State": "idle", "Similarity": 0.6, "Reason": "match"},
                pack_sha256="p" * 64,
                **COMMON,
            ),
            from_track(
                {
                    "track_id": 4,
                    "label": "enemy",
                    "hits": 3,
                    "state": "active",
                },
                confidence=0.8,
                **COMMON,
            ),
        ]
        exported = document(candidates)
        self.assertEqual(exported["schemaVersion"], 1)
        self.assertEqual(len(exported["detections"]), 5)
        self.assertEqual(
            [row["source"] for row in exported["detections"]],
            [
                "orb+ransac",
                "diego-exemplar",
                "conjuration-slot",
                "visual-exemplar",
                "temporal-tracker",
            ],
        )
        for row in exported["detections"]:
            self.assertEqual(
                set(row),
                {
                    "label",
                    "source",
                    "dependencies",
                    "frameId",
                    "buildSha256",
                    "confidence",
                    "observedAtMs",
                },
            )
            self.assertTrue(row["dependencies"])
            self.assertEqual(row["buildSha256"], BUILD)
            self.assertGreaterEqual(row["observedAtMs"], 0)

    def test_disjoint_dependencies(self):
        rows = document(
            [
                from_orb(
                    {
                        "label": "x",
                        "inliers": 3,
                        "frameId": "f",
                        "buildSha256": BUILD,
                        "score": 0.5,
                    },
                    observed_at_ms=1,
                ),
                from_track({"track_id": 9, "label": "x"}, **COMMON),
            ]
        )["detections"]
        self.assertNotEqual(rows[0]["dependencies"], rows[1]["dependencies"])
        self.assertTrue(rows[0]["dependencies"][0].startswith("orb-exemplar:"))
        self.assertTrue(rows[1]["dependencies"][0].startswith("track-history:"))

    def test_candidate_validation_fails_closed(self):
        with self.assertRaises(ValueError):
            CandidateDetection("", "src", ("dep",), "f", BUILD, 0.5, 1).export()
        with self.assertRaises(ValueError):
            CandidateDetection("x", "src", ("dep",), "f", BUILD, 1.1, 1).export()
        with self.assertRaises(ValueError):
            CandidateDetection("x", "src", ("dep",), "f", BUILD, 0.5, -1).export()
        with self.assertRaises(ValueError):
            CandidateDetection("x", "src", (), "f", BUILD, 0.5, 1).export()

    def test_missing_detector_field_fails_closed(self):
        with self.assertRaises(ValueError):
            from_diego({"label": "x"}, example_sha256="e", **COMMON)


if __name__ == "__main__":
    unittest.main()
