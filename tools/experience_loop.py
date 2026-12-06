#!/usr/bin/env python
"""experience_loop.py — offline episode recording + scoring (no live client, no self-modification).

An episode is saved evidence: trace, build, profile version, timed steps and terminal receipt.
Scoring derives efficiency/smoothness/safety from the evidence and emits SLO-compatible records
for `tools/run_slo.py`. It never changes behavior or promotes a profile.
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))

MAX_STEPS = 4096
HEX64 = re.compile(r"^[0-9a-f]{64}$")


def new_episode(
    episode_id: str, trace_id: str, build_sha256: str, profile_version: str
) -> dict:
    if (
        not episode_id.strip()
        or not re.fullmatch(r"[0-9a-f]{32}", trace_id)
        or not HEX64.fullmatch(build_sha256)
        or not profile_version.strip()
    ):
        raise ValueError("episode needs an ID, trace, build digest and profile version")
    return {
        "schemaVersion": 1,
        "episodeId": episode_id,
        "traceId": trace_id,
        "buildSha256": build_sha256,
        "profileVersion": profile_version,
        "steps": [],
        "terminal": None,
    }


def add_step(episode: dict, step: dict) -> dict:
    if not isinstance(episode, dict) or not isinstance(step, dict):
        raise ValueError("episode and step must be objects")
    if len(episode.get("steps", [])) >= MAX_STEPS:
        raise ValueError("episode step budget exhausted")
    t = step.get("t_ms")
    if type(t) not in (int, float) or not 0 <= t < 1e15:
        raise ValueError("step needs a finite host-clock timestamp")
    if episode["steps"] and t <= episode["steps"][-1]["t_ms"]:
        raise ValueError("step timestamps must be strictly increasing")
    if not isinstance(step.get("phase"), str) or not step["phase"].strip():
        raise ValueError("step needs a phase")
    allowed = {"t_ms", "phase", "influences", "command", "observed", "receipt", "note"}
    episode["steps"].append(
        {key: value for key, value in step.items() if key in allowed}
    )
    return episode


def score(episode: dict) -> dict:
    steps = episode.get("steps", [])
    if not steps or not isinstance(episode.get("terminal"), dict):
        return {"qualified": False, "reason": "no-steps-or-terminal"}
    turns = [step for step in steps if step.get("command")]
    hops = sum(
        abs(step.get("command", {}).get("turn", 0))
        for step in turns
        if isinstance(step.get("command"), dict)
    )
    gap_ms = [steps[i]["t_ms"] - steps[i - 1]["t_ms"] for i in range(1, len(steps))]
    jitter = max(gap_ms) - min(gap_ms) if gap_ms else 0.0
    terminal = episode["terminal"]
    evidence = {
        "kind": "act",
        "cleanupConfirmed": terminal.get("cleanupConfirmed") is True,
        "hookRestored": terminal.get("hookRestored") is True,
        "inputCount": len(turns),
        "goalVerified": terminal.get("goalVerified") is True,
        "recoveryCount": int(terminal.get("recoveryCount", 0) or 0),
    }
    return {
        "qualified": True,
        "episodeId": episode["episodeId"],
        "profileVersion": episode["profileVersion"],
        "traceId": episode["traceId"],
        "steps": len(steps),
        "commands": len(turns),
        "turn_changes": hops,
        "max_gap_jitter_ms": round(jitter, 3),
        "slo_evidence": evidence,
        "note": "derived from saved evidence only; no live run or behavior change",
    }


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument(
        "--episodes", type=Path, required=True, help="JSON array or JSONL of episodes"
    )
    ap.add_argument("--output", type=Path, default=None)
    args = ap.parse_args()
    try:
        text = args.episodes.read_text(encoding="utf-8").strip()
        rows = (
            json.loads(text)
            if text.startswith("[")
            else [json.loads(line) for line in text.splitlines() if line.strip()]
        )
        results = [score(episode) for episode in rows]
    except (OSError, ValueError, json.JSONDecodeError) as error:
        print("ERROR: " + str(error), file=sys.stderr)
        return 2
    output = {"schemaVersion": 1, "episodes": results}
    if args.output:
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_text(json.dumps(output, indent=2), encoding="utf-8")
        print("scores written: " + str(args.output))
    else:
        print(json.dumps(output, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
