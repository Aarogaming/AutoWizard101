"""Offline tests for games/w101/calib.json integration & Step 3 qualification preflight."""

import json
import math
import struct
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import perception_calibrator as pc
import prepare_live_qualification as plq
import w101_pose_reader as wpr


class W101CalibrationIntegrationTests(unittest.IsolatedAsyncioTestCase):
    def test_repo_ships_valid_w101_calib_json(self):
        calib = pc.load_calib("w101")
        self.assertIsNotNone(calib)
        self.assertEqual(wpr.LAYOUT_ID, calib.layout_id)
        self.assertGreater(calib.pose_gain, 0)
        self.assertGreaterEqual(calib.pose_deadband, 0)

    async def test_read_pose_calibrated_uses_w101_calib(self):
        body = 0x10000
        values = {
            body + 72: struct.pack("<Q", 0x20000),
            body + 0x474: struct.pack("<I", 8),
            body + 88: struct.pack("<6f", 12.0, 24.0, 36.0, 0.0, 0.0, 1.0),
        }

        async def read(address, _count):
            return values[address]

        result = await wpr.read_pose_calibrated(read, body, game_id="w101")
        self.assertEqual("candidate", result["status"])
        self.assertIn("calib", result)
        self.assertEqual(wpr.LAYOUT_ID, result["calib"]["layoutId"])

    async def test_read_pose_calibrated_rejects_out_of_range_yaw_and_bad_calib(self):
        body = 0x10000
        values = {
            body + 72: struct.pack("<Q", 0x20000),
            body + 0x474: struct.pack("<I", 8),
            body
            + 88: struct.pack("<6f", 12.0, 24.0, 36.0, 0.0, 0.0, math.radians(170.0)),
        }

        async def read(address, _count):
            return values[address]

        narrow = pc.ReaderCalib(layout_id=wpr.LAYOUT_ID, yaw_deg=(-45.0, 45.0))
        with mock.patch.object(wpr, "load_w101_calib", return_value=narrow):
            res = await wpr.read_pose_calibrated(read, body, game_id="w101")
        self.assertEqual("unknown", res["status"])
        self.assertEqual("yaw-out-of-calib-bounds", res["reason"])

        with mock.patch.object(
            wpr, "load_w101_calib", side_effect=pc.CalibError("bad-field")
        ):
            bad_res = await wpr.read_pose_calibrated(read, body, game_id="w101")
        self.assertEqual("unknown", bad_res["status"])
        self.assertIn("invalid-calib", bad_res["reason"])


class LiveQualificationPreflightTests(unittest.TestCase):
    def test_preflight_validates_repo_calibs_and_emits_5_gates(self):
        report = plq.run_preflight()
        names = {c["name"]: c for c in report["checks"]}
        self.assertTrue(names["calib_w101_schema"]["ok"])
        self.assertTrue(names["hud_calib_schema"]["ok"])
        self.assertEqual(5, len(report["suites"]))

    def test_preflight_detects_missing_hud_calib(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            report = plq.run_preflight(root)
            self.assertFalse(report["readyForLiveQualification"])
            names = {c["name"]: c for c in report["checks"]}
            self.assertFalse(names["hud_calib_schema"]["ok"])
            self.assertFalse(names["native_ffi_release_dll"]["ok"])


if __name__ == "__main__":
    unittest.main()
