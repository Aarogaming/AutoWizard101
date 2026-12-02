"""Screenshot-only Signal drill endurance driver. Run from the repository root."""

import argparse
import base64
import io
import json
import os
import secrets
import struct
import subprocess
import tempfile
import time
from pathlib import Path
from urllib.request import urlopen

from PIL import Image
from websockets.sync.client import connect


def classify(mode, before, after):
    """Score only from the rendered status. This information never goes to the player."""
    if before == after:
        return None
    if "complete" in after or "All six" in after:
        return "completion"
    old_progress = before.split()[1]
    new_progress = after.split()[1]
    if old_progress != new_progress:
        return "pair-found" if mode == "pairs" else "leg-complete"
    if before.split()[-1] != after.split()[-1]:
        return "unmatched-pair" if mode == "pairs" else "wrong-swipe"
    return None


def main():
    cli = argparse.ArgumentParser()
    cli.add_argument("--holdouts", type=int, default=8)
    cli.add_argument(
        "--matrix",
        action="store_true",
        help="Rotate skins and board scales on bounded passes.",
    )
    cli.add_argument("--player", default="target/release/examples/signal_drills.exe")
    cli.add_argument("--passes", type=int, default=2)
    cli.add_argument("--seeds", type=int, nargs="+")
    cli.add_argument(
        "--skin-soak-hours",
        type=float,
        default=0,
        help="Repeat old and new seeds across a balanced skin/scale matrix for this wall time.",
    )
    args = cli.parse_args()
    if not 0 <= args.skin_soak_hours <= 24 or args.passes < 1 or args.holdouts < 0:
        cli.error("Invalid duration, passes or holdout count")
    seeds = args.seeds or [1] + [secrets.randbits(32) for _ in range(args.holdouts)]
    if args.skin_soak_hours:
        import psutil

        previous = args.seeds or [
            1,
            235141880,
            2599143541,
            2228998520,
            2739786937,
            1847178317,
            2029663550,
            3741540351,
            1241055283,
            3521005937,
            3738957696,
            3699833505,
            3255154868,
        ]
        seeds = list(dict.fromkeys(previous))
        while len(seeds) < len(set(previous)) + args.holdouts:
            candidate = secrets.randbits(32)
            if candidate not in seeds:
                seeds.append(candidate)
    root = Path(".local/signal-drills") / str(time.time_ns())
    root.mkdir(parents=True)
    print(root, flush=True)
    edge = (
        Path(os.environ["ProgramFiles(x86)"]) / "Microsoft/Edge/Application/msedge.exe"
    )
    page = Path(__file__).with_name("drills.html").resolve().as_uri()
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as profile:
        browser = subprocess.Popen(
            [
                edge,
                "--headless=new",
                "--disable-background-networking",
                "--no-first-run",
                "--window-size=1100,950",
                "--remote-debugging-port=0",
                "--user-data-dir=" + profile,
                "about:blank",
            ],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        policy = subprocess.Popen(
            [args.player],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
        )
        try:
            portfile = Path(profile) / "DevToolsActivePort"
            for _ in range(100):
                if portfile.exists():
                    break
                time.sleep(0.1)
            port = int(portfile.read_text().splitlines()[0])
            with urlopen(f"http://127.0.0.1:{port}/json/list", timeout=5) as reply:
                url = next(
                    t["webSocketDebuggerUrl"]
                    for t in json.load(reply)
                    if t["type"] == "page"
                )
            with connect(url, max_size=8000000) as sock:
                seq = 0

                def rpc(method, **params):
                    nonlocal seq
                    seq += 1
                    sock.send(json.dumps(dict(id=seq, method=method, params=params)))
                    while True:
                        res = json.loads(sock.recv(timeout=10))
                        if res.get("id") == seq:
                            if "error" in res:
                                raise RuntimeError(res["error"])
                            return res["result"]

                def evaluate(js):
                    reply = rpc("Runtime.evaluate", expression=js, returnByValue=True)
                    if "exceptionDetails" in reply:
                        raise RuntimeError(reply["exceptionDetails"])
                    return reply["result"].get("value")

                rpc("Page.navigate", url=page)
                for _ in range(100):
                    if evaluate("!!document.querySelector('#deal')"):
                        break
                    time.sleep(0.05)
                started = time.monotonic()
                stats = {"deals": 0, "passed": 0}
                last_memory = -60
                samples_saved = set()
                if args.skin_soak_hours:
                    (root / "settings.json").write_text(
                        json.dumps(
                            dict(
                                seeds=seeds,
                                previous=previous,
                                hours=args.skin_soak_hours,
                                browser_pid=browser.pid,
                                player_pid=policy.pid,
                                driver_pid=os.getpid(),
                                started_unix=time.time(),
                            )
                        )
                    )

                def memory(elapsed):
                    groups = {
                        "rust": [psutil.Process(policy.pid)],
                        "driver": [psutil.Process()],
                        "edge": [
                            psutil.Process(browser.pid),
                            *psutil.Process(browser.pid).children(recursive=True),
                        ],
                    }
                    row = {"seconds": round(elapsed, 2), "deals": stats["deals"]}
                    for label, processes in groups.items():
                        private = rss = count = 0
                        for proc in processes:
                            try:
                                info = proc.memory_info()
                            except psutil.NoSuchProcess:
                                continue
                            private += info.private
                            rss += info.rss
                            count += 1
                        row[label] = dict(private=private, rss=rss, count=count)
                    with (root / "memory.jsonl").open("a") as f:
                        f.write(json.dumps(row) + "\n")

                cycle = 0
                while cycle < args.passes or args.skin_soak_hours:
                    if (
                        args.skin_soak_hours
                        and time.monotonic() - started >= args.skin_soak_hours * 3600
                    ):
                        break
                    width, height = (900, 800) if cycle % 2 == 0 else (700, 900)
                    rpc(
                        "Emulation.setDeviceMetricsOverride",
                        width=width,
                        height=height,
                        deviceScaleFactor=1,
                        mobile=False,
                    )
                    for seed_index, seed in enumerate(seeds):
                        for mode, label in [
                            ("pairs", "Signal pairs"),
                            ("relay", "Signal relay"),
                        ]:
                            elapsed = time.monotonic() - started
                            if (
                                args.skin_soak_hours
                                and elapsed >= args.skin_soak_hours * 3600
                            ):
                                break
                            skin, scale = "classic", "1"
                            if args.skin_soak_hours or args.matrix:
                                cell = (cycle + seed_index) % 9
                                skin = ("classic", "ember", "paper")[cell % 3]
                                scale = ("1", ".8", "1.25")[cell // 3]
                                evaluate(
                                    f'for(const [id,v] of [["skin","{skin}"],["scale","{scale}"]]){{let e=document.getElementById(id);e.value=v;e.dispatchEvent(new Event("change"))}}'
                                )
                                if args.skin_soak_hours and elapsed - last_memory >= 60:
                                    memory(elapsed)
                                    last_memory = elapsed
                            # Only setup and the independent scorer access the page. Player stdin is pixels.
                            evaluate(
                                f'document.querySelector("#mode").value="{label}";document.querySelector("#seed").value="{seed}";document.querySelector("#deal").click()'
                            )
                            log = []
                            before = evaluate(
                                'document.querySelector("#state").innerText'
                            )
                            policy.stdin.write(
                                (b"R" if mode == "relay" else b"P")
                                + struct.pack("<HH", width, height)
                            )
                            for frame in range(64):
                                data = base64.b64decode(
                                    rpc("Page.captureScreenshot", format="png")["data"]
                                )
                                with Image.open(io.BytesIO(data)) as im:
                                    assert im.size == (width, height)
                                    pixels = im.convert("RGBA").tobytes("raw", "BGRA")
                                fault = None
                                if cycle % 2 and frame == 3:
                                    pixels = bytes(len(pixels))
                                    fault = "blank"
                                if cycle % 2 and frame == 5:
                                    pixels = previous
                                    fault = "duplicate"
                                previous = pixels
                                policy.stdin.write(b"F")
                                policy.stdin.write(pixels)
                                policy.stdin.flush()
                                action = policy.stdout.readline().decode().strip()
                                if not action:
                                    raise RuntimeError("player exited")
                                parts = action.split()
                                if parts[0] in ("click", "swipe"):
                                    x, y = map(int, parts[1:3])
                                    tx, ty = (
                                        map(int, parts[3:5])
                                        if parts[0] == "swipe"
                                        else (x, y)
                                    )
                                    if cycle % 2 and frame == 1:
                                        fault = "dropped-input"
                                    else:
                                        rpc(
                                            "Input.dispatchMouseEvent",
                                            type="mousePressed",
                                            x=x,
                                            y=y,
                                            button="left",
                                            buttons=1,
                                            clickCount=1,
                                        )
                                        try:
                                            if parts[0] == "swipe":
                                                rpc(
                                                    "Input.dispatchMouseEvent",
                                                    type="mouseMoved",
                                                    x=tx,
                                                    y=ty,
                                                    buttons=1,
                                                )
                                        finally:
                                            rpc(
                                                "Input.dispatchMouseEvent",
                                                type="mouseReleased",
                                                x=tx,
                                                y=ty,
                                                button="left",
                                                buttons=0,
                                                clickCount=1,
                                            )
                                status = evaluate(
                                    'document.querySelector("#state").innerText'
                                )
                                log.append(
                                    dict(
                                        frame=frame,
                                        action=action,
                                        fault=fault,
                                        status=status,
                                    )
                                )
                                log[-1]["outcome"] = classify(mode, before, status)
                                before = status
                                if (
                                    args.skin_soak_hours
                                    and len(log) >= 10
                                    and all(
                                        e["action"] == "wait board" for e in log[-10:]
                                    )
                                ):
                                    break
                                if action == "done":
                                    break
                            passed = action == "done" and status.startswith(
                                ("All six pairs found", "Relay complete")
                            )
                            key = (skin, scale, mode, action)
                            if not passed and (
                                not args.skin_soak_hours or key not in samples_saved
                            ):
                                samples_saved.add(key)
                                (root / f"{cycle}-{seed}-{mode}.png").write_bytes(data)
                            receipt = dict(
                                skin=skin,
                                scale=scale,
                                seconds=round(time.monotonic() - started, 3),
                                viewport=[width, height],
                                seed=seed,
                                mode=mode,
                                cycle=cycle,
                                passed=passed,
                                frames=log,
                            )
                            with (root / "sessions.jsonl").open("a") as f:
                                f.write(json.dumps(receipt) + "\n")
                            stats["deals"] += 1
                            stats["passed"] += int(passed)
                            if args.skin_soak_hours and stats["deals"] % 100:
                                continue
                            print(
                                cycle,
                                seed,
                                mode,
                                passed,
                                len(log),
                                status,
                                action,
                                flush=True,
                            )
                    cycle += 1
                if args.skin_soak_hours:
                    memory(time.monotonic() - started)
                    (root / "finished.json").write_text(
                        json.dumps(dict(**stats, seconds=time.monotonic() - started))
                    )
        finally:
            policy.stdin.close()
            policy.wait(timeout=5)
            browser.terminate()
            browser.wait(timeout=10)
    if stats["passed"] != stats["deals"]:
        raise SystemExit(1)


if __name__ == "__main__":
    main()
