#!/usr/bin/env python
"""measure_reaction_latency.py — G6 reaction-latency driver.

Cycle chain: capture → perception → decision → dispatch → observed response (run_cycle).
- run_cycle: pure chain timer over four injected stages.
- default_execution(pack_dir, session_path): the real OFFLINE pipeline, built on
  tools/evaluate_game_pack.py (perception/decision/observe = the deterministic replay report).
  Dispatch has no Python dispatch surface; it defaults to an honest offline rejection and the
  stage is the injection point for a live dispatch (owner-scoped).
- main: --pack + --session runs the real offline pipeline; without them the smoke path runs
  empty stages. No offline path contacts a target or sends input.
Usage: python tools/measure_reaction_latency.py --pack <pack_dir> --session <session.json> [--runs 5]
       python tools/measure_reaction_latency.py [--runs 5]   # smoke
"""

from __future__ import annotations

import argparse
import json
import sys
import time
from pathlib import Path
from typing import Callable, NamedTuple

OFF_MODE = "offline"
SMOKE_MODE = "offline_smoke"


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


class Execution(NamedTuple):
    """Four per-cycle stages for run_cycle; `pipeline` names the real source for receipts."""

    perception_fn: Callable[[], dict]
    decision_fn: Callable[[dict], dict]
    dispatch_fn: Callable[[dict], dict]
    observe_fn: Callable[[], dict]
    pipeline: str


def default_execution(pack_dir, session_path) -> Execution:
    """Real offline pipeline: decision/perception/observe from tools/evaluate_game_pack.evaluate."""
    from evaluate_game_pack import evaluate

    report = evaluate(pack_dir, session_path)
    observations = report.get("observations", 0)
    examples = report.get("proposal_examples", [])

    def perception_fn() -> dict:
        facts = {f"obs_{i:04d}": report["mode"] for i in range(observations)}
        return {"source": report["mode"], "facts": facts}

    def decision_fn(_frame: dict) -> dict:
        return {
            "pipeline": "evaluate_game_pack.evaluate",
            "proposals": list(examples)[:1],
        }

    def dispatch_fn(_proposal: dict) -> dict:
        return {
            "sent": False,
            "reason": "offline: python tools have no dispatch surface; inject a live dispatch_fn",
        }

    def observe_fn() -> dict:
        return {
            "source": report["mode"],
            "observations": report.get("observations", 0),
            "unmatched_observations": report.get("unmatched_observations", 0),
        }

    return Execution(
        perception_fn, decision_fn, dispatch_fn, observe_fn, "offline_replay_read_only"
    )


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
        help="game window title (live injection point; unused offline)",
    )
    ap.add_argument("--runs", type=int, default=5)
    ap.add_argument(
        "--receipt",
        default=None,
        help="output JSONL receipts (default: receipts/reaction-latency-<timestamp>.jsonl)",
    )
    ap.add_argument(
        "--pack",
        type=Path,
        default=None,
        help="pack dir for the real offline pipeline (with --session)",
    )
    ap.add_argument(
        "--session",
        type=Path,
        default=None,
        help="session for the real offline pipeline (with --pack)",
    )
    args = ap.parse_args()
    if args.receipt is None:
        args.receipt = (
            f"receipts/reaction-latency-{time.strftime('%Y%m%d-%H%M%S')}.jsonl"
        )

    if args.pack is not None and args.session is not None:
        execution = default_execution(args.pack, args.session)
    else:
        if args.pack is not None or args.session is not None:
            print(
                "WARN: --pack and --session must be given together; running the smoke path.",
                file=sys.stderr,
            )
        execution = None
    receipts = [r for r in run_all(args.target, args.runs, execution=execution) if r]
    mode = OFF_MODE if execution is not None else SMOKE_MODE

    out = Path(args.receipt)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(
        "\n".join(json.dumps(r) for r in receipts) + ("\n" if receipts else ""),
        encoding="utf-8",
    )
    summary = {
        "runs": args.runs,
        "mode": mode,
        "receipt": str(out),
        "stats": _summarize(receipts),
    }
    if execution is not None:
        summary["pipeline"] = execution.pipeline
    print(json.dumps(summary, indent=2))
    return 0


def run_all(target: str | None, n: int, execution: Execution | None = None):
    """Yield n receipts. Without execution: empty smoke stages (mode=offline_smoke).
    With execution: real offline pipeline stages (mode=offline, pipeline named)."""
    for _ in range(n):
        if execution is None:
            receipt = run_cycle(
                lambda: {},
                lambda f: None,
                lambda p: None,
                lambda: {"status": "offline-smoke"},
            )
            receipt["mode"] = SMOKE_MODE
        else:
            receipt = run_cycle(
                execution.perception_fn,
                execution.decision_fn,
                execution.dispatch_fn,
                execution.observe_fn,
            )
            receipt["mode"] = OFF_MODE
            receipt["pipeline"] = execution.pipeline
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
