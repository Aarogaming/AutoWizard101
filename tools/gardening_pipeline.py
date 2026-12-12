"""Wizard101 gardening growth table and a draft care-cycle graph (GARDEN-DATA-RECONCILE-01).

Growth hours and like boosts are the legacy gardening-bot-main configuration
(config/plant_info.json; zip SHA-256 ff395a78...937a, see docs/W101_LEGACY_QUALIFICATION.md).
Each value's source is recorded in
ProjectMaelstrom/ProjectMaelstrom.Tests/TestData/Gardening/plant-facts.json, which a test keeps
equal to this module and to the C# GardeningCareEngine. These are the teacher's configuration,
not measured game facts. Only Couch Potatoes is sourced.

The growth rule is the legacy core/gardener.py one: every like present shortens a stage by
hours *= (1 - boost), compounding, and the pixie like counts only for the mature stage.

`GardeningRoutineBuilder.build_care_cycle` is a non-executable draft: it emits fixed key nodes
with no need, energy, cost or outcome check, so it must not be dispatched. Live care goes
through the C# W101GardeningCareVisit, which works from observed needs.
"""

from __future__ import annotations

from dataclasses import dataclass, field
from datetime import datetime, timedelta
import json
from pathlib import Path
import sys
from typing import Any, Dict, List, Optional

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))

from macro_pipeline import MacroNode, macro_to_dict


@dataclass
class PlantGrowthProfile:
    plant_name: str
    seedling_hours: float
    young_hours: float
    mature_hours: float
    likes: Dict[str, float] = field(default_factory=dict)

    def stage_time_factor(self, stage: str, present_likes: List[str]) -> float:
        """Factor on a stage's base hours: product of (1 - boost) over present likes.

        Legacy core/gardener.py skips the pixie like outside the mature stage.
        """
        present = {like.lower() for like in present_likes}
        factor = 1.0
        for like, boost in self.likes.items():
            if like not in present or (like == MATURE_ONLY_LIKE and stage != "mature"):
                continue
            factor *= 1.0 - boost
        return factor

    def calculate_phase_durations(self, present_likes: List[str]) -> Dict[str, float]:
        """Effective hours per growth stage given the likes present."""
        hours = {
            stage: round(base * self.stage_time_factor(stage, present_likes), 2)
            for stage, base in (
                ("seedling", self.seedling_hours),
                ("young", self.young_hours),
                ("mature", self.mature_hours),
            )
        }
        return {
            "seedling_hours": hours["seedling"],
            "young_hours": hours["young"],
            "mature_hours": hours["mature"],
            "total_to_elder_hours": round(sum(hours.values()), 2),
        }


MATURE_ONLY_LIKE = "pixie"

COUCH_POTATOES_PROFILE = PlantGrowthProfile(
    plant_name="Couch Potatoes",
    seedling_hours=13.0,
    young_hours=29.0,
    mature_hours=216.0,
    likes={
        "tropical_garden_gnome": 0.25,
        "pixie": 0.20,
        "sandwich_station": 0.20,
        "red_barn_farm": 0.15,
        "litter": 0.10,
        "king_parsley": 0.10,
    },
)


class GardeningRoutineBuilder:
    """Draft only: lays out a care cycle as a MacroGraph for inspection, never for dispatch."""

    @staticmethod
    def build_care_cycle(
        garden_name: str = "Couch Potatoes Farm",
        spells: List[str] = ["Downpour", "Flute Ensemble", "Gusty Winds"],
    ) -> Dict[str, Any]:
        nodes: List[MacroNode] = []

        # 1. Open Gardening Book (key G)
        nodes.append(
            MacroNode(
                node_id="garden_open",
                kind="interact_key",
                payload={"key": "G", "note": "Open gardening spellbook"},
                timeout_s=5.0,
            )
        )

        # 2. Cast each required area care spell
        for idx, spell in enumerate(spells, 1):
            nodes.append(
                MacroNode(
                    node_id=f"cast_spell_{idx}",
                    kind="interact_key",
                    payload={
                        "key": "Space",
                        "spell_name": spell,
                        "note": f"Cast {spell} on farm plot",
                    },
                    timeout_s=8.0,
                )
            )

        # 3. Close Gardening Book (key Escape or G)
        nodes.append(
            MacroNode(
                node_id="garden_close",
                kind="interact_key",
                payload={"key": "Escape", "note": "Close gardening spellbook"},
                timeout_s=5.0,
            )
        )

        graph = macro_to_dict(
            nodes, title=f"gardening-{garden_name.lower().replace(' ', '-')}"
        )
        graph["metadata"] = {
            "executable": False,
            "draft_reason": "fixed key nodes with no need, energy, cost or outcome checks; "
            "use W101GardeningCareVisit for live care",
            "routine_type": "gardening_care",
            "spells": spells,
            "target_garden": garden_name,
        }
        return graph
