"""Loop timing report tests (synthetic reports only)."""

import io
import json
from contextlib import redirect_stdout
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import loop_timing_report as report  # noqa: E402


def stats(p50, p95, worst, n=10):
    return dict(N=n, P50=p50, P95=p95, Max=worst)


class LoopTimingReportTests(unittest.TestCase):
    def test_reads_timing_blocks_and_skips_reports_without_one(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            (root / "run1").mkdir()
            (root / "run1" / "doodle-doug-play.json").write_text(
                json.dumps(
                    dict(
                        reason="end-panel",
                        timing=dict(
                            frames=100,
                            inputs=40,
                            captureToReadMs=stats(12, 20, 31),
                            decideMs=stats(1.5, 3, 6),
                            dispatchMs=stats(30, 45, 60, 40),
                            captureToInputMs=stats(44, 66, 90, 40),
                        ),
                    )
                ),
                encoding="utf-8",
            )
            (root / "run2").mkdir()
            (root / "run2" / "skull-riders-play.json").write_text(
                json.dumps(dict(reason="old run without timing")), encoding="utf-8"
            )
            (root / "run3").mkdir()
            (root / "run3" / "hot-shots-play.json").write_text(
                "not json", encoding="utf-8"
            )
            out = io.StringIO()
            with redirect_stdout(out):
                report.main([str(root), "--json"])
            rows = json.loads(out.getvalue())
            self.assertEqual(1, len(rows))
            self.assertEqual("doodle-doug-play.json", rows[0]["report"])
            self.assertEqual(66, rows[0]["captureToInputMs"]["P95"])
            table = io.StringIO()
            with redirect_stdout(table):
                report.main([str(root)])
            self.assertIn("44/66/90", table.getvalue())

    def test_says_plainly_when_nothing_has_timing_yet(self):
        with tempfile.TemporaryDirectory() as folder:
            out = io.StringIO()
            with redirect_stdout(out):
                report.main([folder])
            self.assertIn("No play reports with timing yet", out.getvalue())


if __name__ == "__main__":
    unittest.main()
