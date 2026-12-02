"""Build two playable Target Practice presets from locally recorded reference frames."""

import argparse
import base64
import hashlib
import io
import json
from pathlib import Path

from PIL import Image


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--archive", type=Path, default=Path(".local"))
    args = cli.parse_args()
    fixture = Path(__file__).resolve().parent
    dest = args.archive / "target-practice" / "recorded-buttons"
    dest.mkdir(parents=True, exist_ok=True)
    trainer = (
        (fixture / "index.html")
        .read_text(encoding="utf8")
        .replace(
            '<script src="session.js"></script>',
            "<script>" + (fixture / "session.js").read_text() + "</script>",
        )
    )
    for label, file, sha, bounds in [
        (
            "Continue",
            "diego-reward-ocr-probe-20261121/continue-color-2x.png",
            "49f566cc9e50217b83ef92c53bd2c273b274447baec300ada643ed27307a0c87",
            (15, 36, 193, 80),
        ),
        (
            "X",
            "inspect-current-wizard-20261124/live-deck-04/deck-root/operations/8748e00067314e8da1defa0dfb029f42/character-sheet.png",
            "2a2742200abe9028c40ddef5dc006e309af3b7a837e272d8ad50976d15348f17",
            (1721, 1015, 1769, 1058),
        ),
    ]:
        data = (args.archive / file).read_bytes()
        if hashlib.sha256(data).hexdigest() != sha:
            raise ValueError(f"Unexpected recording for {label}")
        buffer = io.BytesIO()
        with Image.open(io.BytesIO(data)) as image:
            image.crop(bounds).save(buffer, "PNG")
        preset = dict(
            label=label,
            sourceSha256=sha,
            bounds=bounds,
            png=base64.b64encode(buffer.getvalue()).decode(),
        )
        page = trainer.replace(
            'id="recorded-preset" type="application/json">null',
            'id="recorded-preset" type="application/json">' + json.dumps(preset),
        )
        page = page.replace(
            'href="drills.html"', 'href="' + (fixture / "drills.html").as_uri() + '"'
        )
        (dest / f"{label}.html").write_text(page, encoding="utf8")


if __name__ == "__main__":
    main()
