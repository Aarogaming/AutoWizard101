"""Backend registry core tests (qualified ingest, build pinning, events, atomic save)."""

import json
from pathlib import Path
import sys
import tempfile
import unittest

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))

from backend_registry import Registry


class RegistryTests(unittest.TestCase):
    def test_ingest_observed_value_and_event(self):
        r = Registry("w101")
        events = r.ingest(
            {"wizard.level": {"value": 7, "qualification": "observed"}},
            "client-object-registry-v1",
            "build1",
            now_ticks=100,
        )
        self.assertEqual(r.get("wizard.level"), 7)
        self.assertEqual(r.version, 1)
        self.assertEqual(
            events,
            [
                {
                    "key": "wizard.level",
                    "action": "added",
                    "qualification": "observed",
                    "previousQualification": None,
                }
            ],
        )
        self.assertEqual(r.entry("wizard.level")["source"], "client-object-registry-v1")

    def test_unknown_and_cross_build_ignored(self):
        r = Registry("w101", build_sha256="build1")
        events = r.ingest(
            {
                "a": {"value": 1, "qualification": "unknown"},
                "b": {"value": 2, "buildSha256": "other-build"},
            },
            "src",
            "build1",
            now_ticks=100,
        )
        self.assertEqual(events, [])
        self.assertIsNone(r.get("a"))
        self.assertIsNone(r.get("b"))
        self.assertEqual(r.version, 0)

    def test_update_and_quiet_noop(self):
        r = Registry("w101", build_sha256="build1")
        r.ingest({"x": 1}, "src", "build1", now_ticks=1)
        self.assertEqual(r.ingest({"x": 1}, "src", "build1", now_ticks=2), [])
        events = r.ingest({"x": 2}, "src", "build1", now_ticks=3)
        self.assertEqual(events[0]["action"], "updated")
        self.assertEqual(events[0]["previousQualification"], "candidate")
        self.assertEqual(r.version, 2)

    def test_atomic_save_load_roundtrip(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "nested" / "registry.json"
            r = Registry("w101", build_sha256="build1")
            r.ingest(
                {
                    "wizard.profile": {
                        "value": {"name": "Mae"},
                        "qualification": "observed",
                    }
                },
                "src",
                "build1",
                now_ticks=9,
            )
            r.save(path)
            self.assertFalse(list(path.parent.glob(".registry-*")))
            loaded = Registry.load(path)
            self.assertEqual(loaded.get("wizard.profile"), {"name": "Mae"})
            self.assertEqual(
                (loaded.game_id, loaded.version, loaded.build_sha256),
                ("w101", 1, "build1"),
            )

    def test_rejects_unsupported_registry_file(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "r.json"
            path.write_text(
                json.dumps({"schemaVersion": 99, "entries": {}}), encoding="utf-8"
            )
            with self.assertRaises(ValueError):
                Registry.load(path)


if __name__ == "__main__":
    unittest.main()
