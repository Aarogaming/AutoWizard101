#!/usr/bin/env python
"""arrival_prompt_registry.py — versioned, build-gated arrival prompts (candidate facts).

Mirrors the native `W101NavigationPrompt.Matches` discipline: trimmed, case-insensitive,
**exact** string match. Ambiguous, unknown or wrong-build text stays unresolved; no fuzzy
matching and no action authority. Used to populate `world.prompt.*` backend entries for
`NavigationDestination.RequiredPrompt` after owner qualification.
"""

from __future__ import annotations
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
for _p in (
    ROOT / "tools",
    ROOT / "MaelstromNavigation" / "python" / "contracts",
    ROOT / "MaelstromNavigation" / "python" / "neutral",
    ROOT / "MaelstromNavigation" / "python" / "w101",
    ROOT / "MaelstromNavigation" / "python" / "research",
):
    if str(_p) not in sys.path:
        sys.path.insert(0, str(_p))

import re
from dataclasses import dataclass

PROMPT_ID = re.compile(r"^[a-z0-9][a-z0-9._-]{0,79}$")
QUALIFICATIONS = frozenset({"candidate", "observed"})


@dataclass(frozen=True)
class PromptDefinition:
    prompt_id: str
    game_id: str
    text: str
    build_sha256: str
    destination_zone: str
    aliases: tuple[str, ...] = ()
    qualification: str = "candidate"
    source: str = "saved-observation"
    version: int = 1

    def validate(self) -> None:
        if not PROMPT_ID.fullmatch(self.prompt_id) or not PROMPT_ID.fullmatch(
            self.game_id
        ):
            raise ValueError("prompt/game IDs must be lowercase slugs")
        if not self.text.strip() or len(self.text.strip()) > 160:
            raise ValueError("prompt text must be 1-160 characters")
        if not re.fullmatch(r"[0-9a-f]{64}", self.build_sha256):
            raise ValueError("build digest must be SHA-256")
        if not self.destination_zone.strip():
            raise ValueError("arrival prompt needs a destination zone")
        if (
            self.qualification not in QUALIFICATIONS
            or self.version < 1
            or not self.source.strip()
        ):
            raise ValueError("qualification/version/source are required")


class ArrivalPromptRegistry:
    def __init__(self, game_id: str, prompts: tuple[PromptDefinition, ...] = ()):
        if not PROMPT_ID.fullmatch(game_id):
            raise ValueError("game ID must be a lowercase slug")
        self.game_id = game_id
        self._prompts: dict[str, PromptDefinition] = {}
        for prompt in prompts:
            self.add(prompt)

    def add(self, prompt: PromptDefinition) -> None:
        prompt.validate()
        if prompt.game_id != self.game_id:
            raise ValueError("prompt belongs to a different game")
        if prompt.prompt_id in self._prompts:
            raise ValueError("prompt ID already registered; publish a new version")
        self._prompts[prompt.prompt_id] = prompt

    def resolve(self, actual: str | None, build_sha256: str) -> dict:
        """Exact trimmed/casefolded match within one build; fail closed otherwise."""
        if (
            not isinstance(actual, str)
            or not actual.strip()
            or len(actual.strip()) > 160
        ):
            return {"resolved": False, "reason": "no-prompt-observation"}
        if not re.fullmatch(r"[0-9a-f]{64}", build_sha256):
            return {"resolved": False, "reason": "build-unqualified"}
        needle = actual.strip().casefold()
        matches = []
        for prompt in self._prompts.values():
            if prompt.build_sha256 != build_sha256:
                continue
            candidates = (prompt.text, *prompt.aliases)
            if any(value.strip().casefold() == needle for value in candidates):
                matches.append(prompt)
        if not matches:
            return {"resolved": False, "reason": "prompt-not-in-build-vocabulary"}
        if len(matches) > 1:
            return {
                "resolved": False,
                "reason": "ambiguous-prompt",
                "candidates": [m.prompt_id for m in matches],
            }
        chosen = matches[0]
        return {
            "resolved": True,
            "promptId": chosen.prompt_id,
            "text": chosen.text,
            "destinationZone": chosen.destination_zone,
            "qualification": chosen.qualification,
            "buildSha256": build_sha256,
        }

    def export(self) -> dict:
        return {
            "schemaVersion": 1,
            "gameId": self.game_id,
            "prompts": [
                {
                    "promptId": p.prompt_id,
                    "text": p.text,
                    "buildSha256": p.build_sha256,
                    "destinationZone": p.destination_zone,
                    "aliases": list(p.aliases),
                    "qualification": p.qualification,
                    "source": p.source,
                    "version": p.version,
                }
                for p in sorted(self._prompts.values(), key=lambda item: item.prompt_id)
            ],
        }


def world_prompt_entries(registry: ArrivalPromptRegistry, build: str) -> dict:
    """Backend-adapter entries for NavigationDestination.RequiredPrompt population."""
    out = {}
    for prompt in registry.export()["prompts"]:
        out["world.prompt." + prompt["promptId"]] = {
            "value": prompt,
            "qualification": prompt["qualification"],
            "source": "arrival-prompt-registry",
            "buildSha256": build,
        }
    return out
