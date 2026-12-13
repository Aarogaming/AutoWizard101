#!/usr/bin/env python
"""run_slo.py — offline service objectives from saved run evidence, plus canary promotion.

Scores receipts, never assumes them: each SLO needs a minimum sample count, and absent fields
count as failures (no silent pass). Promotion is a decision record with rollback, not a live
change. No client, process read, input or profile mutation here.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

SLO_DEFAULTS = {
    "cleanup_confirmed": 0.99,
    "hook_restored": 0.99,
    "no_input_on_read": 1.00,
    "goal_verified": 0.95,
    "no_recovery": 0.90,
}
MINIMUM_SAMPLES = 20


def load_evidence(path: Path) -> list[dict]:
    text = path.read_text(encoding="utf-8").strip()
    if not text:
        return []
    if text.startswith("["):
        value = json.loads(text)
        if not isinstance(value, list):
            raise ValueError("evidence must be a JSON array or JSONL")
        return value
    return [json.loads(line) for line in text.splitlines() if line.strip()]


def score(evidence: list[dict], thresholds: dict[str, float] | None = None) -> dict:
    """Compute pass rates with strict denominators; absent fields never count as success."""
    thresholds = thresholds or SLO_DEFAULTS
    if not evidence:
        return {
            "samples": 0,
            "sufficient": False,
            "slos": {},
            "pass": False,
            "note": "no evidence",
        }
    counts = {
        "cleanup_confirmed": sum(r.get("cleanupConfirmed") is True for r in evidence),
        "hook_restored": sum(r.get("hookRestored") is True for r in evidence),
        "no_input_on_read": sum(
            r.get("kind") not in ("look", "watch") or r.get("inputCount") == 0
            for r in evidence
        ),
        "goal_verified": sum(r.get("goalVerified") is True for r in evidence),
        "no_recovery": sum(r.get("recoveryCount", 1) == 0 for r in evidence),
    }
    total = len(evidence)
    rates = {name: count / total for name, count in counts.items()}
    slos = {
        name: {
            "rate": round(rate, 4),
            "target": target,
            "pass": rate >= target,
        }
        for name, rate in rates.items()
        for target in [thresholds.get(name, SLO_DEFAULTS[name])]
    }
    return {
        "samples": total,
        "sufficient": total >= MINIMUM_SAMPLES,
        "counts": counts,
        "slos": slos,
        "pass": all(item["pass"] for item in slos.values()),
    }


def canary(
    baseline: dict,
    candidate: dict,
    profile_version: str,
    previous_version: str,
    minimum: int = MINIMUM_SAMPLES,
) -> dict:
    """Promote only with enough candidate evidence, all SLOs met, and no goal regression."""
    if candidate.get("samples", 0) < minimum:
        return {
            "decision": "hold",
            "reason": "insufficient-candidate-samples",
            "profileVersion": profile_version,
            "rollbackTo": previous_version,
        }
    if not candidate.get("pass"):
        return {
            "decision": "hold",
            "reason": "candidate-slo-failed",
            "profileVersion": profile_version,
            "rollbackTo": previous_version,
        }
    base_rate = baseline.get("slos", {}).get("goal_verified", {}).get("rate", 1.0)
    candidate_rate = candidate.get("slos", {}).get("goal_verified", {}).get("rate", 0.0)
    if candidate_rate < base_rate - 1e-9:
        return {
            "decision": "hold",
            "reason": "goal-completion-regression",
            "profileVersion": profile_version,
            "rollbackTo": previous_version,
        }
    return {
        "decision": "promote-candidate",
        "reason": "slos-met-no-regression",
        "profileVersion": profile_version,
        "rollbackTo": previous_version,
        "note": "decision record only; no live change, owner approval required",
    }


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--evidence", type=Path, required=True)
    ap.add_argument("--baseline", type=Path, default=None)
    ap.add_argument("--profile-version", default="candidate")
    ap.add_argument("--previous-version", default="baseline")
    args = ap.parse_args()
    try:
        evidence = load_evidence(args.evidence)
        result = score(evidence)
        if args.baseline:
            result["canary"] = canary(
                score(load_evidence(args.baseline)),
                result,
                args.profile_version,
                args.previous_version,
            )
    except (OSError, ValueError, json.JSONDecodeError) as error:
        print("ERROR: " + str(error), file=sys.stderr)
        return 2
    print(json.dumps(result, indent=2, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
