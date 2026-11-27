#!/usr/bin/env python
"""embedding_research.py — offline research only (model-research env, never a runtime dep).

Trains a tiny contrastive embedding on synthetic augmentations of saved frames and compares
its separation with an ORB baseline on held-out pairs. Produces a JSON verdict — no live
vision, no input, no production model adoption.
"""

from __future__ import annotations

import argparse
import json
import random
import sys
from pathlib import Path

import cv2
import numpy as np
import torch
from PIL import Image
from torch import nn
import torch.nn.functional as F
from torchvision.transforms import functional as TF

MAX_IMAGES = 32
SIZE = 64


class TinyEmbedding(nn.Module):
    def __init__(self, dimension: int = 16):
        super().__init__()
        self.net = nn.Sequential(
            nn.Conv2d(1, 16, 3, padding=1),
            nn.ReLU(),
            nn.MaxPool2d(2),
            nn.Conv2d(16, 32, 3, padding=1),
            nn.ReLU(),
            nn.AdaptiveAvgPool2d(1),
            nn.Flatten(),
            nn.Linear(32, dimension),
        )

    def forward(self, x):
        return F.normalize(self.net(x), dim=1)


def load_images(directory: Path) -> list[torch.Tensor]:
    paths = sorted(p for p in directory.glob("*.jpg") if p.is_file())[:MAX_IMAGES]
    if len(paths) < 4:
        raise ValueError("need at least four saved images for research pairs")
    tensors = [
        TF.to_tensor(Image.open(path).convert("L").resize((SIZE, SIZE)))
        for path in paths
    ]
    return tensors, paths


def augment(image: torch.Tensor, rng: random.Random) -> torch.Tensor:
    angle = rng.uniform(-25, 25)
    scale = rng.uniform(0.85, 1.15)
    output = TF.affine(
        image,
        angle=angle,
        translate=[0, 0],
        scale=scale,
        shear=[0, 0],
        interpolation=TF.InterpolationMode.BILINEAR,
        fill=0.5,
    )
    return TF.resize(output, (SIZE, SIZE), interpolation=TF.InterpolationMode.BILINEAR)


def make_pairs(images, rng: random.Random, count: int):
    rows = []
    for _ in range(count):
        positive = rng.randrange(len(images))
        negative = rng.randrange(len(images))
        while negative == positive:
            negative = rng.randrange(len(images))
        rows.append(
            (
                augment(images[positive], rng),
                augment(images[positive], rng),
                1.0,
                positive,
                positive,
            )
        )
        rows.append(
            (augment(images[positive], rng), images[negative], 0.0, positive, negative)
        )
    rng.shuffle(rows)
    return rows


def orb_ratio(first_path: Path, second_path: Path) -> float:
    a = cv2.imread(str(first_path), cv2.IMREAD_GRAYSCALE)
    b = cv2.imread(str(second_path), cv2.IMREAD_GRAYSCALE)
    if a is None or b is None:
        return 0.0
    orb = cv2.ORB_create(nfeatures=1000)
    k1, d1 = orb.detectAndCompute(a, None)
    k2, d2 = orb.detectAndCompute(b, None)
    if d1 is None or d2 is None or len(d1) < 4 or len(d2) < 4:
        return 0.0
    pairs = cv2.BFMatcher(cv2.NORM_HAMMING).knnMatch(d1, d2, k=2)
    good = sum(
        1
        for pair in pairs
        if len(pair) == 2 and pair[0].distance < 0.75 * pair[1].distance
    )
    return good / max(4, min(len(d1), len(d2)))


def train(images, epochs: int, pairs: int, seed: int):
    torch.manual_seed(seed)
    rng = random.Random(seed)
    data = make_pairs(images, rng, pairs)
    model = TinyEmbedding()
    optimizer = torch.optim.Adam(model.parameters(), lr=1e-3)
    model.train()
    for _ in range(epochs):
        for left, right, label, _, _ in data:
            embedded = model(torch.stack([left, right]))
            similarity = F.cosine_similarity(embedded[0:1], embedded[1:2]).squeeze()
            target = torch.tensor(1.0 if label else -1.0)
            loss = F.margin_ranking_loss(
                similarity, torch.zeros_like(similarity), target, margin=0.4
            )
            optimizer.zero_grad()
            loss.backward()
            optimizer.step()
    return model


def evaluate(model, images, paths, seed: int, baseline: bool):
    rng = random.Random(seed + 1)
    held = make_pairs(images, rng, 20)
    model.eval()
    rows = []
    with torch.no_grad():
        for left, right, label, first_index, second_index in held:
            similarity = float(
                F.cosine_similarity(model(left[None]), model(right[None])).squeeze()
            )
            rows.append(
                (
                    similarity,
                    (
                        orb_ratio(paths[first_index], paths[second_index])
                        if baseline
                        else 0.0
                    ),
                    label,
                )
            )

    def metrics(column):
        positives = [row[column] for row in rows if row[2] == 1.0]
        negatives = [row[column] for row in rows if row[2] == 0.0]
        positive = sum(positives) / len(positives)
        negative = sum(negatives) / len(negatives)
        return {
            "positive_mean": round(positive, 4),
            "negative_mean": round(negative, 4),
            "separation": round(positive - negative, 4),
            "threshold_accuracy": round(
                sum((p > 0.5) for p in positives) / len(positives) * 0.5
                + sum((n <= 0.5) for n in negatives) / len(negatives) * 0.5,
                4,
            ),
        }

    return {
        "embedding": metrics(0),
        "orb": metrics(1) if baseline else None,
        "pairs": len(rows),
    }


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument(
        "--images", type=Path, default=Path(".local/diego-observer/tutorial")
    )
    ap.add_argument("--epochs", type=int, default=4)
    ap.add_argument("--pairs", type=int, default=20)
    ap.add_argument("--seed", type=int, default=20261126)
    ap.add_argument("--output", type=Path, required=True)
    args = ap.parse_args()
    try:
        images, paths = load_images(args.images)
        model = train(images, max(1, args.epochs), max(4, args.pairs), args.seed)
        result = evaluate(model, images, paths, args.seed, baseline=True)
        result.update(
            {
                "mode": "offline-research",
                "images": len(images),
                "epochs": args.epochs,
                "seed": args.seed,
                "note": "tiny contrastive CNN trained on synthetic augmentations; NOT a production model",
            }
        )
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_text(json.dumps(result, indent=2), encoding="utf-8")
    except (OSError, ValueError) as error:
        print("ERROR: " + str(error), file=sys.stderr)
        return 2
    print(json.dumps(result, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
