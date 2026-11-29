"""Summarize saved native combat receipts without running Maelstrom or sending input."""

import argparse
from collections import Counter
from hashlib import sha256
import json
from pathlib import Path

MAX_JSON_BYTES = 1_000_000
PLANNING_PHASE = 2  # W101CombatPhase.Planning in native schema version 2.


def _read(path):
    with path.open("rb") as stream:
        payload = stream.read(MAX_JSON_BYTES + 1)
    if len(payload) > MAX_JSON_BYTES:
        raise ValueError(f"Receipt exceeds the size limit: {path}")
    return json.loads(payload), sha256(payload).hexdigest()


def audit_turn(path):
    turn, digest = _read(path)
    if turn["schemaVersion"] != 2:
        raise ValueError(f"Unsupported turn receipt version: {path}")
    observations = []
    observation_ids = set()
    actions_after_release = []
    released = 0
    for event in turn["events"]:
        match event["kind"]:
            case "observation":
                source = (path.parent / event["file"]).resolve(strict=True)
                if source.parent != path.parent:
                    raise ValueError(f"Observation must be stored beside {path}")
                observation, _ = _read(source)
                if any(
                    observation.get(key) != event.get(key)
                    for key in ("Id", "Phase", "Round")
                ):
                    raise ValueError(f"Receipt and observation disagree: {source}")
                if not observation["Id"] or observation["Id"] in observation_ids:
                    raise ValueError(f"Duplicate or missing observation ID: {source}")
                observation_ids.add(observation["Id"])
                observations.append(observation)
                if released and observation.get("ActionObserved") is not None:
                    actions_after_release.append(observation["ActionObserved"])
            case "input-receipt":
                receipt = event["receipt"]
                released += (
                    receipt["Accepted"] is True and receipt["InputReleased"] is True
                )

    observed_actions = [
        entry["ActionObserved"]
        for entry in observations
        if entry.get("ActionObserved") is not None
    ]
    action_verified = turn["actionVerified"] is True
    if action_verified and turn.get("verifiedAction") not in actions_after_release:
        raise ValueError(f"Verified action is missing its input or observation: {path}")
    round_advanced = turn["roundAdvanced"] is True
    if round_advanced:
        opening = next(
            (
                entry
                for entry in observations
                if entry["Id"] == turn["openingSnapshotId"]
            ),
            None,
        )
        if (
            not released
            or opening is None
            or not isinstance(opening.get("Round"), int)
            or not any(
                entry.get("Phase") == PLANNING_PHASE
                and entry.get("Round") == opening["Round"] + 1
                and entry.get("EncounterId") == opening.get("EncounterId")
                for entry in observations
            )
        ):
            raise ValueError(
                f"Round advance is missing consecutive planning evidence: {path}"
            )
    return {
        "receipt": path.as_posix(),
        "sha256": digest,
        "observations": len(observations),
        "accepted_and_released_inputs": released,
        "action_observations": len(observed_actions),
        "round_advanced": round_advanced,
        "action_verified": action_verified,
        "reason": turn["reason"],
    }


def audit_runs(folders):
    paths = set()
    for folder in folders:
        root = folder.resolve(strict=True)
        discovered = {
            path.resolve(strict=True) for path in root.rglob("combat-turn.json")
        }
        if not discovered:
            raise ValueError(f"No combat-turn.json receipts under {folder}")
        if any(not path.is_relative_to(root) for path in discovered):
            raise ValueError(f"A turn receipt points outside {folder}")
        if discovered & paths:
            raise ValueError(f"Overlapping turn receipt folders: {folder}")
        paths.update(discovered)
    turns = [audit_turn(path) for path in sorted(paths)]
    return {
        "schema_version": 1,
        "scope": "Offline receipt consistency review. Grants no live action authority.",
        "summary": {
            "turns": len(turns),
            "observations": sum(turn["observations"] for turn in turns),
            "turns_with_released_input": sum(
                turn["accepted_and_released_inputs"] > 0 for turn in turns
            ),
            "advanced_rounds": sum(turn["round_advanced"] for turn in turns),
            "verified_actions": sum(turn["action_verified"] for turn in turns),
            "reasons": dict(Counter(turn["reason"] for turn in turns)),
        },
        "turns": turns,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("runs", type=Path, nargs="+")
    parser.add_argument(
        "--output", type=Path, required=True, help="A new JSON report path"
    )
    args = parser.parse_args()
    try:
        report = audit_runs(args.runs)
        with args.output.open("x", encoding="utf-8") as output:
            json.dump(report, output, indent=2)
            output.write("\n")
    except (OSError, KeyError, TypeError, ValueError) as error:
        parser.exit(2, f"{error}\n")


if __name__ == "__main__":
    main()
