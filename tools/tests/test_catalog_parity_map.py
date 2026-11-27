"""G12 parity map exercised against the real catalogs, read-only and offline."""

from pathlib import Path
import sys
import unittest

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))

from catalog_parity_map import build_map, native_facts, unwired_tools
from check_catalog_parity import native_ids


class CatalogParityMapTests(unittest.TestCase):
    def test_native_facts_match_parity_tool_ids(self):
        facts = native_facts()
        self.assertEqual(sorted(f["id"] for f in facts), native_ids())
        # The catalog grows over time; assert consistency, never a frozen count.
        self.assertGreaterEqual(len(facts), 29)

    def test_aliases_resolve_to_canonical_ids(self):
        mapping = build_map()
        canonical = set(mapping["native_fact_ids"])
        self.assertEqual(mapping["native_aliases"]["Health.Current"], "health")
        self.assertEqual(mapping["native_aliases"]["Mana.Max"], "mana.max")
        for alias, target in mapping["native_aliases"].items():
            self.assertIn(target, canonical)
            self.assertNotEqual(alias, target)

    def test_fact_surface_mirrors_whole_catalog(self):
        mapping = build_map()
        surface = mapping["fact_surfaces"]["maelstrom_get_w101_facts"]
        self.assertEqual(surface["deck_command"], "facts")
        self.assertEqual(surface["mirrors_native_ids"], mapping["native_fact_ids"])

    def test_unavailable_producers_are_flagged(self):
        mapping = build_map()
        self.assertEqual(
            mapping["native_unavailable_producers"],
            ["area", "inventory", "navigation.arrived", "quest.id", "quest.type"],
        )

    def test_unwired_circuit_tools_detected(self):
        self.assertEqual(
            unwired_tools(),
            ["maelstrom_read_circuit_bus", "maelstrom_read_circuit_snapshot"],
        )
        mapping = build_map()
        for name in mapping["unwired_mcp_tools"]:
            self.assertIn(name, mapping["mcp_tools"])
            self.assertNotIn(name, mapping["fact_surfaces"])


if __name__ == "__main__":
    unittest.main()
