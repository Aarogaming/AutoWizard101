"""Offline tests for tools/adapter_manifest.py (AdapterManifest + Skeleton schema v0)."""

import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from adapter_manifest import (
    ManifestError,
    load_manifest,
    pin_action,
    pin_roi,
    pin_sensor,
    validate_manifest,
)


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

    def test_pin_roi_sensor_and_action_roundtrip(self):
        with tempfile.TemporaryDirectory() as tmp:
            game_dir = Path(tmp) / "minecraft"
            game_dir.mkdir()
            (game_dir / "manifest.json").write_text(
                json.dumps(
                    {
                        "schema_version": 1,
                        "game_id": "minecraft",
                        "pack_revision": "mc-v1",
                    }
                ),
                encoding="utf-8",
            )
            pin_roi(game_dir, "hud.hunger", 0.54, 0.85, 0.17, 0.03)
            pin_sensor(game_dir, "vital.hunger_ratio", "bar_gauge", "hud.hunger")
            pin_action(
                game_dir,
                "Jump",
                "key",
                32,
                status="Verified",
                cards=["deck.approach"],
            )
            reloaded = load_manifest(game_dir / "manifest.json")
            self.assertEqual(
                "hud.hunger", reloaded["provides_data"]["vital.hunger_ratio"]["roi_key"]
            )
            self.assertEqual(
                "Verified", reloaded["requires_functions"]["Jump"]["status"]
            )

    def test_five_block_fields_and_minecraft_manifest_parity(self):
        mc_path = Path(__file__).resolve().parents[2] / "games" / "minecraft" / "manifest.json"
        mc = load_manifest(mc_path)
        self.assertEqual("3d-action", mc["archetype"])
        self.assertEqual("0.1.0", mc["engine_compat"])
        self.assertEqual("Reversible", mc["default_reversibility"])
        self.assertIn("delete", mc["keep_out_semantics"])

        unbound = validate_manifest(
            {
                "schema_version": 1,
                "game_id": "skyrim-se",
                "pack_revision": "skyrim-v0.1.0",
                "archetype": "3d-action",
                "default_reversibility": "Costly",
                "keep_out_semantics": ["delete", "overwrite_save"],
                "skeleton_slots": {
                    "DropItem": {
                        "slot_kind": "control_binding",
                        "status": "Unbound",
                        "active_revision": 1,
                        "reversibility": "Irreversible",
                    },
                    "QuickSave": {
                        "slot_kind": "control_binding",
                        "status": "Provisional",
                        "active_revision": 1,
                    },
                },
            }
        )
        self.assertEqual("Unbound", unbound["skeleton_slots"]["DropItem"]["status"])
        with self.assertRaises(ManifestError):
            validate_manifest(
                {
                    "schema_version": 1,
                    "game_id": "bad",
                    "pack_revision": "1",
                    "archetype": "invalid-genre",
                }
            )


if __name__ == "__main__":
    unittest.main()
