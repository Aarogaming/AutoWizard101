"""Offline tests for Phase 2 knowledge revision indexing & unlabeled scorecard coverage."""

import sqlite3
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TOOLS = ROOT / "tools"
sys.path.insert(0, str(TOOLS))

from eval_reader_precision_recall import score_with_unlabeled
from game_knowledge_index import build_revision_index


class Phase2KnowledgeAndScorecardTests(unittest.TestCase):
    def test_build_revision_index_borrows_entities_and_relationships(self):
        schema = (ROOT / "research" / "game_knowledge_schema.sql").read_text(
            encoding="utf-8"
        )
        with tempfile.TemporaryDirectory() as tmp:
            db = Path(tmp) / "knowledge.sqlite"
            conn = sqlite3.connect(db)
            conn.executescript(schema)
            conn.execute(
                "INSERT INTO games(game_id, title) VALUES ('maelstrom.game.w101', 'Wizard101')"
            )
            conn.execute(
                "INSERT INTO domains(game_id, domain_id, title) VALUES ('maelstrom.game.w101', 'combat', 'Combat')"
            )
            conn.execute(
                "INSERT INTO entities(entity_id, game_id, domain_id, kind, display_name) "
                "VALUES ('maelstrom.entity.spell.power_link', 'maelstrom.game.w101', 'combat', 'spell', 'Power Link')"
            )
            conn.execute(
                "INSERT INTO entities(entity_id, game_id, domain_id, kind, display_name) "
                "VALUES ('maelstrom.entity.enemy.twoface', 'maelstrom.game.w101', 'combat', 'enemy', 'Twoface')"
            )
            conn.execute(
                "INSERT INTO relationships(relationship_id, game_id, subject_entity_id, type_id, object_entity_id) "
                "VALUES ('maelstrom.relationship.1', 'maelstrom.game.w101', 'maelstrom.entity.spell.power_link', 'uses', 'maelstrom.entity.enemy.twoface')"
            )
            conn.commit()
            conn.close()

            idx = build_revision_index(db, "maelstrom.game.w101")
            self.assertTrue(idx.pack_revision.startswith("rev-"))
            self.assertEqual(
                idx.borrow_by_name("power link")["entity_id"],
                "maelstrom.entity.spell.power_link",
            )
            self.assertEqual(
                len(idx.borrow_outgoing("maelstrom.entity.spell.power_link")), 1
            )

    def test_unlabeled_frames_marked_unscored_with_coverage(self):
        samples = [
            {"expected": "menu", "predicted": "menu"},
            {"expected": None, "predicted": "menu"},
            {"expected": None, "predicted": "combat"},
        ]
        res = score_with_unlabeled(samples)
        self.assertEqual(res["samples"], 3)
        self.assertEqual(res["scored"], 1)
        self.assertEqual(res["unscored"], 2)
        self.assertAlmostEqual(res["labeled_coverage"], 1.0 / 3.0)
        self.assertEqual(res["classes"]["menu"]["precision"], 1.0)


if __name__ == "__main__":
    unittest.main()
