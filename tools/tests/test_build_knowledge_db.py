"""Offline tests for tools/build_knowledge_db.py."""

from __future__ import annotations

import sqlite3
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TOOLS = ROOT / "tools"
sys.path.insert(0, str(TOOLS))

from build_knowledge_db import build_knowledge_db  # noqa: E402


class BuildKnowledgeDbTests(unittest.TestCase):
    def test_compiles_schema_and_enforces_integrity(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            db_path = Path(tmp) / "game_knowledge.db"
            summary = build_knowledge_db(db_path)
            self.assertEqual(summary["integrity"], "ok")
            self.assertGreaterEqual(summary["relationship_types"], 7)
            self.assertIn("knowledge_schema", summary["tables"])
            self.assertIn("entities", summary["tables"])

            conn = sqlite3.connect(str(db_path))
            try:
                conn.execute("PRAGMA foreign_keys = ON;")
                ver = conn.execute("SELECT version FROM knowledge_schema;").fetchone()
                self.assertEqual(ver, (1,))
            finally:
                conn.close()


if __name__ == "__main__":
    unittest.main()
