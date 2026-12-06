#!/usr/bin/env python
"""game_knowledge_query.py — read-only queries over an offline KnowledgeDb bundle.

List entities/claims with qualification filters and search statement text. Never mutates,
never contacts a game, and never turns a candidate claim into an observed fact.
"""

from __future__ import annotations

import argparse
import json
import sqlite3
import sys
from pathlib import Path

UNCERTAINTIES = frozenset(
    {"unknown", "tentative", "documented", "corroborated", "disputed"}
)
KINDS = frozenset(
    {
        "quest",
        "area",
        "route",
        "spell",
        "enemy",
        "item",
        "pet",
        "minigame",
        "npc",
        "mechanic",
        "resource",
        "other",
    }
)


def query(
    bundle: Path,
    command: str,
    *,
    kind: str | None = None,
    uncertainty: str | None = None,
    text: str | None = None,
    entity_id: str | None = None,
    limit: int = 50,
) -> dict:
    if kind and kind not in KINDS:
        raise ValueError("unknown entity kind")
    if uncertainty and uncertainty not in UNCERTAINTIES:
        raise ValueError("unknown uncertainty")
    if not bundle.is_file():
        raise ValueError("knowledge bundle not found")
    connection = sqlite3.connect(f"file:{bundle}?mode=ro", uri=True)
    try:
        if command == "entities":
            sql = "SELECT entity_id, domain_id, kind, display_name, identity_note FROM entities WHERE 1=1"
            args: list[object] = []
            if kind:
                sql += " AND kind=?"
                args.append(kind)
            if entity_id:
                sql += " AND entity_id=?"
                args.append(entity_id)
            if text:
                sql += " AND (display_name LIKE ? OR identity_note LIKE ?)"
                args += [f"%{text}%", f"%{text}%"]
            sql += " ORDER BY entity_id LIMIT ?"
            args.append(limit)
            rows = connection.execute(sql, args).fetchall()
            return {
                "command": command,
                "count": len(rows),
                "entities": [
                    dict(
                        zip(
                            (
                                "entity_id",
                                "domain_id",
                                "kind",
                                "display_name",
                                "identity_note",
                            ),
                            row,
                        )
                    )
                    for row in rows
                ],
            }
        # Join the primary source revision for provenance without exposing its locator as fact.
        sql = """SELECT c.claim_id, ser.entity_id, c.statement, c.uncertainty, c.realm,
                        c.authored_by, sr.content_sha256
                 FROM claims c
                 JOIN claim_series ser ON ser.series_id=c.series_id
                 JOIN source_revisions sr ON sr.source_revision_id=c.primary_source_revision_id
                 WHERE 1=1"""
        args = []
        if uncertainty:
            sql += " AND c.uncertainty=?"
            args.append(uncertainty)
        if entity_id:
            sql += " AND ser.entity_id=?"
            args.append(entity_id)
        if text:
            sql += " AND c.statement LIKE ?"
            args.append(f"%{text}%")
        sql += " ORDER BY c.claim_id LIMIT ?"
        args.append(limit)
        rows = connection.execute(sql, args).fetchall()
        return {
            "command": command,
            "count": len(rows),
            "claims": [
                dict(
                    zip(
                        (
                            "claim_id",
                            "entity_id",
                            "statement",
                            "uncertainty",
                            "realm",
                            "authored_by",
                            "source_sha256",
                        ),
                        row,
                    )
                )
                for row in rows
            ],
        }
    finally:
        connection.close()


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("bundle", type=Path)
    sub = ap.add_subparsers(dest="command", required=True)
    for name in ("entities", "claims", "search"):
        parser = sub.add_parser(name)
        parser.add_argument("--kind", default=None)
        parser.add_argument("--uncertainty", default=None)
        parser.add_argument("--entity-id", default=None)
        parser.add_argument("--text", default=None)
        parser.add_argument("--limit", type=int, default=50)
    args = ap.parse_args()
    try:
        result = query(
            args.bundle,
            args.command,
            kind=args.kind,
            uncertainty=args.uncertainty,
            entity_id=args.entity_id,
            text=args.text,
            limit=args.limit,
        )
    except (ValueError, sqlite3.Error) as error:
        print("ERROR: " + str(error), file=sys.stderr)
        return 2
    print(json.dumps(result, indent=2, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
