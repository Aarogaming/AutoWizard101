"""Run from the repository root after cargo build -p maelstrom-reflex --example target_practice."""

import argparse
import base64
import io
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time
from urllib.request import urlopen

from PIL import Image
from websockets.sync.client import connect


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--rounds", choices=[75, 160], type=int, default=75)
    parser.add_argument("--seeds", type=int, nargs="+")
    parser.add_argument(
        "--unchecked", action="store_true", help="Replay without checking fresh pixels"
    )
    args = parser.parse_args()
    rounds = args.rounds
    edge = (
        Path(os.environ["ProgramFiles(x86)"]) / "Microsoft/Edge/Application/msedge.exe"
    )
    page = Path(__file__).with_name("index.html").resolve().as_uri()
    receipt = Path(".local/target-practice") / f"{time.time_ns()}.json"
    receipt.parent.mkdir(parents=True, exist_ok=True)
    runs = []
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as profile:
        browser = subprocess.Popen(
            [
                edge,
                "--headless=new",
                "--no-first-run",
                "--disable-background-networking",
                "--disable-extensions",
                "--remote-debugging-port=0",
                "--window-size=1000,800",
                "--user-data-dir=" + profile,
                "about:blank",
            ],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        policy = subprocess.Popen(
            ["target/debug/examples/target_practice.exe"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
        )
        try:
            port_file = Path(profile) / "DevToolsActivePort"
            for _ in range(200):
                if port_file.exists():
                    break
                time.sleep(0.05)
            port = int(port_file.read_text().splitlines()[0])
            with urlopen(f"http://127.0.0.1:{port}/json/list", timeout=5) as response:
                tab = next(t for t in json.load(response) if t["type"] == "page")
            with connect(tab["webSocketDebuggerUrl"], max_size=8_000_000) as socket:
                seq = 0

                def rpc(method, **params):
                    nonlocal seq
                    seq += 1
                    socket.send(json.dumps(dict(id=seq, method=method, params=params)))
                    while True:
                        reply = json.loads(socket.recv(timeout=10))
                        if reply.get("id") == seq:
                            if "error" in reply:
                                raise RuntimeError(reply["error"])
                            return reply["result"]

                def evaluate(expr):
                    reply = rpc("Runtime.evaluate", expression=expr, returnByValue=True)
                    if "exceptionDetails" in reply:
                        raise RuntimeError(reply["exceptionDetails"])
                    return reply["result"].get("value")

                rpc("Page.navigate", url=page)
                for _ in range(100):
                    if evaluate("typeof PracticeSession === 'function'"):
                        break
                    time.sleep(0.05)
                for seed in args.seeds or [1, None, None]:
                    position_mode = "Random" if seed is None else "Seeded"
                    if seed is not None:
                        evaluate(f'document.querySelector("#seed").value="{seed}"')
                    aims = []
                    frame_seq = 0
                    evaluate(
                        f'document.querySelector("#mode").value="{position_mode}";document.querySelector("#rounds").value="{rounds}"'
                    )
                    bounds = evaluate(
                        'document.querySelector("canvas").getBoundingClientRect().toJSON()'
                    )
                    clip = {k: bounds[k] for k in ["x", "y", "width", "height"]}
                    evaluate('document.querySelector("#start").click()')
                    deadline = time.monotonic() + 150
                    while evaluate("running"):
                        if time.monotonic() > deadline:
                            raise TimeoutError("Session did not finish")
                        data = rpc(
                            "Page.captureScreenshot",
                            format="png",
                            clip=dict(clip, scale=1),
                        )
                        with Image.open(
                            io.BytesIO(base64.b64decode(data["data"]))
                        ) as image:
                            thumb = image.resize((800, 420)).convert("RGB")
                            stamp = sum(
                                (thumb.getpixel((3 * i + 1, 1))[0] > 128) << i
                                for i in range(24)
                            )
                            pixels = (
                                image.resize((800, 420))
                                .convert("RGBA")
                                .tobytes("raw", "BGRA")
                            )
                        pixels = bytes(800 * 4 * 4) + pixels[800 * 4 * 4 :]
                        frame_seq += 1
                        policy.stdin.write(pixels)
                        policy.stdin.flush()
                        action = policy.stdout.readline().decode().strip()
                        if action == "wait":
                            continue
                        x, y = map(int, action.split())
                        aim = dict(
                            capture=frame_seq,
                            frame=stamp >> 8,
                            trial=stamp & 255,
                            x=x,
                            y=y,
                        )
                        aims.append(aim)
                        if not args.unchecked:
                            # Only inspect current pixels at the intent. No trial ID, clock or target state.
                            live = evaluate(
                                f"Array.from(ctx.getImageData({x},{y},1,1).data)"
                            )
                            if live[:3] != [255, 207, 102]:
                                aim["sent"] = False
                                continue
                        aim["sent"] = True
                        for kind in ["mousePressed", "mouseReleased"]:
                            rpc(
                                "Input.dispatchMouseEvent",
                                type=kind,
                                button="left",
                                clickCount=1,
                                x=clip["x"] + x * clip["width"] / 800,
                                y=clip["y"] + y * clip["height"] / 420,
                            )
                    run = evaluate(
                        "({seed:session.seed,results:session.results,clicks})"
                    )
                    run.update(aims=aims, checked=not args.unchecked)
                    assert len(run["clicks"]) == sum(a["sent"] for a in aims)
                    runs.append(run)
                    receipt.write_text(json.dumps(runs))
                    print(run["seed"], len(run["results"]), flush=True)
                print(receipt)
        finally:
            policy.stdin.close()
            policy.wait(timeout=5)
            browser.terminate()
            browser.wait(timeout=10)


if __name__ == "__main__":
    main()
