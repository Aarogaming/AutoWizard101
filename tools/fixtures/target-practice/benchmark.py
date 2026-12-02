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
    rounds = parser.parse_args().rounds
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
                for position_mode in ["Seeded", "Random", "Random"]:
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
                            pixels = (
                                image.resize((800, 420))
                                .convert("RGBA")
                                .tobytes("raw", "BGRA")
                            )
                        policy.stdin.write(pixels)
                        policy.stdin.flush()
                        action = policy.stdout.readline().decode().strip()
                        if action == "wait":
                            continue
                        x, y = map(int, action.split())
                        for kind in ["mousePressed", "mouseReleased"]:
                            rpc(
                                "Input.dispatchMouseEvent",
                                type=kind,
                                button="left",
                                clickCount=1,
                                x=clip["x"] + x * clip["width"] / 800,
                                y=clip["y"] + y * clip["height"] / 420,
                            )
                    run = evaluate("({seed:session.seed,results:session.results})")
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
