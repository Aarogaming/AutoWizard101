"""Offline contract checks for reviewed combat evidence."""

import json
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from build_combat_replay import backend_at, build_clip, utc_ticks
from game_session import read_session


class BuildCombatReplayTests(unittest.TestCase):
    def test_anchor_preserves_dotnet_precision(self):
        self.assertEqual(utc_ticks("0001-01-01T00:00:00.0000007Z"), 7)
        self.assertEqual(utc_ticks("0001-01-02T00:00:00.0000000Z"), 864_000_000_000)

    def test_backend_matches_type_within_tolerance(self):
        samples = [
            (1000, 1, {"kind": "loading", "loading": True}, "trace.jsonl"),
            (1250, 2, {"kind": "tree"}, "trace.jsonl"),
        ]
        facts = backend_at(samples, 1000, "tree")
        self.assertEqual(facts["offset_ms"], 250)
        self.assertIsNone(facts["facts"]["selected_card"])
        self.assertIsNone(facts["facts"]["victory"])
        self.assertTrue(backend_at(samples, 1000, "loading")["facts"]["loading"])
        self.assertIsNone(backend_at(samples, 2001, "tree"))

    def make_clip(self, root):
        source = root / "test-clip"
        (source / "video").mkdir(parents=True)
        (source / "clock-anchor.json").write_text(
            json.dumps({"utcAtStamp": "0001-01-02T00:00:00.0000000Z", "stampMs": 2000})
        )
        (source / "video/source-timestamps.json").write_text(
            json.dumps({"submitted": [2000], "decoded": [0, 2000], "queue_rejected": 0})
        )
        (source / "video/capture.mp4").write_bytes(b"synthetic video")
        (source / "replay-1000.jpg").write_bytes(b"synthetic frame")
        (source / "trace.jsonl").write_text(
            json.dumps(
                {
                    "kind": "tree",
                    "observedUtcTicks": 864_010_000_000,
                    "combatContext": {
                        "handVisible": True,
                        "fieldCandidates": {"cards": [{"templateName": "Fireblade"}]},
                    },
                }
            )
        )
        (source / "receipt.json").write_text(
            json.dumps(
                {
                    "observedPrompt": "Example",
                    "dispatch": {
                        "TimeMs": 2200,
                        "Accepted": True,
                        "InputReleased": True,
                    },
                }
            )
        )
        return {
            "id": "test-clip",
            "receipt": "receipt.json",
            "traces": ["trace.jsonl"],
            "frames": [
                {
                    "ms": 1000,
                    "cue": "targeting",
                    "note": "Synthetic visual cue",
                    "sample": "tree",
                    "expect": {"hand_visible": True, "selected_card": None},
                    "expect_candidates": ["Fireblade"],
                }
            ],
        }

    def test_standard_replay_keeps_dispatch_a_historical_marker(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            clip = self.make_clip(root)
            path, count = build_clip(clip, root, root / "out")
            manifest, events = read_session(path)
            dispatch, observation = events
            self.assertEqual(count, 2)
            self.assertEqual(dispatch.kind, "marker")
            self.assertEqual(dispatch.time_ms, 200)
            self.assertEqual(observation.kind, "observation")
            self.assertEqual(observation.payload["screen"]["review"], "manual")
            self.assertIsNone(observation.payload["backend"]["facts"]["selected_card"])
            self.assertIn("replay-1000.jpg", manifest["source"]["sha256"])
            with self.assertRaises(FileExistsError):
                build_clip(clip, root, root / "out")

    def test_encounter_import_preserves_rotation_gap_and_censored_result(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            clip = self.make_clip(root)
            del clip["receipt"]
            clip["source_kind"] = "paired-encounter"
            source = root / clip["id"]
            (source / "recording-ready.json").write_text(
                json.dumps({"frame": {"Utc": "0001-01-02T00:00:00.0000000Z"}})
            )
            (source / "encounter.json").write_text(
                json.dumps(
                    {
                        "videoComplete": True,
                        "inputSent": False,
                        "stopReason": "duration-cap",
                    }
                )
            )
            sample = {"kind": "tree", "observedUtcTicks": 864_005_000_000}
            (source / "trace.jsonl").write_text(json.dumps(sample))
            clip["traces"].append("next.jsonl")
            (source / "next.jsonl").write_text(
                json.dumps({**sample, "observedUtcTicks": 864_015_000_000})
            )
            clip["frames"][0].pop("expect")
            clip["frames"][0].pop("expect_candidates")
            path, count = build_clip(clip, root, root / "out")
            manifest, events = read_session(path)
            self.assertEqual(1, count)
            self.assertIsNone(next(iter(events)).payload["backend"])
            self.assertEqual("duration-cap", manifest["source"]["capture_stop"])
            self.assertFalse(manifest["source"]["terminal_reviewed"])
            self.assertEqual(2, len(manifest["source"]["observer_windows"]))

    def test_mismatch_fails_before_writing_session(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            clip = self.make_clip(root)
            clip["frames"][0]["expect"]["selected_card"] = False
            with self.assertRaisesRegex(ValueError, "recorded backend differs"):
                build_clip(clip, root, root / "out")
            self.assertFalse((root / "out").exists())

    def test_rejects_frame_outside_source_directory(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            clip = self.make_clip(root)
            clip["frames"][0]["file"] = "../unrelated.jpg"
            with self.assertRaisesRegex(ValueError, "Invalid evidence path"):
                build_clip(clip, root, root / "out")
            self.assertFalse((root / "out").exists())

    def make_screen_clip(self, root):
        (root / "recording").mkdir(parents=True)
        (root / "review").mkdir()
        (root / "recording/source-timestamps.json").write_text(
            json.dumps({"decoded": [0, 1000, 2000], "queue_rejected": 0})
        )
        (root / "recording/capture.mp4").write_bytes(b"synthetic video")
        (root / "review/waiting.jpg").write_bytes(b"synthetic frame")
        return {
            "id": "screen-test",
            "source_kind": "screen-only",
            "video": "recording/capture.mp4",
            "timestamps": "recording/source-timestamps.json",
            "frames": [
                {
                    "ms": 1000,
                    "file": "review/waiting.jpg",
                    "cue": "submitted-waiting",
                    "note": "Synthetic waiting panel",
                }
            ],
        }

    def test_screen_only_replay_needs_no_observer_clock_or_dispatch(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            path, count = build_clip(self.make_screen_clip(root), root, root / "out")
            manifest, events = read_session(path)
            (observation,) = events
            self.assertEqual(count, 1)
            self.assertEqual(observation.kind, "observation")
            self.assertEqual(observation.time_ms, 1000)
            self.assertEqual(observation.payload["reviewed_cue"], "submitted-waiting")
            self.assertEqual(set(observation.payload), {"reviewed_cue", "screen"})
            self.assertEqual(manifest["source"]["kind"], "screen-only")
            self.assertEqual(manifest["source"]["path_scope"], "captures-root")
            self.assertFalse(manifest["source"]["same_clock_as_other_clips"])
            self.assertEqual(
                set(manifest["source"]["sha256"]),
                {
                    "recording/capture.mp4",
                    "recording/source-timestamps.json",
                    "review/waiting.jpg",
                },
            )

    def test_screen_only_rejects_backend_and_dispatch_configuration(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            clip = self.make_screen_clip(root)
            for field, value in (
                ("receipt", "dispatch.json"),
                ("traces", []),
                ("clock", "anchor.json"),
                ("qualified", True),
            ):
                with self.subTest(field=field):
                    with self.assertRaisesRegex(ValueError, "Screen-only clips"):
                        build_clip({**clip, field: value}, root, root / "out")
            for field, value in (
                ("expect", {"hand_visible": True}),
                ("expect_candidates", ["Rebirth"]),
                ("sample", "tree"),
                ("recorded_dispatch", {}),
                ("action", "pass"),
            ):
                with self.subTest(field=field):
                    frame = {**clip["frames"][0], field: value}
                    with self.assertRaisesRegex(ValueError, "Screen-only frames"):
                        build_clip({**clip, "frames": [frame]}, root, root / "out")
            self.assertFalse((root / "out").exists())

    def test_screen_only_rejects_escaped_or_absolute_assets(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            clip = self.make_screen_clip(root)
            for field, value in (
                ("video", "../capture.mp4"),
                ("timestamps", "../source-timestamps.json"),
                ("video", str((root / "recording/capture.mp4").resolve())),
            ):
                with self.subTest(field=field, value=value):
                    with self.assertRaisesRegex(ValueError, "Invalid evidence path"):
                        build_clip({**clip, field: value}, root, root / "out")
            clip["frames"][0]["file"] = "../waiting.jpg"
            with self.assertRaisesRegex(ValueError, "Invalid evidence path"):
                build_clip(clip, root, root / "out")
            self.assertFalse((root / "out").exists())

    def test_screen_only_rejects_timestamp_outside_video(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            clip = self.make_screen_clip(root)
            clip["frames"][0]["ms"] = 2001
            with self.assertRaisesRegex(ValueError, "outside the recorded video"):
                build_clip(clip, root, root / "out")
            self.assertFalse((root / "out").exists())
