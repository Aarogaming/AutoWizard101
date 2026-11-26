"""Read-only KnowledgeDb query tests: filters preserve qualification, no mutation."""

from pathlib import Path
import sys
import tempfile
import unittest

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))

from game_knowledge_query import query  # noqa: E402
from import_amber_research import import_research  # noqa: E402

INPUT = TOOLS.parent / "research/amber-farming-20261125.json"


class KnowledgeQueryTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.bundle = Path(self.directory.name) / "knowledge.db"
        import_research(INPUT, self.bundle)

    def test_entity_filters(self):
        result = query(self.bundle, "entities", kind="mechanic")
        self.assertEqual(result["count"], 6)
        single = query(
            self.bundle, "entities", entity_id="maelstrom.entity.amber-cronus"
        )
        self.assertEqual(single["count"], 1)
        self.assertEqual(single["entities"][0]["display_name"], "Cronus")

    def test_claim_filters_preserve_uncertainty(self):
        disputed = query(self.bundle, "claims", uncertainty="disputed")
        self.assertEqual(disputed["count"], 1)
        self.assertEqual(disputed["claims"][0]["realm"], "unknown")
        tentative = query(self.bundle, "claims", uncertainty="tentative")
        self.assertEqual(tentative["count"], 4)

    def test_search_finds_claim_text(self):
        self.assertGreaterEqual(query(self.bundle, "search", text="trap")["count"], 1)
        self.assertEqual(query(self.bundle, "search", text="no-such-text")["count"], 0)

    def test_bad_filter_and_missing_bundle_rejected(self):
        with self.assertRaises(ValueError):
            query(self.bundle, "claims", uncertainty="verified")
        with self.assertRaises(ValueError):
            query(Path(self.directory.name) / "absent.db", "claims")


if __name__ == "__main__":
    unittest.main()
