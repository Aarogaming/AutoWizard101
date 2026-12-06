"""Summarize a completed or active signal-drills soak without retaining frame receipts."""

import argparse
import json
import statistics
import time
from collections import Counter, defaultdict
from pathlib import Path


def records(path):
    with path.open(encoding="utf8") as f:
        for line in f:
            if not line.endswith("\n"):
                break  # An active writer may be between the JSON and the newline.
            yield json.loads(line)


def summarize(root):
    config = json.loads((root / "settings.json").read_text())
    complete = (root / "finished.json").exists()
    cells = defaultdict(Counter)
    examples = {}
    elapsed = 0
    cohorts = defaultdict(Counter)
    for r in records(root / "sessions.jsonl"):
        cell = (r["mode"], r["skin"], r["scale"])
        counts = cells[cell]
        elapsed = r["seconds"]
        counts["deals"] += 1
        counts["pass"] += r["passed"]
        cohorts["original" if r["seed"] in config["previous"] else "new"].update(
            deals=1, passed=int(r["passed"])
        )
        frames = r["frames"]
        if not r["passed"]:
            lost = all(e["action"] == "wait board" for e in frames[-10:])
            counts["no-board" if lost else "unfinished"] += 1
            examples.setdefault(
                cell,
                (r["seed"], r["cycle"], frames[-1]["action"], frames[-1]["status"]),
            )
        for e in frames:
            if e["outcome"] == "wrong-swipe":
                counts["wrong swipe"] += 1
            if e["outcome"] == "unmatched-pair":
                counts[
                    (
                        "bad recall"
                        if "remembered" in e["action"]
                        else "exploration mismatch"
                    )
                ] += 1
    title = "Complete" if complete else "Interim"
    lines = [
        f"# Signal drills skin/scale soak ({title})",
        "",
        f"Last recorded deal at {elapsed/3600:.3f} hours. Original and new seed results: {dict((k,dict(v)) for k,v in cohorts.items())}.",
        "",
        "| Drill | Skin | Scale | Pass/deals | Board missing at stop | Other unfinished | Wrong swipe | Bad recall | Exploration mismatch |",
        "|---|---|---:|---:|---:|---:|---:|---:|---:|",
    ]
    for (mode, skin, scale), c in sorted(
        cells.items(), key=lambda kv: (kv[0][0], kv[0][1], float(kv[0][2]))
    ):
        lines.append(
            f"| {mode} | {skin} | {float(scale):.0%} | {c['pass']}/{c['deals']} | {c['no-board']} | {c['unfinished']} | {c['wrong swipe']} | {c['bad recall']} | {c['exploration mismatch']} |"
        )
    lines += ["", "### First observed failure in each condition", ""]
    for cell, ex in sorted(examples.items()):
        lines.append(
            f"- {' / '.join(cell)}: seed {ex[0]}, pass {ex[1]}, final action `{ex[2]}`, visible status `{ex[3]}`."
        )
    mem = list(records(root / "memory.jsonl"))
    lines += [
        "",
        "### Memory",
        "",
        f"{len(mem)} samples through {mem[-1]['seconds']/60:.1f} minutes. MiB, sampled about once per minute. Edge sums its process tree; summed RSS includes shared pages. Warm drift compares median private bytes during minutes 5 to 15 with the last ten minutes. A drift estimate alone cannot establish a leak.",
        "",
        "| Process | Private first / last / sampled peak | RSS first / last / sampled peak | Warm private drift |",
        "|---|---:|---:|---:|",
    ]
    for proc in ["rust", "driver", "edge"]:

        def triple(key):
            vals = [r[proc][key] / 2**20 for r in mem]
            return " / ".join(f"{x:.1f}" for x in [vals[0], vals[-1], max(vals)])

        early = [r[proc]["private"] for r in mem if 300 <= r["seconds"] < 900]
        late = [
            r[proc]["private"] for r in mem if r["seconds"] >= mem[-1]["seconds"] - 600
        ]
        drift = (
            f"{(statistics.median(late)-statistics.median(early))/2**20:+.1f}"
            if early and mem[-1]["seconds"] >= 1500
            else "pending"
        )
        lines.append(f"| {proc} | {triple('private')} | {triple('rss')} | {drift} |")
    return "\n".join(lines) + "\n"


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("root", type=Path)
    cli.add_argument("--out", type=Path)
    cli.add_argument(
        "--follow",
        action="store_true",
        help="Update output once a minute until the terminal receipt or driver exit.",
    )
    a = cli.parse_args()
    if a.follow and not a.out:
        cli.error("--follow requires --out")
    if a.follow:
        import psutil

        driver = psutil.Process(
            json.loads((a.root / "settings.json").read_text())["driver_pid"]
        )
    while True:
        report = summarize(a.root)
        if a.out:
            temporary = a.out.with_suffix(".tmp")
            temporary.write_text(report, encoding="utf8")
            temporary.replace(a.out)
        else:
            print(report)
        if (
            not a.follow
            or (a.root / "finished.json").exists()
            or not driver.is_running()
        ):
            break
        time.sleep(60)
