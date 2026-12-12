"""Versioned vision-target contract tests (no images, no OpenCV, no live)."""

import sys
from pathlib import Path
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from vision_target_registry import TargetDefinition, VisionTargetRegistry  # noqa: E402

DIGEST = "a" * 64


def target(
    target_id="enemy.creeper",
    kind="enemy",
    label="Creeper",
    exemplar_sha256=(DIGEST,),
    minimum_score=0.75,
    rotations=(0,),
    **kwargs
):
    return TargetDefinition(
        target_id,
        "minecraft",
        label,
        kind,
        exemplar_sha256,
        "orb-v1",
        minimum_score,
        rotations=rotations,
        **kwargs
    )


class VisionTargetRegistryTests(unittest.TestCase):
    def test_registry_resolves_labels_and_aliases(self):
        registry = VisionTargetRegistry("minecraft", (target(aliases=("green mob",)),))
        self.assertEqual(registry.resolve("Creeper").target_id, "enemy.creeper")
        self.assertEqual(registry.resolve("GREEN MOB").target_id, "enemy.creeper")
        self.assertIsNone(registry.resolve("unknown"))
        self.assertEqual(registry.get("enemy.creeper"), registry.resolve("creeper"))

    def test_export_contains_only_hashes_and_parameters(self):
        exported = VisionTargetRegistry("minecraft", (target(),)).export()
        self.assertEqual(exported["schemaVersion"], 1)
        self.assertEqual(exported["targets"][0]["exemplarSha256"], [DIGEST])
        self.assertEqual(exported["targets"][0]["qualification"], "candidate")

    def test_duplicate_and_wrong_game_rejected(self):
        registry = VisionTargetRegistry("minecraft", (target(),))
        with self.assertRaises(ValueError):
            registry.add(target())
        with self.assertRaises(ValueError):
            registry.add(
                target("button.play", game_id="wizard101")
                if False
                else TargetDefinition(
                    "button.play", "wizard101", "Play", "button", (DIGEST,), "orb", 0.5
                )
            )

    def test_invalid_definitions_fail_closed(self):
        bad = [
            target(kind="teleport"),
            target(exemplar_sha256=("short",)),
            target(minimum_score=2.0),
            target(rotations=(45,)),
            target(qualification="verified"),
        ]
        for definition in bad:
            with self.assertRaises(ValueError):
                definition.validate()


if __name__ == "__main__":
    unittest.main()
