import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from game_knowledge_db import KnowledgeDb


class GameKnowledgeDbTests(unittest.TestCase):
    def test_add_game_entity_and_query(self):
        db = KnowledgeDb()
        try:
            db.add_game("maelstrom.game.w101-test", "Wizard101 Test")
            db.add_domain("maelstrom.game.w101-test", "path", "Path")
            db.add_entity(
                "maelstrom.entity.w101-test.1",
                "maelstrom.game.w101-test",
                "path",
                "quest",
                "Test Quest",
            )
            self.assertEqual(1, len(db.entities_for_game("maelstrom.game.w101-test")))
            row = db.entity("maelstrom.entity.w101-test.1")
            self.assertEqual(("quest", "Test Quest"), (row[3], row[4]))
        finally:
            db.close()

    def test_rejects_unknown_kind(self):
        db = KnowledgeDb()
        try:
            with self.assertRaises(ValueError):
                db.add_entity("maelstrom.entity.x", "g", "d", "bogus", "X")
        finally:
            db.close()


if __name__ == "__main__":
    unittest.main()
