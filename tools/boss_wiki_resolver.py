"""Wizard101 Boss Wiki & Creature Intelligence Resolver.

Ingests 1,851 creature and boss entries from WizWiki Central
(ProjectMaelstrom/ProjectMaelstrom/Scripts/Data/WizWiki/wizwiki_companion.json).
Provides instant O(1) resolution for boss health, school, zone, and cheat mechanics.
"""

from __future__ import annotations

import argparse
from dataclasses import asdict, dataclass, field
from hashlib import sha256
import json
from pathlib import Path
import re
import sys
from typing import Any, Dict, List, Optional

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))

WIKI_JSON_PATH = (
    ROOT
    / "ProjectMaelstrom/ProjectMaelstrom/Scripts/Data/WizWiki/wizwiki_companion.json"
)


@dataclass
class BossCheat:
    trigger_text: str
    cheat_type: str
    sub_points: List[str] = field(default_factory=list)


@dataclass
class CreatureWikiProfile:
    name: str
    zone: str
    school: str
    max_hp: int
    creature_type: str  # "Boss", "Minion", "Creature"
    cheats: List[BossCheat] = field(default_factory=list)
    description: str = ""
    source_url: str = ""

    source: str | None = None
    source_updated_at: float | None = None
    health_known: bool = False

    @property
    def cheat_status(self) -> str:
        return "documented" if self.cheats else "unknown"

    @property
    def has_cheats(self) -> bool:
        return len(self.cheats) > 0

    @property
    def is_boss(self) -> bool:
        return self.creature_type.lower() == "boss"


@dataclass(frozen=True)
class ExactMatch:
    status: str
    match_count: int
    profile: CreatureWikiProfile | None


def exact_key(name: str, zone: str) -> tuple[str, str]:
    def normalize(value: str) -> str:
        return " ".join(value.casefold().split())

    return normalize(name), ">".join(normalize(part) for part in zone.split(">"))


class BossWikiResolver:
    """Indexed dictionary client for creature wiki stats and cheats."""

    def __init__(self, data_path: Optional[Path] = None) -> None:
        self.data_path = data_path or WIKI_JSON_PATH
        self._index: Dict[str, CreatureWikiProfile] = {}
        self._exact: dict[tuple[str, str], list[CreatureWikiProfile]] = {}
        self.dataset_hash: str | None = None
        self._load()

    def _load(self) -> None:
        if not self.data_path.exists():
            return

        payload = self.data_path.read_bytes()
        self.dataset_hash = sha256(payload).hexdigest()
        raw_list = json.loads(payload)
        for entry in raw_list:
            name = entry.get("Name", "").strip()
            if not name:
                continue

            hp_str = str(entry.get("Health") or "").replace(",", "").strip()
            try:
                hp_val = int(hp_str)
            except ValueError:
                hp_val = 0

            cheats_list = []
            for ch in entry.get("Cheats") or []:
                cheats_list.append(
                    BossCheat(
                        trigger_text=ch.get("text", ""),
                        cheat_type=ch.get("type", "unknown"),
                        sub_points=ch.get("sub_points", []),
                    )
                )

            profile = CreatureWikiProfile(
                name=name,
                zone=entry.get("Zone", ""),
                school=entry.get("School", "Universal"),
                max_hp=hp_val,
                creature_type=entry.get("Type", "Creature"),
                cheats=cheats_list,
                description=entry.get("Description", ""),
                source_url=entry.get("SourceUrl", ""),
                source=entry.get("Source"),
                source_updated_at=entry.get("SourceUpdatedAt"),
                health_known=hp_val > 0,
            )
            self._exact.setdefault(exact_key(name, profile.zone), []).append(profile)
            # Index by exact lowercase name and alphanumeric slug
            self._index[name.lower()] = profile
            slug = re.sub(r"[^a-z0-9]", "", name.lower())
            if slug:
                self._index[slug] = profile

    @property
    def count(self) -> int:
        # Return unique profiles count
        return len(set(id(p) for p in self._index.values()))

    def resolve(self, creature_name: str) -> Optional[CreatureWikiProfile]:
        """Resolves creature by name or partial slug."""
        if not creature_name:
            return None
        cleaned = creature_name.strip().lower()
        if cleaned in self._index:
            return self._index[cleaned]

        slug = re.sub(r"[^a-z0-9]", "", cleaned)
        if slug in self._index:
            return self._index[slug]

        # Substring search fallback
        for key, prof in self._index.items():
            if cleaned in key or key in cleaned:
                return prof
        return None

    def resolve_exact(self, name: str, zone: str) -> ExactMatch:
        """Return a unique creature in the complete zone, preserving ambiguity."""
        matches = self._exact.get(exact_key(name, zone), [])
        if len(matches) == 1:
            return ExactMatch("matched", 1, matches[0])
        return ExactMatch("ambiguous" if matches else "missing", len(matches), None)


def main(argv: list[str] | None = None) -> None:
    parser = argparse.ArgumentParser(
        description="Look up a creature in the local boss catalog."
    )
    parser.add_argument("--data", type=Path, default=WIKI_JSON_PATH)
    parser.add_argument("--name", required=True)
    parser.add_argument("--zone", required=True)
    args = parser.parse_args(argv)
    resolver = BossWikiResolver(args.data)
    match = resolver.resolve_exact(args.name, args.zone)
    profile = None
    if match.profile:
        profile = asdict(match.profile)
        if not profile.pop("health_known"):
            profile["max_hp"] = None
        profile["cheat_status"] = match.profile.cheat_status
    print(
        json.dumps(
            {
                "schema_version": 1,
                "status": match.status,
                "match_count": match.match_count,
                "profile": profile,
                "dataset": {"sha256": resolver.dataset_hash},
                "action_authority": False,
            }
        )
    )


if __name__ == "__main__":
    main()
