"""Candidate Amber research import tests: uncertainty preserved, no overwrite, no authority."""

import json
from pathlib import Path
import sqlite3
import sys
import tempfile
import unittest

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))

from import_amber_research import import_research  # noqa: E402

INPUT = TOOLS.parent / "research/amber-farming-20261125.json"


class AmberResearchImportTests(unittest.TestCase):
    def test_import_records_candidate_claims_with_realms_unknown(self):
        with tempfile.TemporaryDirectory() as tmp:
            output = Path(tmp) / "knowledge.db"
            result = import_research(INPUT, output)
            self.assertEqual(result["methods"], 6)
            connection = sqlite3.connect(output)
            try:
                self.assertEqual(
                    connection.execute("select count(*) from entities").fetchone()[0], 6
                )
                self.assertEqual(
                    connection.execute("select count(*) from claims").fetchone()[0], 6
                )
                self.assertEqual(
                    connection.execute(
                        "select count(*) from claims where realm='unknown'"
                    ).fetchone()[0],
                    6,
                )
                self.assertEqual(
                    connection.execute(
                        "select count(*) from claim_evidence where stance='context'"
                    ).fetchone()[0],
                    6,
                )
                self.assertEqual(
                    connection.execute(
                        "select count(*) from claims where uncertainty='disputed'"
                    ).fetchone()[0],
                    1,
                )
            finally:
                connection.close()

    def test_refuses_to_overwrite_existing_bundle(self):
        with tempfile.TemporaryDirectory() as tmp:
            output = Path(tmp) / "knowledge.db"
            output.write_bytes(b"existing")
            with self.assertRaises(ValueError):
                import_research(INPUT, output)

    def test_rejects_unsupported_document(self):
        with tempfile.TemporaryDirectory() as tmp:
            bad = Path(tmp) / "bad.json"
            bad.write_text(json.dumps({"schemaVersion": 99}), encoding="utf-8")
            with self.assertRaises(ValueError):
                import_research(bad, Path(tmp) / "out.db")


if __name__ == "__main__":
    unittest.main()
