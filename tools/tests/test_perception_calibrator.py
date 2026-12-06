"""Offline tests for the G5 Q1 calibrator skeleton. Temp files only; no game, reader or live access."""

from pathlib import Path
import contextlib
import io
import json
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import perception_calibrator as pc
from perception_calibrator import CalibError, ReaderCalib, load_calib, parse_calib


class ParseTests(unittest.TestCase):
    def test_empty_object_gives_the_defaults(self):
        self.assertEqual(parse_calib({}), ReaderCalib())

    def test_valid_values_are_accepted_and_normalized(self):
        calib = parse_calib(
            {
                "layout_id": "r13-current",
                "health_max": [1, 5000],
                "pose_gain": 2,
                "pose_deadband": 0,
                "yaw_deg": [-90, 90.5],
            }
        )
        self.assertEqual(calib.layout_id, "r13-current")
        self.assertEqual(calib.health_max, (1, 5000))
        self.assertEqual(calib.pose_gain, 2.0)
        self.assertIsInstance(calib.pose_gain, float)
        self.assertEqual(calib.pose_deadband, 0.0)
        self.assertEqual(calib.yaw_deg, (-90.0, 90.5))

    def test_null_optional_fields_mean_default(self):
        self.assertEqual(
            parse_calib({"layout_id": None, "health_max": None, "yaw_deg": None}),
            ReaderCalib(),
        )

    def test_not_an_object_is_rejected(self):
        for bad in ([1], "x", 3, None):
            with self.subTest(bad=bad):
                with self.assertRaises(CalibError):
                    parse_calib(bad)

    def test_unknown_and_dunder_keys_are_rejected_not_ignored(self):
        for key in ("pose_gian", "__init__", "bogus"):
            with self.subTest(key=key):
                with self.assertRaises(CalibError) as ctx:
                    parse_calib({key: 1})
                self.assertIn(key, str(ctx.exception))

    def test_wrong_types_are_rejected(self):
        for bad in (
            {"pose_gain": "fast"},
            {"pose_gain": True},
            {"pose_deadband": "0.1"},
            {"layout_id": 5},
            {"layout_id": "  "},
            {"health_max": 100},
            {"health_max": [1]},
            {"health_max": [1, 2, 3]},
            {"health_max": [1.5, 10]},
            {"health_max": ["1", "10"]},
            {"yaw_deg": [0]},
            {"yaw_deg": "left"},
        ):
            with self.subTest(bad=bad):
                with self.assertRaises(CalibError):
                    parse_calib(bad)

    def test_ranges_and_signs_are_enforced(self):
        for bad in (
            {"pose_gain": 0},
            {"pose_gain": -1},
            {"pose_deadband": -0.01},
            {"health_max": [10, 1]},
            {"yaw_deg": [90, -90]},
        ):
            with self.subTest(bad=bad):
                with self.assertRaises(CalibError):
                    parse_calib(bad)

    def test_non_finite_numbers_are_rejected(self):
        for text in (
            '{"pose_gain": NaN}',
            '{"pose_deadband": Infinity}',
            '{"yaw_deg": [0, Infinity]}',
        ):
            with self.subTest(text=text):
                with self.assertRaises(CalibError):
                    parse_calib(json.loads(text))


class LoadTests(unittest.TestCase):
    def setUp(self):
        self._directory = tempfile.TemporaryDirectory()
        self.addCleanup(self._directory.cleanup)
        self.games = Path(self._directory.name)
        patch = mock.patch.object(pc, "GAMES", self.games)
        patch.start()
        self.addCleanup(patch.stop)

    def write(self, game, text):
        (self.games / game).mkdir(parents=True, exist_ok=True)
        (self.games / game / "calib.json").write_text(text, encoding="utf-8")

    def test_missing_game_is_none_not_an_error(self):
        self.assertIsNone(load_calib("nothing"))

    def test_valid_file_loads(self):
        self.write("w101", '{"pose_gain": 1.5}')
        self.assertEqual(load_calib("w101").pose_gain, 1.5)

    def test_bad_game_ids_are_rejected_before_touching_the_disk(self):
        for bad in ("", "../x", "a/b", "A", "x" * 65, ".hidden", None, 5):
            with self.subTest(bad=bad):
                with self.assertRaises(CalibError):
                    load_calib(bad)

    def test_invalid_json_and_invalid_content_raise(self):
        self.write("broken", "{not json")
        self.write("typo", '{"pose_gian": 1}')
        for game in ("broken", "typo"):
            with self.subTest(game=game):
                with self.assertRaises(CalibError):
                    load_calib(game)

    def test_oversized_file_is_rejected(self):
        self.write("big", '{"layout_id": "' + "x" * (pc.MAX_CALIB_BYTES + 1) + '"}')
        with self.assertRaises(CalibError):
            load_calib("big")


class CliTests(unittest.TestCase):
    def setUp(self):
        self._directory = tempfile.TemporaryDirectory()
        self.addCleanup(self._directory.cleanup)
        self.games = Path(self._directory.name)
        patch = mock.patch.object(pc, "GAMES", self.games)
        patch.start()
        self.addCleanup(patch.stop)

    def run_main(self, *args):
        out, err = io.StringIO(), io.StringIO()
        with mock.patch.object(sys, "argv", ["perception_calibrator.py", *args]):
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                code = pc.main()
        return code, out.getvalue(), err.getvalue()

    def test_show_missing_game_prints_null(self):
        code, out, _ = self.run_main("show", "nothing")
        self.assertEqual((code, out.strip()), (0, "null"))

    def test_show_valid_game_prints_json(self):
        (self.games / "w101").mkdir()
        (self.games / "w101" / "calib.json").write_text(
            '{"pose_gain": 2}', encoding="utf-8"
        )
        code, out, _ = self.run_main("show", "w101")
        self.assertEqual(code, 0)
        self.assertEqual(json.loads(out)["pose_gain"], 2.0)

    def test_show_invalid_game_exits_2_with_an_error(self):
        (self.games / "w101").mkdir()
        (self.games / "w101" / "calib.json").write_text(
            '{"bogus": 1}', encoding="utf-8"
        )
        code, out, err = self.run_main("show", "w101")
        self.assertEqual(code, 2)
        self.assertEqual(out, "")
        self.assertIn("bogus", err)

    def test_list_with_no_games_prints_nothing(self):
        self.assertEqual(self.run_main("list"), (0, "", ""))


if __name__ == "__main__":
    unittest.main()
