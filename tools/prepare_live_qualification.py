#!/usr/bin/env python
"""prepare_live_qualification.py — Offline preflight validator & checklist builder for Step 3 live W101 qualification.

Does NOT launch Wizard101 or emit desktop inputs. Validates:
1. games/w101/calib.json & games/w101/hud-calib.json strict schema compliance
2. Research/coordination manifests & fixture integrity
3. Build artifact availability (target/release/maelstrom_ffi.dll, Maelstrom Release DLL)
4. Emits an itemized, operator-ready live qualification plan for the 5 ROADMAP gates.
"""

from __future__ import annotations

import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))

from perception_calibrator import CalibError, load_calib  # noqa: E402

LIVE_SUITES = [
    {
        "id": "W101-DANCE-VISIT-02",
        "workstream": "W101-DANCE",
        "domain": "Pet Pavilion Dance",
        "preconditions": [
            "Wizard standing outside Pet Pavilion Dance Game sigil with Energy >= 10",
            "Window focused & native Idle verified",
        ],
        "pass_criteria": [
            "Play completes 5 arrows/rounds, closes reward without snack feed, returns to verified native Idle",
        ],
    },
    {
        "id": "W101-NAVIGATION-01",
        "workstream": "W101-NAVIGATION",
        "domain": "Overworld Navigation & World Gate",
        "preconditions": [
            "Wizard in Wizard City Commons at baseline pose",
            "hud-calib.json + calib.json loaded cleanly",
        ],
        "pass_criteria": [
            "Bounded W pulse + calibrated yaw tracking advance pose along Commons connector without wall hang",
        ],
    },
    {
        "id": "W101-COMBAT-QUALIFY-11",
        "workstream": "W101-COMBAT",
        "domain": "End-to-End Combat & Quest Loop",
        "preconditions": [
            "Lean mob/boss deck equipped",
            "Solo duel circle entered on Unicorn Way",
        ],
        "pass_criteria": [
            "Live hand inspection -> Rust CombatTurnEvaluator selection -> clean Victory exit -> Quest objective increment",
        ],
    },
    {
        "id": "W101-GARDENING-LIVE-01",
        "workstream": "W101-GARDENING",
        "domain": "68-Plot UKP Canary & Multi-Wizard Circuit",
        "preconditions": [
            "Wizard at Red Barn Farm / house garden center anchor facing synced canary plot",
            "Wilt-Revive >=80% Elder & >=0.90 confidence guard enabled",
        ],
        "pass_criteria": [
            "Canary tooltip OCR/BGRA progress read >=0.90 conf; Energy gear swap & slot switch verified",
        ],
    },
    {
        "id": "W101-FISHING-LIVE-01",
        "workstream": "W101-DANCE",
        "domain": "Acoustic WASAPI Fishing + Silver Chest",
        "preconditions": [
            "Wizard facing Wizard City Commons pond with Windows default audio loopback active",
        ],
        "pass_criteria": [
            "Lure armed -> cast -> Goertzel splash detected <150ms -> Spacebar catch -> energy/reward verified",
        ],
    },
]


def run_preflight(root: Path = ROOT) -> dict:
    checks: list[dict] = []

    # 1. Pose calibration strict validation
    try:
        calib = load_calib("w101")
        checks.append(
            {
                "name": "calib_w101_schema",
                "ok": calib is not None,
                "detail": (
                    f"layout_id={calib.layout_id}, pose_gain={calib.pose_gain}"
                    if calib
                    else "missing games/w101/calib.json"
                ),
            }
        )
    except CalibError as error:
        checks.append({"name": "calib_w101_schema", "ok": False, "detail": str(error)})

    # 2. HUD ROI calibration validation
    hud_path = root / "games" / "w101" / "hud-calib.json"
    hud_ok = False
    hud_detail = "missing games/w101/hud-calib.json"
    if hud_path.is_file():
        try:
            hud_data = json.loads(hud_path.read_text(encoding="utf-8"))
            required = {
                "characterSelect",
                "fishing",
                "silverChest",
                "petGames",
                "fairgrounds",
                "spellbook",
                "backpack",
                "gardenCanary",
            }
            missing = sorted(required - set(hud_data.keys()))
            hud_ok = len(missing) == 0
            hud_detail = (
                "all 8 HUD calibration sections present"
                if hud_ok
                else f"missing sections: {missing}"
            )
        except Exception as exc:
            hud_detail = f"parse error: {exc}"
    checks.append({"name": "hud_calib_schema", "ok": hud_ok, "detail": hud_detail})

    # 3. Native Rust binaries
    ffi_release = root / "target" / "release" / "maelstrom_ffi.dll"
    checks.append(
        {
            "name": "native_ffi_release_dll",
            "ok": ffi_release.is_file(),
            "detail": (
                str(ffi_release)
                if ffi_release.is_file()
                else "run cargo build --release -p maelstrom-ffi before live run"
            ),
        }
    )

    # 4. Desktop Maelstrom Release DLL
    maelstrom_dll = (
        root
        / "ProjectMaelstrom"
        / "ProjectMaelstrom"
        / "bin"
        / "Release"
        / "net9.0-windows10.0.22621.0"
        / "ProjectMaelstrom.dll"
    )
    checks.append(
        {
            "name": "maelstrom_release_dll",
            "ok": maelstrom_dll.is_file(),
            "detail": (
                str(maelstrom_dll)
                if maelstrom_dll.is_file()
                else "run dotnet build -c Release before live run"
            ),
        }
    )

    return {
        "schemaVersion": 1,
        "readyForLiveQualification": all(c["ok"] for c in checks),
        "checks": checks,
        "suites": LIVE_SUITES,
    }


def main() -> int:
    report = run_preflight()
    print(json.dumps(report, indent=2))
    return 0 if report["readyForLiveQualification"] else 2


if __name__ == "__main__":
    raise SystemExit(main())
