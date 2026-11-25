"""Offline tests for the G6 driver skeleton. Everything here is a stub: no window, game or input is touched."""

from pathlib import Path
import contextlib
import io
import json
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import measure_reaction_latency as m


class RunCycleTests(unittest.TestCase):
    def test_calls_the_four_stages_in_order_and_reports_every_delta(self):
        calls = []

        def perceive():
            calls.append("perceive")
            return {"frame": 1}

        def decide(frame):
            calls.append(("decide", frame))
            return "go"

        def dispatch(proposal):
            calls.append(("dispatch", proposal))

        def observe():
            calls.append("observe")
            return {"status": "x"}

        receipt = m.run_cycle(perceive, decide, dispatch, observe)
        self.assertEqual(
            calls, ["perceive", ("decide", {"frame": 1}), ("dispatch", "go"), "observe"]
        )
        for key in (
            "perception_ms",
            "decision_ms",
            "dispatch_ms",
            "observed_ms",
            "response_gap_ms",
            "total_ms",
        ):
            self.assertGreaterEqual(receipt[key], 0.0, key)
        self.assertEqual(receipt["observed"], {"status": "x"})
        self.assertGreaterEqual(receipt["total_ms"], receipt["response_gap_ms"])

    def test_deltas_follow_the_injected_clock(self):
        ticks = iter([10.0, 10.001, 10.003, 10.006, 10.010])
        with mock.patch.object(m, "_ts", lambda: next(ticks)):
            receipt = m.run_cycle(
                lambda: {}, lambda f: None, lambda p: None, lambda: {}
            )
        self.assertEqual(receipt["perception_ms"], 1.0)
        self.assertEqual(receipt["decision_ms"], 2.0)
        self.assertEqual(receipt["dispatch_ms"], 3.0)
        self.assertEqual(receipt["observed_ms"], 4.0)
        self.assertEqual(receipt["response_gap_ms"], 9.0)
        self.assertEqual(receipt["total_ms"], 10.0)


class StatsTests(unittest.TestCase):
    def test_percentiles_and_extremes(self):
        stats = m.p_stats([5.0, 1.0, 3.0, 2.0, 4.0])
        self.assertEqual(stats["n"], 5)
        self.assertEqual(stats["mean_ms"], 3.0)
        self.assertEqual(stats["p50_ms"], 3.0)
        self.assertEqual(stats["worst_ms"], 5.0)

    def test_single_value(self):
        stats = m.p_stats([7.5])
        self.assertEqual(
            (stats["n"], stats["p50_ms"], stats["p99_ms"], stats["worst_ms"]),
            (1, 7.5, 7.5, 7.5),
        )


class StubLabelTests(unittest.TestCase):
    def test_every_run_all_receipt_is_labelled_a_stub_and_names_the_unused_target(self):
        receipts = list(m.run_all("Some Window", 3))
        self.assertEqual(len(receipts), 3)
        for receipt in receipts:
            self.assertEqual(receipt["mode"], m.STUB_MODE)
            self.assertEqual(receipt["target_requested"], "Some Window")
            self.assertEqual(receipt["observed"], {"status": "offline-smoke"})

    def test_main_without_a_target_exits_3_and_writes_nothing(self):
        with tempfile.TemporaryDirectory() as directory:
            receipt = Path(directory) / "r.jsonl"
            out, err = io.StringIO(), io.StringIO()
            with mock.patch.object(sys, "argv", ["x", "--receipt", str(receipt)]):
                with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                    code = m.main()
            self.assertEqual(code, 3)
            self.assertFalse(receipt.exists())

    def test_main_with_a_target_labels_the_receipts_and_the_summary_as_a_stub(self):
        with tempfile.TemporaryDirectory() as directory:
            receipt = Path(directory) / "nested" / "r.jsonl"
            out, err = io.StringIO(), io.StringIO()
            argv = [
                "x",
                "--target",
                "Some Window",
                "--runs",
                "2",
                "--receipt",
                str(receipt),
            ]
            with mock.patch.object(sys, "argv", argv):
                with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                    code = m.main()
            self.assertEqual(code, 0)
            lines = [
                json.loads(line)
                for line in receipt.read_text(encoding="utf-8").splitlines()
            ]
            self.assertEqual(len(lines), 2)
            self.assertTrue(all(line["mode"] == m.STUB_MODE for line in lines))
            summary = json.loads(out.getvalue())
            self.assertEqual(summary["mode"], m.STUB_MODE)
            self.assertEqual(summary["runs"], 2)
            self.assertIn("not the game", err.getvalue())


if __name__ == "__main__":
    unittest.main()
