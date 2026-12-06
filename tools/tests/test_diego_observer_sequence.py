from pathlib import Path
import sys
import tempfile
from types import SimpleNamespace
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
try:
    from diego_observer import Observer, capture_frame_ids
    from diego_vision import SceneTracker, demo
except ImportError:
    Observer = None


@unittest.skipIf(Observer is None, "Existing offline vision environment required")
class DiegoObserverSequenceTests(unittest.TestCase):
    def test_numbered_sources_preserve_gaps_and_reject_mixed_or_repeated_ids(self):
        self.assertEqual(
            capture_frame_ids(["a/frame-0002.png", "a/frame-0006.png"]), (2, 6)
        )
        for paths in (
            ["a/frame-0002.png", "b/frame-0003.png"],
            ["a/frame-0002.png", "a/frame-2.jpg"],
            ["a/frame-0003.png", "a/frame-0002.png"],
            ["a/frame-0002.png", "a/last.png"],
        ):
            with self.subTest(paths=paths):
                self.assertIsNone(capture_frame_ids(paths))

    def test_inspect_only_tracks_adjacent_source_ids(self):
        with tempfile.TemporaryDirectory() as folder:
            pack, images = demo(folder)
            observer = SimpleNamespace(
                frame_ids=capture_frame_ids(
                    ["frame-0002.png", "frame-0003.png", "frame-0006.png"]
                ),
                tracker=SceneTracker(),
                pack=pack,
                draw=lambda _: None,
                write=lambda _: None,
            )
            # The barrel in the first demo image is too far away to associate.
            for index, (image, seen) in enumerate(
                zip((images[1], images[2], images[1]), (1, 2, 1))
            ):
                observer.index, observer.image = index, image
                result = Observer.inspect(observer)
                self.assertFalse(result["inputSent"])
                self.assertTrue(result["tracks"])
                self.assertEqual(
                    {row["consecutiveFrames"] for row in result["tracks"]}, {seen}
                )

            observer.frame_ids = None
            self.assertEqual(Observer.inspect(observer)["tracks"], [])
