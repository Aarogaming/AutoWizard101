"""Hypothesis ledger CLI tests (read-only status and permission-gated investigations)."""

import json
from pathlib import Path
import sys
import tempfile
import unittest

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))

from hypothesis_ledger_cli import investigations, status  # noqa: E402
from w101_hypothesis_ledger import (  # noqa: E402
    OPEN,
    Hypothesis,
    Ledger,
    _hypothesis_id,
    _statement,
    save,
)


class LedgerCliTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.path = Path(self.directory.name) / "ledger.json"
        self.build = "b" * 64
        save(
            Ledger(
                [
                    Hypothesis(
                        _hypothesis_id(self.build, "changed", "A::m"),
                        self.build,
                        "changed",
                        "A::m",
                        _statement("changed", "A::m", self.build),
                        OPEN,
                    )
                ]
            ),
            str(self.path),
        )

    def test_status_counts_and_blockers(self):
        result = status(self.path, self.build)
        self.assertEqual(result["total"], 1)
        self.assertEqual(result["statuses"], {"open": 1})
        self.assertFalse(result["promotion_ready"])
        self.assertTrue(result["promotion_blockers"])

    def test_investigations_fail_closed_without_permission(self):
        self.assertEqual(investigations(self.path, self.build, False)["count"], 0)
        result = investigations(self.path, self.build, True)
        self.assertEqual(result["count"], 1)
        self.assertEqual(result["items"][0]["subject"], "A::m")

    def test_missing_file_reports_zero_ledger_not_crash(self):
        self.assertEqual(
            status(Path(self.directory.name) / "absent.json", self.build)["total"], 0
        )


if __name__ == "__main__":
    unittest.main()
