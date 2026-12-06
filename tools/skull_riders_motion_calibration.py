"""Measure Skull Riders rider motion per action from recorded play logs (offline, read-only).

For each dispatched UP/LEFT/RIGHT (and idle stretches = Hold) it compares the rider centre at the
action frame with the rider centre ~horizon ms later, and reports percentile displacement envelopes
that SkullRidersFlight needs as caller-supplied sweeps (it assumes no speeds itself).

--clean keeps only samples with no other dispatched action inside the horizon, so an action's
envelope is not contaminated by the next key press. --sweep prints the envelope rounded outward
to a 4 px grid and always containing 0 (the shape W101SkullRidersPlay.Sweeps uses).
"""

import argparse
import json
import math
import statistics

ACTIONS = ("UP", "LEFT", "RIGHT", "HOLD")


def centre(sample):
    p = sample.get("p")
    if not p:
        return None
    return (p["X"] + p["Width"] / 2.0, p["Y"] + p["Height"] / 2.0)


def measure_samples(samples, horizon, clean=False, max_step=None):
    """Displacements per action over ~horizon ms from one log's sample list.

    max_step drops any window containing a frame-to-frame centre jump larger than this many
    pixels: in the saved logs real steps stay under ~72 px (p99.5) while tracker swaps to
    another red sprite jump 100-740 px, which would otherwise widen the outer percentiles.
    """
    samples = [s for s in samples if centre(s)]
    out = {key: [] for key in ACTIONS}
    for i, s in enumerate(samples):
        key = s.get("a") or "HOLD"
        if key not in out:
            continue
        start = centre(s)
        previous = start
        for later in samples[i + 1 :]:
            if clean and later["t"] - s["t"] < horizon and later.get("a"):
                break
            if max_step is not None:
                here = centre(later)
                if math.dist(previous, here) > max_step:
                    break
                previous = here
            if later["t"] - s["t"] >= horizon:
                if later["t"] - s["t"] <= horizon * 1.6:
                    end = centre(later)
                    out[key].append((end[0] - start[0], end[1] - start[1]))
                break
    return out


def measure(path, horizon, clean=False, max_step=None):
    with open(path, encoding="utf-8") as handle:
        data = json.load(handle)
    return measure_samples(data.get("samples", []), horizon, clean, max_step)


def pct(values, q):
    return values[min(len(values) - 1, max(0, int(q * (len(values) - 1))))]


def envelope(moves, low=0.1, high=0.9):
    if len(moves) < 5:
        return None
    xs = sorted(m[0] for m in moves)
    ys = sorted(m[1] for m in moves)
    return {
        "n": len(moves),
        "dx_lo": pct(xs, low),
        "dx_p50": pct(xs, 0.5),
        "dx_hi": pct(xs, high),
        "dy_lo": pct(ys, low),
        "dy_p50": pct(ys, 0.5),
        "dy_hi": pct(ys, high),
        "dy_mean": round(statistics.fmean(m[1] for m in moves), 1),
    }


def sweep(env, grid=4):
    """Envelope as (Dx0, Dx1, Dy0, Dy1), rounded outward to the grid and always containing 0."""
    if env is None:
        return None
    down = lambda v: min(0, grid * math.floor(v / grid))
    up = lambda v: max(0, grid * math.ceil(v / grid))
    return [down(env["dx_lo"]), up(env["dx_hi"]), down(env["dy_lo"]), up(env["dy_hi"])]


def union(a, b):
    if a is None or b is None:
        return a or b
    return [min(a[0], b[0]), max(a[1], b[1]), min(a[2], b[2]), max(a[3], b[3])]


def conservative_sweeps(logs, horizon, low=0.05, high=0.95, max_step=96.0):
    """Clean, swap-filtered sweeps per action: the union of the pooled envelope and each split-half
    (alternate logs) envelope, so a sweep never depends on which half of the runs happened to be kept.
    """
    halves = [logs[0::2], logs[1::2]]
    result = {}
    for key in ACTIONS:
        result[key] = None
    for group in [logs] + [h for h in halves if h]:
        pooled = {key: [] for key in ACTIONS}
        for path in group:
            for key, moves in measure(path, horizon, True, max_step).items():
                pooled[key].extend(moves)
        for key in ACTIONS:
            result[key] = union(result[key], sweep(envelope(pooled[key], low, high)))
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("logs", nargs="+")
    parser.add_argument("--horizon-ms", type=float, default=150.0)
    parser.add_argument("--low", type=float, default=0.1)
    parser.add_argument("--high", type=float, default=0.9)
    parser.add_argument("--clean", action="store_true")
    parser.add_argument("--sweep", action="store_true")
    parser.add_argument("--max-step-px", type=float, default=None)
    args = parser.parse_args()
    pooled = {key: [] for key in ACTIONS}
    for path in args.logs:
        for key, moves in measure(
            path, args.horizon_ms, args.clean, args.max_step_px
        ).items():
            pooled[key].extend(moves)
    result = {
        key: envelope(moves, args.low, args.high) for key, moves in pooled.items()
    }
    if args.sweep:
        result = {
            key: {"n": env and env["n"], "sweep": sweep(env)}
            for key, env in result.items()
        }
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
