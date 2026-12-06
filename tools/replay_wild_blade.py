"""Offline comparison of a compact spell crop classifier with reviewed Twoface hands.

Slot centers below are annotations for this fixture only. The timer measures
classification of eight supplied crops and excludes hand detection and I/O.
"""

import hashlib
import json
import sys
from pathlib import Path
from time import perf_counter

import cv2
import numpy as np


def features(image):
    small = cv2.resize(image, (16, 12), interpolation=cv2.INTER_AREA)
    vector = small.astype(np.float32).ravel()
    vector -= vector.mean()
    return vector / max(np.linalg.norm(vector), 1e-6)


def train(pack, paths=None):
    # Fit one regularized linear score per name on scale and translation examples.
    vectors, labels = [], []
    for path in sorted(pack.glob("*.png") if paths is None else paths):
        name = path.stem.split("-")[0].replace("_", " ")
        patch = cv2.imread(str(path), cv2.IMREAD_GRAYSCALE)
        for width in (22, 32, 44):
            resized = cv2.resize(patch, (width, width * 3 // 4))
            padded = cv2.copyMakeBorder(resized, 2, 2, 2, 2, cv2.BORDER_REPLICATE)
            h, w = resized.shape
            for x in range(0, 5, 2):
                for y in range(0, 5, 2):
                    vectors.append(features(padded[y : y + h, x : x + w]))
                    labels.append(name)
    names, ids = np.unique(labels, return_inverse=True)
    x = np.stack(vectors)
    weights = np.linalg.solve(
        x.T @ x + np.eye(x.shape[1]) * 0.2, x.T @ np.eye(len(names))[ids]
    )
    return names, weights, x, ids


def classify(frame, center, model):
    names, weights, exemplars, ids = model
    cx, cy = center
    views = []
    for width in (24, 28, 32):
        h = width * 3 // 4
        for dy in (-2, 0, 2):
            for dx in (-2, 0, 2):
                left, top = cx + dx - width // 2, cy + dy - h // 2
                views.append(features(frame[top : top + h, left : left + width]))
    views = np.stack(views)
    scores = (views @ weights).max(axis=0)
    ranked = scores.argsort()[::-1]
    nearest = float((views @ exemplars[ids == ranked[0]].T).max())
    name = str(names[ranked[0]])
    return {
        "top_three": [str(names[i]) for i in ranked[:3]],
        "decision": name if nearest >= 0.80 and name != "Deck" else None,
        "nearest": nearest,
    }


def main(manifest, pack, output):
    model = train(pack)
    results = []
    for record in json.loads(manifest.read_text()):
        source = Path(record["source"])
        if hashlib.sha256(source.read_bytes()).hexdigest() != record["sourceSha256"]:
            raise ValueError(f"Changed source: {source}")
        frame = cv2.imread(str(source), cv2.IMREAD_GRAYSCALE)
        if frame.shape != (759, 1282):
            raise ValueError("Review new slot bounds for this fixture")
        start = perf_counter()
        slots = [
            classify(frame, (x, 388), model)
            for x in (477, 524, 571, 618, 665, 712, 759, 806)
        ]
        crop_ms = (perf_counter() - start) * 1000
        # Borrow only geometry from the saved hand reader. Join labels after prediction.
        binding = json.loads(
            (Path(record["output"]).parent / "bound-v2.json").read_bytes()
        )
        saved_frame = binding["frame"]
        if saved_frame["frame_sha256"].lower() != record["sourceSha256"]:
            raise ValueError("Card geometry belongs to a different frame")
        predictions = []
        for card in saved_frame["cards"]:
            box = card["client_fraction"]
            cx = round((box["x"] + box["width"] * 0.5) * frame.shape[1])
            cy = round((box["y"] + box["height"] * 0.35) * frame.shape[0])
            predictions.append((card["subject_id"], classify(frame, (cx, cy), model)))
        reference = {c["subject_id"]: c["template_name"] for c in binding["cards"]}
        results.append(
            {
                "encounter": record["encounter"],
                "slots": slots,
                "ms": crop_ms,
                "bound_cards": [
                    {"prediction": prediction, "reference": reference.get(subject)}
                    for subject, prediction in predictions
                ],
            }
        )
    with output.open("x") as dest:
        json.dump(results, dest, indent=2)


if __name__ == "__main__":
    main(*(Path(arg) for arg in sys.argv[1:]))
