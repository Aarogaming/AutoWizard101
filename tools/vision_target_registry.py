#!/usr/bin/env python
"""vision_target_registry.py — versioned, qualified targets for visual recognition.

One registry per game: enemies, buttons, items, blocks, landmarks. Exemplars are content hashes,
never executable code. Detections produced from these targets remain candidates until the
challenger/observation layer qualifies them. Stdlib only; no OpenCV dependency here.
"""

from __future__ import annotations

import re
from dataclasses import dataclass, field

TARGET_ID = re.compile(r"^[a-z0-9][a-z0-9._-]{0,79}$")
KINDS = frozenset({"enemy", "button", "item", "block", "landmark", "state", "other"})
QUALIFICATIONS = frozenset({"candidate", "observed"})


@dataclass(frozen=True)
class TargetDefinition:
    target_id: str
    game_id: str
    label: str
    kind: str
    exemplar_sha256: tuple[str, ...]
    descriptor: str
    minimum_score: float
    maximum_scale: float = 1.0
    rotations: tuple[int, ...] = (0,)
    aliases: tuple[str, ...] = ()
    qualification: str = "candidate"
    version: int = 1
    source: str = "game-pack"

    def validate(self) -> None:
        if not TARGET_ID.fullmatch(self.target_id) or not TARGET_ID.fullmatch(
            self.game_id
        ):
            raise ValueError("target/game IDs must be lowercase slugs")
        if not self.label.strip() or len(self.label) > 120:
            raise ValueError("label must be 1-120 characters")
        if self.kind not in KINDS:
            raise ValueError("unknown target kind")
        if not self.exemplar_sha256 or len(self.exemplar_sha256) > 64:
            raise ValueError("target needs 1-64 exemplar hashes")
        if any(
            not re.fullmatch(r"[0-9a-f]{64}", digest) for digest in self.exemplar_sha256
        ):
            raise ValueError("exemplars must be SHA-256 digests")
        if not self.descriptor.strip() or not 0.0 <= self.minimum_score <= 1.0:
            raise ValueError("descriptor and score must be qualified")
        if not 1.0 <= self.maximum_scale <= 8.0 or not self.rotations:
            raise ValueError("scale/rotation bounds are invalid")
        if any(rotation % 90 or not 0 <= rotation < 360 for rotation in self.rotations):
            raise ValueError("rotations must be multiples of 90 degrees")
        if (
            self.qualification not in QUALIFICATIONS
            or self.version < 1
            or not self.source.strip()
        ):
            raise ValueError("qualification, version and source are required")


class VisionTargetRegistry:
    """Immutable-by-convention registry: replacing a version is a new object, never a mutation."""

    def __init__(self, game_id: str, targets: tuple[TargetDefinition, ...] = ()):
        if not TARGET_ID.fullmatch(game_id):
            raise ValueError("game ID must be a lowercase slug")
        self.game_id = game_id
        self._targets: dict[str, TargetDefinition] = {}
        for target in targets:
            self.add(target)
        self.version = len(targets)

    def add(self, target: TargetDefinition) -> None:
        target.validate()
        if target.game_id != self.game_id:
            raise ValueError("target belongs to a different game")
        if target.target_id in self._targets:
            raise ValueError("target ID already registered; publish a new version")
        self._targets[target.target_id] = target

    def get(self, target_id: str) -> TargetDefinition | None:
        return self._targets.get(target_id)

    def resolve(self, label_or_alias: str) -> TargetDefinition | None:
        value = label_or_alias.strip().casefold()
        for target in self._targets.values():
            if target.label.casefold() == value or any(
                a.casefold() == value for a in target.aliases
            ):
                return target
        return None

    def export(self) -> dict:
        return {
            "schemaVersion": 1,
            "gameId": self.game_id,
            "version": self.version,
            "targets": [
                {
                    "targetId": t.target_id,
                    "label": t.label,
                    "kind": t.kind,
                    "exemplarSha256": list(t.exemplar_sha256),
                    "descriptor": t.descriptor,
                    "minimumScore": t.minimum_score,
                    "maximumScale": t.maximum_scale,
                    "rotations": list(t.rotations),
                    "aliases": list(t.aliases),
                    "qualification": t.qualification,
                    "version": t.version,
                    "source": t.source,
                }
                for t in sorted(self._targets.values(), key=lambda item: item.target_id)
            ],
        }
