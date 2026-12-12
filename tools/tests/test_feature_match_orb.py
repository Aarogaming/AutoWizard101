"""ORB/ransac invariant matching tests — require cv2 (run under the dance env)."""

import hashlib
import json
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

try:
    import cv2
    import numpy as np
except ImportError:
    cv2 = None

from feature_match_orb import detect, registry_from_export  # noqa: E402
from vision_target_registry import TargetDefinition, VisionTargetRegistry  # noqa: E402


@unittest.skipUnless(cv2 is not None, "cv2 available in the dance env")
class FeatureMatchOrbTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        rng = np.random.default_rng(7)
        texture = rng.integers(0, 255, (160, 220), dtype=np.uint8)
        cv2.circle(texture, (110, 80), 45, int(rng.integers(0, 255)), -1)
        self.exemplar = Path(self.directory.name) / "exemplar.png"
        cv2.imwrite(str(self.exemplar), texture)
        digest = hashlib.sha256(self.exemplar.read_bytes()).hexdigest()
        self.registry = VisionTargetRegistry(
            "minecraft",
            (
                TargetDefinition(
                    "enemy.test",
                    "minecraft",
                    "Test mob",
                    "enemy",
                    (digest,),
                    "orb-v1",
                    0.6,
                ),
            ),
        )
        self.exemplars = {digest: self.exemplar}
        self.frame = Path(self.directory.name) / "frame.png"
        cv2.imwrite(
            str(self.frame),
            cv2.resize(
                cv2.rotate(texture, cv2.ROTATE_90_CLOCKWISE), None, fx=1.4, fy=1.4
            ),
        )

    def test_matches_rotated_scaled_frame_as_candidate(self):
        found = detect(self.registry, self.exemplars, self.frame, minimum_inliers=12)
        self.assertTrue(found, "rotated/scaled exemplar should match")
        self.assertEqual(found[0]["label"], "Test mob")
        self.assertEqual(found[0]["qualification"], "candidate")
        self.assertGreaterEqual(found[0]["inliers"], 12)
        self.assertTrue(0.0 <= found[0]["confidence"] <= 1.0)
        self.assertEqual(found[0]["source"], "orb+ransac")

    def test_blank_frame_produces_no_detection(self):
        blank = Path(self.directory.name) / "blank.png"
        cv2.imwrite(str(blank), np.zeros((160, 160), dtype=np.uint8))
        self.assertEqual(detect(self.registry, self.exemplars, blank), [])

    def test_hash_mismatch_fails_closed(self):
        digest = next(iter(self.exemplars))
        corrupted = Path(self.directory.name) / "corrupt.png"
        corrupted.write_bytes(b"not an image")
        with self.assertRaises(ValueError):
            detect(self.registry, {digest: corrupted}, self.frame)

    def test_registry_export_roundtrip(self):
        rebuilt = registry_from_export(self.registry.export())
        self.assertEqual(rebuilt.get("enemy.test").label, "Test mob")


if __name__ == "__main__":
    unittest.main()
