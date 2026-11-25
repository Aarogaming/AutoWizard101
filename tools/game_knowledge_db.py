"""KnowledgeDb — runtime service for the Maelstrom game-knowledge store (G7).

Backed by research/game_knowledge_schema.sql (game-general schema; Wizard101 supplies the
first import per docs/GAME_KNOWLEDGE_DATABASE.md). Pure read/write wrapper; qualified
importers live elsewhere. Errors raise on contract violations.
"""

from __future__ import annotations

import sqlite3
from pathlib import Path

SCHEMA_PATH = (
    Path(__file__).resolve().parent.parent / "research" / "game_knowledge_schema.sql"
)

_ENTITY_KINDS = (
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
)


class KnowledgeDb:
    def __init__(self, path: str | Path = ":memory:"):
        self._conn = sqlite3.connect(str(path))
        self._conn.executescript(SCHEMA_PATH.read_text(encoding="utf-8"))
        self._conn.commit()

    def close(self) -> None:
        self._conn.close()

    def add_game(self, game_id: str, title: str, identity_note: str = "") -> None:
        self._conn.execute(
            "INSERT INTO games (game_id,title,identity_note) VALUES (?,?,?)",
            (game_id, title, identity_note),
        )
        self._conn.commit()

    def add_domain(self, game_id: str, domain_id: str, title: str) -> None:
        self._conn.execute(
            "INSERT INTO domains (game_id,domain_id,title) VALUES (?,?,?)",
            (game_id, domain_id, title),
        )
        self._conn.commit()

    def add_entity(
        self,
        entity_id: str,
        game_id: str,
        domain_id: str,
        kind: str,
        display_name: str,
        identity_note: str = "",
    ) -> None:
        if kind not in _ENTITY_KINDS:
            raise ValueError(f"unknown entity kind: {kind}")
        self._conn.execute(
            "INSERT INTO entities (entity_id,game_id,domain_id,kind,display_name,identity_note) VALUES (?,?,?,?,?,?)",
            (entity_id, game_id, domain_id, kind, display_name, identity_note),
        )
        self._conn.commit()

    def entities_for_game(self, game_id: str):
        return self._conn.execute(
            "SELECT entity_id, game_id, domain_id, kind, display_name FROM entities WHERE game_id=? ORDER BY entity_id",
            (game_id,),
        ).fetchall()

    def entity(self, entity_id: str):
        return self._conn.execute(
            "SELECT entity_id, game_id, domain_id, kind, display_name FROM entities WHERE entity_id=?",
            (entity_id,),
        ).fetchone()
