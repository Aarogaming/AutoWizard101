"""Recognition pipeline join tests (synthetic frames, no live vision)."""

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

from recognition_pipeline import join  # noqa: E402

BUILD = "a" * 64


@unittest.skipUnless(cv2 is not None, "cv2 available in the dance env")
class RecognitionPipelineTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        root = Path(self.directory.name)
        rng = np.random.default_rng(11)
        texture = rng.integers(0, 255, (160, 220), dtype=np.uint8)
        cv2.circle(texture, (110, 80), 45, 200, -1)
        self.exemplars = root / "exemplars"
        self.exemplars.mkdir()
        exemplar = self.exemplars / "exemplar.png"
        cv2.imwrite(str(exemplar), texture)
        digest = hashlib.sha256(exemplar.read_bytes()).hexdigest()
        self.registry = {
            "schemaVersion": 1,
            "gameId": "minecraft",
            "version": 1,
            "targets": [
                {
                    "targetId": "enemy.test",
                    "label": "Test mob",
                    "kind": "enemy",
                    "exemplarSha256": [digest],
                    "descriptor": "orb-v1",
                    "minimumScore": 0.6,
                    "maximumScale": 1.0,
                    "rotations": [0],
                    "aliases": [],
                    "qualification": "candidate",
                    "version": 1,
                    "source": "test",
                }
            ],
        }
        self.frames = []
        for index in range(2):
            frame = root / f"frame-{index}.png"
            image = cv2.resize(
                cv2.rotate(texture, cv2.ROTATE_90_CLOCKWISE) if index else texture,
                None,
                fx=1.3 if index else 1.0,
                fy=1.3 if index else 1.0,
            )
            cv2.imwrite(str(frame), image)
            self.frames.append(frame)

    def test_join_emits_disjoint_channels(self):
        result = join(self.frames, self.registry, self.exemplars, BUILD)
        sources = {row["source"] for row in result["detections"]}
        self.assertIn("orb+ransac", sources)
        self.assertIn("temporal-tracker", sources)
        for row in result["detections"]:
            self.assertEqual(row["buildSha256"], BUILD)
            self.assertTrue(row["dependencies"])
            self.assertGreater(row["observedAtMs"], 0)

    def test_bad_inputs_fail_closed(self):
        with self.assertRaises(ValueError):
            join([], self.registry, self.exemplars, BUILD)
        with self.assertRaises(ValueError):
            join(self.frames, self.registry, self.exemplars, BUILD, step_ms=0)


if __name__ == "__main__":
    unittest.main()
