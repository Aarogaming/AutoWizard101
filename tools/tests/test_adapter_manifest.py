"""Offline tests for tools/adapter_manifest.py (AdapterManifest + Skeleton schema v0)."""

import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from adapter_manifest import ManifestError, load_manifest, validate_manifest


class AdapterManifestTests(unittest.TestCase):
    def test_valid_manifest_passes(self):
        manifest = validate_manifest(
            {
                "schema_version": 1,
                "game_id": "minecraft",
                "pack_revision": "mc-v0.1.0",
                "inherits_skills": ["skill.locomotion.wasd3d", "skill.hud.bar_gauges"],
                "provides_data": {
                    "vital.health_ratio": {
                        "kind": "bar_gauge",
                        "roi_key": "hud.hearts",
                        "orientation": "horizontal",
                    },
                    "hud.chest_icon": {
                        "kind": "template_match",
                        "template_id": "chest",
                        "min_confidence": 0.9,
                    },
                },
                "requires_functions": {
                    "MoveForward": {
                        "trigger": {"Key": 87},
                        "revision": 1,
                        "status": "Verified",
                    }
                },
                "skeleton_slots": {
                    "Interact": {
                        "slot_kind": "control_binding",
                        "status": "Candidate",
                        "active_revision": 1,
                    }
                },
            }
        )
        self.assertEqual("minecraft", manifest["game_id"])

    def test_rejects_unknown_keys_and_invalid_fields(self):
        for bad in (
            {"schema_version": 2, "game_id": "mc", "pack_revision": "1"},
            {"schema_version": 1, "game_id": "MC!", "pack_revision": "1"},
            {"schema_version": 1, "game_id": "mc", "pack_revision": "1", "extra": 1},
            {
                "schema_version": 1,
                "game_id": "mc",
                "pack_revision": "1",
                "provides_data": {"x": {"kind": "unknown_sensor"}},
            },
            {
                "schema_version": 1,
                "game_id": "mc",
                "pack_revision": "1",
                "provides_data": {
                    "x": {"kind": "template_match", "min_confidence": 1.5}
                },
            },
            {
                "schema_version": 1,
                "game_id": "mc",
                "pack_revision": "1",
                "requires_functions": {"Walk": {"revision": 0, "status": "Verified"}},
            },
        ):
            with self.subTest(bad=bad):
                with self.assertRaises(ManifestError):
                    validate_manifest(bad)

    def test_load_manifest_from_file(self):
        with tempfile.TemporaryDirectory() as tmp:
            p = Path(tmp) / "manifest.json"
            p.write_text(
                json.dumps(
                    {
                        "schema_version": 1,
                        "game_id": "dodge",
                        "pack_revision": "dodge-v1",
                    }
                ),
                encoding="utf-8",
            )
            loaded = load_manifest(p)
            self.assertEqual("dodge", loaded["game_id"])


if __name__ == "__main__":
    unittest.main()
