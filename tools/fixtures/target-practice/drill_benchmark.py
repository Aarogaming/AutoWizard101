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
    cli.add_argument("--passes", type=int, default=2)
    cli.add_argument("--seeds", type=int, nargs="+")
    args = cli.parse_args()
    seeds = args.seeds or [1] + [secrets.randbits(32) for _ in range(args.holdouts)]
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
            ["target/release/examples/signal_drills.exe"],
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
                for cycle in range(args.passes):
                    width, height = (900, 800) if cycle % 2 == 0 else (700, 900)
                    rpc(
                        "Emulation.setDeviceMetricsOverride",
                        width=width,
                        height=height,
                        deviceScaleFactor=1,
                        mobile=False,
                    )
                    for seed in seeds:
                        for mode, label in [
                            ("pairs", "Signal pairs"),
                            ("relay", "Signal relay"),
                        ]:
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
                                if action == "done":
                                    break
                            passed = action == "done" and status.startswith(
                                ("All six pairs found", "Relay complete")
                            )
                            if not passed:
                                (root / f"{cycle}-{seed}-{mode}.png").write_bytes(data)
                            receipt = dict(
                                seed=seed,
                                mode=mode,
                                cycle=cycle,
                                passed=passed,
                                frames=log,
                            )
                            with (root / "sessions.jsonl").open("a") as f:
                                f.write(json.dumps(receipt) + "\n")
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
        finally:
            policy.stdin.close()
            policy.wait(timeout=5)
            browser.terminate()
            browser.wait(timeout=10)
    results = [
        json.loads(line) for line in (root / "sessions.jsonl").read_text().splitlines()
    ]
    if not all(r["passed"] for r in results):
        raise SystemExit(1)


if __name__ == "__main__":
    main()
