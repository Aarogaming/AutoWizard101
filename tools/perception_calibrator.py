#!/usr/bin/env python
"""perception_calibrator.py — G5 Q1: per-game reader calibration params (calibrator skeleton).

Usage: python tools/perception_calibrator.py show <game_id> | list
Game calibrators live in games/<id>/calib.json (git-tracked). Missing game -> null (readers fall
back to defaults). See docs/G5_PERCEPTION_CALIBRATION_FIXTURE_TOOLING_Q1.md (G5, Q1).
"""
from __future__ import annotations

import json
import sys
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
GAMES = ROOT / "games"


@dataclass
class ReaderCalib:
    layout_id: str | None = None           # pose/combat reader profile override
    health_max: tuple[int, int] | None = None   # player health (min, max) sanity bounds
    pose_gain: float = 1.0                 # spatial scale (m) — filled by Q1 runs
    pose_deadband: float = 0.01
    yaw_deg: tuple[float, float] | None = None


def load_calib(game_id: str) -> ReaderCalib | None:
    path = GAMES / game_id / "calib.json"
    if not path.is_file():
        return None
    d = json.loads(path.read_text(encoding="utf-8"))
    return ReaderCalib(**{k: v for k, v in d.items() if hasattr(ReaderCalib, k)})


def main() -> int:
    cmd = sys.argv[1] if len(sys.argv) > 1 else "list"
    if cmd == "show" and len(sys.argv) > 2:
        print(json.dumps(load_calib(sys.argv[2]) and dataclasses_asdict(load_calib(sys.argv[2])) or None, indent=2))
        return 0
    for p in sorted(GAMES.glob("*/calib.json")) if GAMES.is_dir() else []:
        print(p.parent.name + " -> " + p.read_text(encoding="utf-8").strip().split("\n")[0][:80])
    return 0


def dataclasses_asdict(c: ReaderCalib) -> dict:
    import dataclasses
    return dataclasses.asdict(c)


if __name__ == "__main__":
    raise SystemExit(main())
