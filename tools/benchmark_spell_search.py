"""Offline Wild Blade whole-hand search with encounter-separated replay scoring.

The JSON manifest contains a pack path and frames with path, sha256, split and
optional card rectangle [x,y,w,h]. Only 'teach' rectangles enter the matcher.
Coordinates from other splits are read exclusively by the scorer.
"""

import hashlib
import json
import sys
from collections import Counter
from pathlib import Path

import cv2
import numpy as np

from replay_wild_blade import features, train


def load_frame(row):
    data = Path(row["path"]).read_bytes()
    if hashlib.sha256(data).hexdigest() != row["sha256"]:
        raise ValueError(f"Changed frame: {row['path']}")
    return cv2.imdecode(np.frombuffer(data, np.uint8), cv2.IMREAD_GRAYSCALE)


def variant(frame, i):
    # Search the full width of the planning hand. Preserve the transformation
    # for scoring in source coordinates; no annotated location enters search.
    h, w = frame.shape
    scale = 960 / w * (1 if i == 0 else (0.65, 0.85, 1.15, 1.5, 1.8)[(i - 1) % 5])
    dx = (960 - w * scale) / 2 + (0 if i == 0 else (i * 31) % 145 - 72)
    dy = 100 - h * 0.51 * scale + (0 if i == 0 else (i * 13) % 37 - 18)
    mat = np.float32([[scale, 0, dx], [0, scale, dy]])
    view = cv2.warpAffine(frame, mat, (960, 200), borderMode=cv2.BORDER_CONSTANT)
    if i and i % 3 == 0:
        view = cv2.convertScaleAbs(view, alpha=0.63, beta=12)
    if i and i % 4 == 0:
        _, encoded = cv2.imencode(".jpg", view, [cv2.IMWRITE_JPEG_QUALITY, 50])
        view = cv2.imdecode(encoded, cv2.IMREAD_GRAYSCALE)
    return view, scale, dx, dy


def search(view, references, model):
    names, weights, _, _ = model
    candidates = []
    proposals = []
    for template in references:
        for width in (12, 15, 18, 21, 24, 28, 32, 38, 45, 54, 66, 80):
            height = round(width * 0.75)
            scaled = cv2.resize(template, (width, height), interpolation=cv2.INTER_AREA)
            scores = cv2.matchTemplate(view, scaled, cv2.TM_CCOEFF_NORMED)
            for _ in range(3):
                _, corr, _, (x, y) = cv2.minMaxLoc(scores)
                if corr < 0.66:
                    break
                region = view[y : y + height, x : x + width]
                proposals.append((x + width / 2, y + height / 2))
                if (
                    corr >= 0.70
                    and names[np.argmax(features(region) @ weights)] == "Wild Blade"
                ):
                    candidates.append((corr, x + width / 2, y + height / 2, width))
                scores[
                    max(0, y - height // 2) : y + height // 2 + 1,
                    max(0, x - width // 2) : x + width // 2 + 1,
                ] = -1
    keep = []
    for hit in sorted(candidates, reverse=True):
        if all(
            abs(hit[1] - p[1]) > max(hit[3], p[3]) / 2
            or abs(hit[2] - p[2]) > max(hit[3], p[3]) / 2
            for p in keep
        ):
            keep.append(hit)
    return keep, proposals


def relocate(frame, row, i):
    # Synthetic challenge: replace the former slot with its neighbor, then draw
    # the target about its center at a new slot. Search never receives this box.
    x, y, w, h = row["box"]
    pitch = row["slot_pitch"]
    target = frame[y : y + h, x : x + w].copy()
    scene = frame.copy()
    scene[y : y + h, x : x + w] = frame[y : y + h, x + pitch : x + pitch + w]
    factor = (1, 1.5, 2)[(i // 5) % 3]
    art = cv2.resize(target, None, fx=factor, fy=factor, interpolation=cv2.INTER_CUBIC)
    if i % 2:
        art = cv2.convertScaleAbs(art, alpha=0.55, beta=35)
    nh, nw = art.shape
    left = x + (i % 5 + 1) * pitch + (w - nw) // 2
    top = y + (h - nh) // 2
    scene[top : top + nh, left : left + nw] = art
    return scene, [left, top, nw, nh]


def evaluate(manifest, output, split, count, relocate_target=False):
    config = json.loads(manifest.read_bytes())
    cv2.setNumThreads(1)
    pack = Path(config["pack"])
    paths = []
    for name, digest in config["training_templates"].items():
        path = pack / name
        if hashlib.sha256(path.read_bytes()).hexdigest() != digest:
            raise ValueError(f"Changed training template: {name}")
        paths.append(path)
    model = train(pack, paths)
    refs = [cv2.imread(str(f), 0) for f in paths if f.name.startswith("Wild_Blade")]
    if split == "holdout" and {
        r["encounter"] for r in config["frames"] if r["split"] == "holdout"
    } & {
        r["encounter"]
        for r in config["frames"]
        if r["split"] in ("teach", "development")
    }:
        raise ValueError("Holdout encounter overlaps development")
    for r in config["frames"]:
        if r["split"] == "teach":
            x, y, w, h = r["art"]
            refs.append(load_frame(r)[y : y + h, x : x + w])
    results = []
    totals = Counter()
    for r in config["frames"]:
        if r["split"] != split:
            continue
        frame = load_frame(r)
        if relocate_target and "slot_pitch" not in r:
            continue
        for i in range(count):
            if relocate_target:
                scene, box = relocate(frame, r, i)
                view, s, dx, dy = variant(scene, 0)
            else:
                box = r.get("box")
                view, s, dx, dy = variant(frame, i)
            hits, proposals = search(view, refs, model)
            points = [[(x - dx) / s, (y - dy) / s, score] for score, x, y, _ in hits]
            proposed = bool(box) and any(
                box[0] <= (x - dx) / s < box[0] + box[2]
                and box[1] <= (y - dy) / s < box[1] + box[3]
                for x, y in proposals
            )
            correct = sum(
                bool(box)
                and box[0] <= x < box[0] + box[2]
                and box[1] <= y < box[1] + box[3]
                for x, y, _ in points
            )
            totals.update(
                rounds=1,
                targets=int(bool(box)),
                located=int(proposed),
                found=min(correct, 1),
                false_names=len(points) - min(correct, 1),
            )
            results.append(
                dict(
                    frame=r["path"],
                    variant=i,
                    detections=points,
                    proposed=proposed,
                    identified=bool(correct),
                )
            )
    with output.open("x") as out:
        json.dump(dict(totals=dict(totals), results=results), out)
    print(dict(totals))


if __name__ == "__main__":
    evaluate(
        Path(sys.argv[1]),
        Path(sys.argv[2]),
        sys.argv[3],
        int(sys.argv[4]),
        "--relocate" in sys.argv[5:],
    )
