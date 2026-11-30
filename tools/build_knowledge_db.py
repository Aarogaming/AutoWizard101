#!/usr/bin/env python
"""Compile research/game_knowledge_schema.sql into a validated SQLite database."""

from __future__ import annotations

import argparse
import sqlite3
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DEFAULT_SCHEMA = ROOT / "research" / "game_knowledge_schema.sql"


def build_knowledge_db(
    output_path: Path, schema_path: Path = DEFAULT_SCHEMA
) -> dict[str, object]:
    """Create a fresh SQLite knowledge database from ``schema_path`` and verify integrity."""
    if not schema_path.is_file():
        raise FileNotFoundError(f"schema file not found: {schema_path}")
    sql = schema_path.read_text(encoding="utf-8")
    output_path.parent.mkdir(parents=True, exist_ok=True)
    if output_path.exists():
        output_path.unlink()

    conn = sqlite3.connect(str(output_path))
    try:
        conn.execute("PRAGMA foreign_keys = ON;")
        conn.executescript(sql)
        integrity = conn.execute("PRAGMA integrity_check;").fetchone()
        if not integrity or integrity[0] != "ok":
            raise RuntimeError(f"sqlite integrity_check failed: {integrity}")
        rel_count = conn.execute("SELECT COUNT(*) FROM relationship_types;").fetchone()[
            0
        ]
        table_rows = conn.execute(
            "SELECT name FROM sqlite_master WHERE type='table' ORDER BY name;"
        ).fetchall()
        return {
            "output": str(output_path),
            "schema": str(schema_path),
            "tables": [row[0] for row in table_rows],
            "relationship_types": int(rel_count),
            "integrity": "ok",
        }
    finally:
        conn.close()


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Build Maelstrom SQLite knowledge DB.")
    parser.add_argument("output", type=Path, help="Output .db file path")
    parser.add_argument(
        "--schema", type=Path, default=DEFAULT_SCHEMA, help="Schema SQL file"
    )
    args = parser.parse_args(argv)
    summary = build_knowledge_db(args.output, args.schema)
    print(
        f"Built {summary['output']} ({len(summary['tables'])} tables, integrity={summary['integrity']})"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
