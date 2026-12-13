#!/usr/bin/env python
"""waypoint_contract.py — versioned, qualified waypoint/route interchange (offline, stdlib).

A route is candidate geometry: waypoints with clearance, source, build and evidence grade.
Converts between C# PathPoint (x,y,z,clearance), Rust Vec2D (x,y) and Python zone-plan legs.
No steering, capture, input or authority here.
"""

from __future__ import annotations
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
for _p in (
    ROOT / "tools",
    ROOT / "MaelstromNavigation" / "bridge" / "python",
    ROOT / "MaelstromNavigation" / "bridge" / "python",
    ROOT / "MaelstromNavigation" / "bridge" / "python",
    ROOT / "MaelstromNavigation" / "bridge" / "python",
):
    if str(_p) not in sys.path:
        sys.path.insert(0, str(_p))

import re
from dataclasses import dataclass

SCHEMA_VERSION = 1
MAX_WAYPOINTS = 4096
HEX64 = re.compile(r"^[0-9a-f]{64}$")
GRADES = frozenset({"unknown", "candidate", "repeatable"})


@dataclass(frozen=True)
class Waypoint:
    x: float
    y: float
    z: float = 0.0
    clearance: float = 0.0

    def validate(self) -> None:
        values = (self.x, self.y, self.z, self.clearance)
        if not all(
            isinstance(v, (int, float)) and not isinstance(v, bool) for v in values
        ):
            raise ValueError("waypoint coordinates must be numbers")
        if any(v != v or abs(v) > 1e9 for v in values):
            raise ValueError("waypoint coordinates must be finite and bounded")
        if self.clearance < 0:
            raise ValueError("clearance must be non-negative")


@dataclass(frozen=True)
class RouteContract:
    route_id: str
    game_id: str
    build_sha256: str
    grade: str
    source: str
    waypoints: tuple[Waypoint, ...]

    def validate(self) -> None:
        if (
            not self.route_id.strip()
            or not self.game_id.strip()
            or not self.source.strip()
        ):
            raise ValueError("route needs id, game and source")
        if not HEX64.fullmatch(self.build_sha256) or self.grade not in GRADES:
            raise ValueError("route needs a build digest and evidence grade")
        if not self.waypoints or len(self.waypoints) > MAX_WAYPOINTS:
            raise ValueError("route needs 1-4096 waypoints")
        for waypoint in self.waypoints:
            waypoint.validate()
        # Prefer the Rust core when its bridge DLL is available; Python checks remain a fallback.
        try:
            from mn_ffi import route_valid

            if route_valid(self.waypoints) is False:
                raise ValueError("waypoints failed Rust core validation")
        except ImportError:
            pass

    def export(self) -> dict:
        self.validate()
        return {
            "schemaVersion": SCHEMA_VERSION,
            "routeId": self.route_id,
            "gameId": self.game_id,
            "buildSha256": self.build_sha256,
            "grade": self.grade,
            "source": self.source,
            "waypoints": [
                {"x": w.x, "y": w.y, "z": w.z, "clearance": w.clearance}
                for w in self.waypoints
            ],
            "note": "candidate geometry; not clearance, reachability or input authority",
        }


def from_csharp(points: list[dict]) -> tuple[Waypoint, ...]:
    return tuple(
        Waypoint(
            float(p["x"]),
            float(p["y"]),
            float(p.get("z", 0)),
            float(p.get("clearance", 0)),
        )
        for p in points
    )


def from_rust(points: list[dict]) -> tuple[Waypoint, ...]:
    return tuple(Waypoint(float(p["x"]), float(p["y"])) for p in points)


def from_zone_legs(legs: list[dict]) -> tuple[Waypoint, ...]:
    """Zone-level legs become named-region waypoints; no coordinates are invented."""
    result = []
    for leg in legs:
        anchor = leg.get("anchor") if isinstance(leg.get("anchor"), dict) else {}
        approach = (
            anchor.get("approach") if isinstance(anchor.get("approach"), dict) else None
        )
        if approach and all(key in approach for key in ("X", "Y", "Z")):
            result.append(
                Waypoint(
                    float(approach["X"]), float(approach["Y"]), float(approach["Z"])
                )
            )
    return tuple(result)
