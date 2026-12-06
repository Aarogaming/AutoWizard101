from contextlib import redirect_stdout
from hashlib import sha256
from io import StringIO
import json
from pathlib import Path
import tempfile
import unittest

from tools.boss_wiki_resolver import BossWikiResolver, WIKI_JSON_PATH, main


class BossWikiResolverTests(unittest.TestCase):
    def save_dataset(self, *records):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        path = Path(folder.name) / "wiki.json"
        path.write_text(json.dumps(records), encoding="utf-8")
        return path

    @unittest.skipUnless(WIKI_JSON_PATH.is_file(), "Local wiki dataset is unavailable")
    def test_resolves_razele_only_in_full_wiki_zone(self):
        resolver = BossWikiResolver()
        result = resolver.resolve_exact(
            "  RAZELE the   TwoFaced ", " KHrysalis> BASTION  > TwoFace's Lair "
        )
        self.assertEqual(("matched", 1), (result.status, result.match_count))
        self.assertEqual("Razele the TwoFaced", result.profile.name)
        self.assertTrue(result.profile.is_boss)
        self.assertEqual("Life", result.profile.school)
        self.assertEqual(18880, result.profile.max_hp)
        self.assertEqual("unknown", result.profile.cheat_status)
        self.assertEqual("wizard101-companion", result.profile.source)
        self.assertTrue(result.profile.source_url.endswith("Razele_the_TwoFaced"))
        self.assertEqual(
            "missing",
            resolver.resolve_exact(result.profile.name, "Khrysalis > Bastion").status,
        )

    def test_exact_lookup_preserves_duplicate_records_in_same_zone(self):
        entry = {"Name": "Test Boss", "Zone": "World > Dungeon", "Health": "555"}
        resolver = BossWikiResolver(
            self.save_dataset(entry, entry, {**entry, "Zone": "World > Other Dungeon"})
        )
        duplicate = resolver.resolve_exact("Test Boss", "World > Dungeon")
        self.assertEqual(
            ("ambiguous", 2, None),
            (duplicate.status, duplicate.match_count, duplicate.profile),
        )
        other = resolver.resolve_exact("Test Boss", "World > Other Dungeon")
        self.assertEqual(("matched", 1), (other.status, other.match_count))
        nearby = resolver.resolve_exact("Test Boss", "World > Near Dungeon")
        self.assertEqual(
            ("missing", 0, None), (nearby.status, nearby.match_count, nearby.profile)
        )

    def test_exact_lookup_does_not_use_legacy_slug_or_substring(self):
        resolver = BossWikiResolver(
            self.save_dataset(
                {"Name": "Test Boss", "Zone": "World > Dungeon"},
                {"Name": "Test-Boss", "Zone": "World > Dungeon"},
            )
        )
        for name in ("Test Boss", "Test-Boss"):
            with self.subTest(name=name):
                result = resolver.resolve_exact(name, "World > Dungeon")
                self.assertEqual("matched", result.status)
                self.assertEqual(name, result.profile.name)
        self.assertEqual(
            "missing", resolver.resolve_exact("Test", "World>Dungeon").status
        )
        self.assertEqual("Test-Boss", resolver.resolve("testboss").name)
        self.assertEqual("Test Boss", resolver.resolve("Test").name)

    def read_report(self, path, name, zone):
        output = StringIO()
        with redirect_stdout(output):
            main(["--data", str(path), "--name", name, "--zone", zone])
        return json.loads(output.getvalue())

    def test_report_preserves_source_and_documented_cheats(self):
        entry = {
            "Name": "Test Boss",
            "Zone": "World > Dungeon",
            "Type": "Boss",
            "Source": "fixture",
            "SourceUrl": "https://example.test/boss",
            "SourceUpdatedAt": 12345.25,
            "Cheats": [{"text": "At turn start", "type": "trigger"}],
        }
        path = self.save_dataset(entry)
        report = self.read_report(path, entry["Name"], entry["Zone"])
        self.assertEqual(1, report["schema_version"])
        self.assertEqual("matched", report["status"])
        self.assertEqual(1, report["match_count"])
        self.assertEqual(
            sha256(path.read_bytes()).hexdigest(), report["dataset"]["sha256"]
        )
        self.assertFalse(report["action_authority"])
        self.assertEqual("documented", report["profile"]["cheat_status"])
        self.assertEqual(
            "At turn start", report["profile"]["cheats"][0]["trigger_text"]
        )
        self.assertEqual("fixture", report["profile"]["source"])
        self.assertEqual(entry["SourceUrl"], report["profile"]["source_url"])
        self.assertEqual(
            entry["SourceUpdatedAt"], report["profile"]["source_updated_at"]
        )

    def test_report_defaults_to_unknown_cheat_status_and_preserves_missing_source(self):
        path = self.save_dataset({"Name": "Test Boss", "Zone": "World", "Cheats": None})
        report = self.read_report(path, "Test Boss", "World")
        self.assertEqual("unknown", report["profile"]["cheat_status"])
        self.assertEqual([], report["profile"]["cheats"])
        self.assertIsNone(report["profile"]["max_hp"])
        self.assertEqual(0, BossWikiResolver(path).resolve("Test Boss").max_hp)
        missing = self.read_report(path.with_name("missing.json"), "Test Boss", "World")
        self.assertEqual("missing", missing["status"])
        self.assertIsNone(missing["profile"])
        self.assertIsNone(missing["dataset"]["sha256"])
