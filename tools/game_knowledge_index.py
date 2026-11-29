#!/usr/bin/env python
"""game_knowledge_index.py — Compiles immutable per-revision knowledge lookup indexes from SQLite.

Avoids per-tick JSON reconstruction by compiling an O(1) dictionary index keyed by
(game_id, pack_revision) directly from a research/game_knowledge_schema.sql SQLite database.
"""

from __future__ import annotations

import hashlib
import json
import sqlite3
from dataclasses import dataclass
from pathlib import Path


@dataclass(frozen=True)
class KnowledgeRevisionSnapshot:
    game_id: str
    pack_revision: str
    entities_by_id: dict[str, dict]
    entities_by_name: dict[str, str]
    outgoing_relationships: dict[str, list[dict]]

    def borrow_entity(self, entity_id: str) -> dict | None:
        return self.entities_by_id.get(entity_id)

    def borrow_by_name(self, display_name: str) -> dict | None:
        eid = self.entities_by_name.get(display_name.strip().lower())
        return self.entities_by_id.get(eid) if eid else None

    def borrow_outgoing(self, entity_id: str) -> list[dict]:
        return self.outgoing_relationships.get(entity_id, [])


def build_revision_index(
    db_path: Path, game_id: str, pack_revision: str | None = None
) -> KnowledgeRevisionSnapshot:
    """Read SQLite once and build an immutable per-revision lookup index."""
    if not db_path.is_file():
        raise FileNotFoundError(f"Knowledge SQLite DB not found: {db_path}")

    conn = sqlite3.connect(f"file:{db_path}?mode=ro", uri=True)
    conn.row_factory = sqlite3.Row
    try:
        entities_rows = conn.execute(
            "SELECT entity_id, game_id, domain_id, kind, display_name, identity_note "
            "FROM entities WHERE game_id = ? ORDER BY entity_id",
            (game_id,),
        ).fetchall()
        rel_rows = conn.execute(
            "SELECT relationship_id, subject_entity_id, type_id, object_entity_id "
            "FROM relationships WHERE game_id = ? ORDER BY relationship_id",
            (game_id,),
        ).fetchall()
    finally:
        conn.close()

    entities_by_id: dict[str, dict] = {}
    entities_by_name: dict[str, str] = {}
    outgoing: dict[str, list[dict]] = {}

    hasher = hashlib.sha256()
    for row in entities_rows:
        item = dict(row)
        eid = item["entity_id"]
        entities_by_id[eid] = item
        entities_by_name[item["display_name"].strip().lower()] = eid
        hasher.update(json.dumps(item, sort_keys=True).encode("utf-8"))

    for row in rel_rows:
        rel = dict(row)
        outgoing.setdefault(rel["subject_entity_id"], []).append(rel)
        hasher.update(json.dumps(rel, sort_keys=True).encode("utf-8"))

    rev = pack_revision or f"rev-{hasher.hexdigest()[:12]}"
    return KnowledgeRevisionSnapshot(
        game_id=game_id,
        pack_revision=rev,
        entities_by_id=entities_by_id,
        entities_by_name=entities_by_name,
        outgoing_relationships=outgoing,
    )
