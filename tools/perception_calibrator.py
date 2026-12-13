#!/usr/bin/env python
"""perception_calibrator.py — G5 Q1: per-game reader calibration params (calibrator skeleton).

Usage: python tools/perception_calibrator.py show <game_id> | list
Game calibrators live in games/<id>/calib.json (git-tracked). Missing game -> null (readers fall
back to defaults). See docs/G5_PERCEPTION_CALIBRATION_FIXTURE_TOOLING_Q1.md (G5, Q1).

Status: skeleton. No game ships a calib.json yet and no reader calls load_calib. The loader is strict:
a file that is not a JSON object, has an unknown key (a misspelled param must not be ignored), or has a
wrongly typed or non-finite value raises CalibError instead of quietly falling back to defaults.
"""

from __future__ import annotations

import dataclasses
import json
import math
import re
import sys
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
GAMES = ROOT / "games"
_GAME_ID = re.compile(r"^[a-z0-9][a-z0-9_-]{0,63}$")
MAX_CALIB_BYTES = 65536


class CalibError(ValueError):
    """The calibration file or game id was not acceptable."""


@dataclass
class ReaderCalib:
    layout_id: str | None = None  # pose/combat reader profile override
    health_max: tuple[int, int] | None = None  # player health (min, max) sanity bounds
    pose_gain: float = 1.0  # spatial scale (m) — filled by Q1 runs
    pose_deadband: float = 0.01
    yaw_deg: tuple[float, float] | None = None


def _number(name: str, value: object) -> float:
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        raise CalibError(f"{name} must be a number")
    if not math.isfinite(value):
        raise CalibError(f"{name} must be finite")
    return float(value)


def _pair(name: str, value: object, integer: bool) -> tuple:
    if not isinstance(value, (list, tuple)) or len(value) != 2:
        raise CalibError(f"{name} must be a [min, max] pair")
    low, high = (_number(name, item) for item in value)
    if low > high:
        raise CalibError(f"{name} minimum is above its maximum")
    if integer:
        if low != int(low) or high != int(high):
            raise CalibError(f"{name} must hold whole numbers")
        return int(low), int(high)
    return low, high


def parse_calib(data: object) -> ReaderCalib:
    """Validate parsed JSON and build a ReaderCalib. Never partially accepts."""
    if not isinstance(data, dict):
        raise CalibError("calibration must be a JSON object")
    fields = {field.name for field in dataclasses.fields(ReaderCalib)}
    unknown = sorted(set(data) - fields)
    if unknown:
        raise CalibError("unknown calibration key(s): " + ", ".join(map(str, unknown)))
    values: dict[str, object] = {}
    if data.get("layout_id") is not None:
        layout = data["layout_id"]
        if not isinstance(layout, str) or not layout.strip():
            raise CalibError("layout_id must be a non-empty string")
        values["layout_id"] = layout
    if data.get("health_max") is not None:
        values["health_max"] = _pair("health_max", data["health_max"], integer=True)
    if "pose_gain" in data:
        gain = _number("pose_gain", data["pose_gain"])
        if gain <= 0:
            raise CalibError("pose_gain must be above zero")
        values["pose_gain"] = gain
    if "pose_deadband" in data:
        deadband = _number("pose_deadband", data["pose_deadband"])
        if deadband < 0:
            raise CalibError("pose_deadband must not be negative")
        values["pose_deadband"] = deadband
    if data.get("yaw_deg") is not None:
        values["yaw_deg"] = _pair("yaw_deg", data["yaw_deg"], integer=False)
    return ReaderCalib(**values)


def load_calib(game_id: str) -> ReaderCalib | None:
    """None when the game has no calib.json; CalibError when it has one that is not acceptable."""
    if not isinstance(game_id, str) or not _GAME_ID.fullmatch(game_id):
        raise CalibError("game id must be lowercase letters, digits, '-' or '_'")
    path = GAMES / game_id / "calib.json"
    if not path.is_file():
        return None
    if path.stat().st_size > MAX_CALIB_BYTES:
        raise CalibError("calibration file is too large")
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, UnicodeDecodeError, json.JSONDecodeError) as error:
        raise CalibError(f"calibration file is unreadable: {error}") from None
    return parse_calib(data)


def main() -> int:
    cmd = sys.argv[1] if len(sys.argv) > 1 else "list"
    try:
        if cmd == "show" and len(sys.argv) > 2:
            calib = load_calib(sys.argv[2])
            print(
                json.dumps(
                    None if calib is None else dataclasses.asdict(calib), indent=2
                )
            )
            return 0
        for path in sorted(GAMES.glob("*/calib.json")) if GAMES.is_dir() else []:
            print(
                path.parent.name
                + " -> "
                + path.read_text(encoding="utf-8").strip().split("\n")[0][:80]
            )
    except CalibError as error:
        print("ERROR: " + str(error), file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
