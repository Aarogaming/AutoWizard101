"""Measure turn-observation coverage offline: python tools/turn_calibration.py SESSION."""

import argparse
import json
from collections import Counter
from dataclasses import dataclass
from pathlib import Path
from statistics import median

from build_combat_replay import read, sha256


@dataclass(frozen=True)
class TurnObservation:
    tick: int
    decision_visible: bool | None
    round_known: bool
    options_known: bool
    actors_known: bool


def calibrate(windows, ticks_per_ms):
    """Measure independent observation windows. Visibility never implies a turn ID."""
    if ticks_per_ms <= 0:
        raise ValueError("positive clock scale required")
    counts = Counter()
    gaps = []
    for window in windows:
        previous = None
        counts["windows"] += 1
        for sample in window:
            if previous is not None:
                if sample.tick <= previous.tick:
                    raise ValueError("non-increasing observation clock")
                gaps.append((sample.tick - previous.tick) / ticks_per_ms)
            previous = sample
            counts["samples"] += 1
            if sample.decision_visible is None:
                counts["visibility_unknown"] += 1
            if sample.decision_visible is True:
                counts["decision_visible"] += 1
                counts["round_known"] += sample.round_known
                counts["options_known"] += sample.options_known
                counts["actors_known"] += sample.actors_known
                counts["hand_and_actors_known"] += (
                    sample.options_known and sample.actors_known
                )
                counts["complete_context"] += all(
                    (sample.round_known, sample.options_known, sample.actors_known)
                )
    keys = (
        "windows",
        "samples",
        "visibility_unknown",
        "decision_visible",
        "round_known",
        "options_known",
        "actors_known",
        "hand_and_actors_known",
        "complete_context",
    )
    return {
        **{k: counts[k] for k in keys},
        "median_within_window_ms": median(gaps) if gaps else None,
        "max_within_window_ms": max(gaps, default=None),
    }


def w101_window(path):
    with path.open(encoding="utf-8-sig") as stream:
        for line in stream:
            row = json.loads(line)
            if row.get("kind") != "tree":
                continue
            context = row.get("combatContext") or {}
            fields = context.get("fieldCandidates") or {}
            # Candidate layouts may contain readable values without verified identity.
            qualified = (
                row.get("complete") is True and fields.get("metadataQualified") is True
            )
            visible = (
                context.get("handVisible") if row.get("complete") is True else None
            )
            yield TurnObservation(
                row["observedUtcTicks"],
                visible if type(visible) is bool else None,
                qualified and type(fields.get("round")) is int,
                qualified and bool(fields.get("cards")),
                qualified and bool(fields.get("participants")),
            )


def run(session):
    receipt = read(session / "encounter.json")
    windows = sorted((session / "backend").rglob("ui-observations.jsonl"))
    return {
        "schemaVersion": 1,
        "receiptSha256": sha256(session / "encounter.json"),
        "videoComplete": receipt.get("videoComplete"),
        "videoError": receipt.get("videoError"),
        "coverage": calibrate((w101_window(path) for path in windows), 10_000),
        "sourceWindows": {str(p.relative_to(session)): sha256(p) for p in windows},
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("session", type=Path)
    print(json.dumps(run(parser.parse_args().session), indent=2))
