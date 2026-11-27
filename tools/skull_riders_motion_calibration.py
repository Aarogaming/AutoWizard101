"""Measure Skull Riders rider motion per action from recorded play logs (offline, read-only).

For each dispatched UP/LEFT/RIGHT (and idle stretches = Hold) it compares the rider centre at the
action frame with the rider centre ~horizon ms later, and reports percentile displacement envelopes
that SkullRidersFlight needs as caller-supplied sweeps (it assumes no speeds itself).
"""

import argparse
import json
import statistics


def centre(sample):
    p = sample.get("p")
    if not p:
        return None
    return (p["X"] + p["Width"] / 2.0, p["Y"] + p["Height"] / 2.0)


def measure(path, horizon):
    with open(path, encoding="utf-8") as handle:
        data = json.load(handle)
    samples = [s for s in data.get("samples", []) if centre(s)]
    out = {"UP": [], "LEFT": [], "RIGHT": [], "HOLD": []}
    for i, s in enumerate(samples):
        key = s.get("a") or "HOLD"
        if key not in out:
            continue
        start = centre(s)
        for later in samples[i + 1 :]:
            if later["t"] - s["t"] >= horizon:
                if later["t"] - s["t"] <= horizon * 1.6:
                    end = centre(later)
                    out[key].append((end[0] - start[0], end[1] - start[1]))
                break
    return out


def envelope(moves):
    if len(moves) < 5:
        return None
    xs = sorted(m[0] for m in moves)
    ys = sorted(m[1] for m in moves)

    def pct(values, q):
        return values[min(len(values) - 1, max(0, int(q * (len(values) - 1))))]

    return {
        "n": len(moves),
        "dx_p10": pct(xs, 0.1),
        "dx_p50": pct(xs, 0.5),
        "dx_p90": pct(xs, 0.9),
        "dy_p10": pct(ys, 0.1),
        "dy_p50": pct(ys, 0.5),
        "dy_p90": pct(ys, 0.9),
        "dy_mean": round(statistics.fmean(m[1] for m in moves), 1),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("logs", nargs="+")
    parser.add_argument("--horizon-ms", type=float, default=150.0)
    args = parser.parse_args()
    pooled = {"UP": [], "LEFT": [], "RIGHT": [], "HOLD": []}
    for path in args.logs:
        for key, moves in measure(path, args.horizon_ms).items():
            pooled[key].extend(moves)
    print(json.dumps({key: envelope(moves) for key, moves in pooled.items()}, indent=2))


if __name__ == "__main__":
    main()
