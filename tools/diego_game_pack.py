#!/usr/bin/env python
"""diego_game_pack.py — second-game pack slice through the G2 contract, fully offline.

Source is the owner's saved Dueling Diego guided-burst replay
(`.local/diego-observer/reduced-cues-20261122/*/replay.json`), NOT tutorial stills.
Action keys A/S/D (attack heights) and W (forward jump) and the bounded holds come from
the reviewed native player (`W101DuelingDiegoPlay.cs`, `DodgeInputPulse.cs`). Proposals are
data-only; no live client, hook, capture or input is used, and nothing is qualified here.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))
from game_packs import propose_for_observation, validate_pack  # noqa: E402

PACK_ID = "diego-recorded"
GAME_ID = "dueling-diego"
DEFAULT_REPLAY = (
    ROOT / ".local/diego-observer/reduced-cues-20261122/four-poses/replay.json"
)
# Documented in W101DuelingDiegoPlay.cs: A/S/D attack heights, W forward; holds <= 200 ms.
ACTIONS = [
    {"id": "attack-high", "title": "High attack (A)", "key": "A", "duration_ms": 143},
    {"id": "attack-mid", "title": "Middle attack (S)", "key": "S", "duration_ms": 143},
    {"id": "attack-low", "title": "Low attack (D)", "key": "D", "duration_ms": 143},
    {"id": "jump-forward", "title": "Forward jump (W)", "key": "W", "duration_ms": 100},
]


def state_for(label: str) -> str:
    return "diego." + label.strip().lower().replace(" ", "-")


def build(replay_path: Path) -> dict:
    """Build a schema-2 draft from the owner's saved replay labels and documented actions."""
    replay = json.loads(replay_path.read_text(encoding="utf-8"))
    labels = sorted(
        {
            entry["label"]
            for entry in replay.get("training", [])
            if isinstance(entry, dict) and isinstance(entry.get("label"), str)
        }
    )
    if not labels:
        raise ValueError("the saved replay has no training labels")
    skills = [
        {
            "id": "respond-" + label.lower().replace(" ", "-"),
            "when": {"state": state_for(label)},
            "propose": {
                "type": "action",
                "parameters": {
                    "action_id": "jump-forward" if label == "Barrel" else "attack-mid"
                },
            },
        }
        for label in labels
    ]
    pack = {
        "schema_version": 2,
        "pack_id": PACK_ID,
        "title": "Dueling Diego recorded-reference pack",
        "game_id": GAME_ID,
        "version": "0.1.0",
        "status": "draft",
        "capabilities": ["object-observation", "bounded-action-proposal"],
        "actions": ACTIONS,
        "skills": skills,
        "fixtures": [],
        "dependencies": [
            str(replay_path),
            str(replay.get("sourceReceipt", "")),
            "ProjectMaelstrom/Utilities/W101DuelingDiegoPlay.cs",
            "docs/coordination/results/W101-DIEGO-NATIVE-PLAY-01.md",
        ],
    }
    return validate_pack(pack)


def proposals(pack: dict, held_out: list[dict]) -> list[dict]:
    """Data-only proposals for the replay's held-out observation booleans."""
    result = []
    for observation in held_out:
        states = []
        if observation.get("diegoOK") is True:
            states.append(state_for("Diego"))
        if observation.get("barrelOK") is True:
            states.append(state_for("Barrel"))
        for state in states:
            result.extend(propose_for_observation(pack, {"state": state}))
    return result


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument(
        "--replay",
        type=Path,
        default=DEFAULT_REPLAY,
        help="saved reduced-cues replay from the owner's guided burst",
    )
    ap.add_argument("--output", type=Path, default=None, help="write pack.json here")
    args = ap.parse_args()
    try:
        pack = build(args.replay)
        replay = json.loads(args.replay.read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        print("ERROR: " + str(error), file=sys.stderr)
        return 2
    output = {
        "pack_id": pack["pack_id"],
        "schema_version": pack["schema_version"],
        "source": str(args.replay),
        "labels": [skill["when"]["state"] for skill in pack["skills"]],
        "held_out_proposals": proposals(pack, replay.get("heldOut", [])),
        "note": "data-only pack from saved owner recording; no input sent, no live proof, not qualified",
    }
    if args.output:
        args.output.mkdir(parents=True, exist_ok=True)
        (args.output / "pack.json").write_text(
            json.dumps(pack, indent=2, sort_keys=True) + "\n", encoding="utf-8"
        )
        output["written"] = str(args.output / "pack.json")
    print(json.dumps(output, indent=2, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
