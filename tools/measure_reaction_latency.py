#!/usr/bin/env python
"""measure_reaction_latency.py — G6 measurement driver (reaction-latency harness).

Skeleton: records, per timed run, the chain capture → perception → decision → dispatch →
observed response (see docs/W101_REACTION_LATENCY_HARNESS.md), writes JSONL receipts.
STATUS: offline stub only. The target is not contacted and nothing is read or sent; every receipt is
labelled mode=offline_stub_not_a_measurement. A real run needs live per-cycle functions injected into
run_cycle under the owner's bounded scope (target identity, countdown, cancellation, cleanup), none of which exist yet.
Usage: python tools/measure_reaction_latency.py --target <game_window> --runs 5 [--receipt out.jsonl]
"""

from __future__ import annotations

import argparse
import json
import sys
import time
from pathlib import Path

RECEIPT = Path("receipts")


def _ts() -> float:
    return time.perf_counter()


def run_cycle(perception_fn, decision_fn, dispatch_fn, observe_fn) -> dict:
    """One measurement cycle: returns the 4 deltas + response gap + total."""
    t_capture = _ts()
    frame = perception_fn()
    t_perception = _ts()
    proposal = decision_fn(frame)
    t_decision = _ts()
    dispatch_fn(proposal)
    t_dispatch = _ts()
    observed = observe_fn()
    t_observed = _ts()
    return {
        "t_capture_s": round(t_capture, 6),
        "perception_ms": round((t_perception - t_capture) * 1000, 3),
        "decision_ms": round((t_decision - t_perception) * 1000, 3),
        "dispatch_ms": round((t_dispatch - t_decision) * 1000, 3),
        "observed_ms": round((t_observed - t_dispatch) * 1000, 3),
        "response_gap_ms": round((t_observed - t_perception) * 1000, 3),
        "total_ms": round((t_observed - t_capture) * 1000, 3),
        "observed": observed,
    }


def p_stats(vals: list[float]) -> dict:
    s = sorted(vals)

    def pct(p):
        i = max(0, min(len(s) - 1, int((len(s) - 1) * p)))
        return round(s[i], 3)

    return {
        "n": len(s),
        "mean_ms": round(sum(s) / len(s), 3),
        "p50_ms": pct(0.50),
        "p95_ms": pct(0.95),
        "p99_ms": pct(0.99),
        "worst_ms": round(s[-1], 3),
    }


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument(
        "--target",
        default=None,
        help="game window title; if omitted, guard-raises (needs live scope)",
    )
    ap.add_argument("--runs", type=int, default=5)
    ap.add_argument("--receipt", default="receipts/reaction-latency-<n>.jsonl")
    args = ap.parse_args()
    if not args.target:
        print(
            "WARN: --target omitted; live run needs the owner bounded scope. Offline smoke only."
        )
        return 3
    receipts = [r for r in run_all(args.target, args.runs) if r]
    out = Path(args.receipt)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(
        "\n".join(json.dumps(r) for r in receipts) + ("\n" if receipts else ""),
        encoding="utf-8",
    )
    print(
        "WARN: stub run. The target was not contacted; the timings below measure empty stub functions, not the game.",
        file=sys.stderr,
    )
    print(
        json.dumps(
            {
                "runs": args.runs,
                "mode": STUB_MODE,
                "receipt": str(out),
                "stats": _summarize(receipts),
            },
            indent=2,
        )
    )
    return 0


STUB_MODE = "offline_stub_not_a_measurement"


def run_all(target: str, n: int):
    """Offline smoke only. `target` is not used: no window is opened and nothing is read or sent, so
    every receipt carries mode=STUB_MODE. These timings are of empty stub functions and must never be
    read as reaction latency; real per-cycle functions have to be injected into run_cycle by a live caller.
    """
    for _ in range(n):
        receipt = run_cycle(
            lambda: {},
            lambda f: None,
            lambda p: None,
            lambda: {"status": "offline-smoke"},
        )
        receipt["mode"] = STUB_MODE
        receipt["target_requested"] = target
        yield receipt


def _summarize(receipts):
    keys = (
        "perception_ms",
        "decision_ms",
        "dispatch_ms",
        "observed_ms",
        "response_gap_ms",
        "total_ms",
    )
    return {k: p_stats([r[k] for r in receipts if k in r]) for k in keys}


if __name__ == "__main__":
    raise SystemExit(main())
