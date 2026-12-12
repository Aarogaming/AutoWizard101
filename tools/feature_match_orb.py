#!/usr/bin/env python
"""feature_match_orb.py — phase 1 invariant sprite/button matching (offline, read-only).

OpenCV ORB + Lowe ratio test + RANSAC homography recognize a target across scale/rotation.
Exemplar images are verified against registry SHA-256 hashes before use. Outputs are candidate
detections with source/frame/build — never action authority or verified outcomes.
Run with `.local/envs/dance/Scripts/python.exe` (cv2 already available there).
"""

from __future__ import annotations

import argparse
import hashlib
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from vision_target_registry import TargetDefinition, VisionTargetRegistry  # noqa: E402

MAX_IMAGE_BYTES = 16 * 1024 * 1024


def registry_from_export(doc: dict) -> VisionTargetRegistry:
    """Rebuild a registry from its own exported JSON (hashes/parameters only)."""
    registry = VisionTargetRegistry(doc["gameId"])
    for item in doc["targets"]:
        registry.add(
            TargetDefinition(
                item["targetId"],
                doc["gameId"],
                item["label"],
                item["kind"],
                tuple(item["exemplarSha256"]),
                item["descriptor"],
                item["minimumScore"],
                item.get("maximumScale", 1.0),
                tuple(item.get("rotations", (0,))),
                tuple(item.get("aliases", ())),
                item.get("qualification", "candidate"),
                item.get("version", 1),
                item.get("source", "game-pack"),
            )
        )
    return registry


def _load_image(path: Path):
    import cv2

    if not path.is_file() or path.stat().st_size > MAX_IMAGE_BYTES:
        raise ValueError("image unavailable or over budget")
    image = cv2.imread(str(path), cv2.IMREAD_GRAYSCALE)
    if image is None or image.size == 0:
        raise ValueError("image could not be decoded")
    return image


def _descriptors(image, orb):
    keypoints, descriptors = orb.detectAndCompute(image, None)
    if descriptors is None or len(descriptors) < 8:
        return [], None
    return keypoints, descriptors


def detect(
    targets: VisionTargetRegistry,
    exemplars: dict[str, Path],
    frame_path: Path,
    *,
    minimum_inliers: int = 8,
    ratio: float = 0.75,
    frame_id: str = "frame",
    build: str = "unknown-build",
) -> list[dict]:
    """Return candidate detections. Exemplar hash mismatches fail closed before any match."""
    import cv2
    import numpy as np

    if not 0.5 <= ratio <= 0.95 or minimum_inliers < 4:
        raise ValueError("matching parameters are out of bounds")
    frame = _load_image(frame_path)
    orb = cv2.ORB_create(nfeatures=1500)
    frame_points, frame_descriptors = _descriptors(frame, orb)
    if frame_descriptors is None:
        return []
    matcher = cv2.BFMatcher(cv2.NORM_HAMMING, crossCheck=False)
    results = []
    for target in targets.export()["targets"]:
        matched = []
        exemplar_size = None
        for digest in target["exemplarSha256"]:
            path = exemplars.get(digest)
            if path is None or not path.is_file():
                raise ValueError("exemplar image missing for registered digest")
            if hashlib.sha256(path.read_bytes()).hexdigest() != digest:
                raise ValueError("exemplar image hash mismatch")
            exemplar = _load_image(path)
            exemplar_size = exemplar.shape[:2]
            points, descriptors = _descriptors(exemplar, orb)
            if descriptors is None:
                continue
            for pair in matcher.knnMatch(descriptors, frame_descriptors, k=2):
                if len(pair) < 2:
                    continue
                first, second = pair
                if first.distance < ratio * second.distance:
                    matched.append(
                        (points[first.queryIdx].pt, frame_points[first.trainIdx].pt)
                    )
        if len(matched) < 4 or exemplar_size is None:
            continue
        source = np.float32([[a[0], a[1]] for a in matched]).reshape(-1, 1, 2)
        destination = np.float32([[b[0], b[1]] for b in matched]).reshape(-1, 1, 2)
        homography, mask = cv2.findHomography(source, destination, cv2.RANSAC, 5.0)
        if homography is None or mask is None:
            continue
        inliers = int(mask.sum())
        if inliers < minimum_inliers:
            continue
        height, width = exemplar_size
        corners = np.float32(
            [[0, 0], [width, 0], [width, height], [0, height]]
        ).reshape(-1, 1, 2)
        projected = cv2.perspectiveTransform(corners, homography).reshape(-1, 2)
        box = [
            float(projected[:, 0].min()),
            float(projected[:, 1].min()),
            float(projected[:, 0].max()),
            float(projected[:, 1].max()),
        ]
        score = min(1.0, inliers / max(1, len(matched)))
        results.append(
            {
                "targetId": target["targetId"],
                "label": target["label"],
                "kind": target["kind"],
                "box": [round(value, 2) for value in box],
                "score": round(score, 4),
                "inliers": inliers,
                "confidence": round(score, 4),
                "qualification": "candidate",
                "source": "orb+ransac",
                "frameId": frame_id,
                "buildSha256": build,
            }
        )
    return sorted(results, key=lambda item: item["score"], reverse=True)


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--registry", type=Path, required=True)
    ap.add_argument("--exemplars", type=Path, required=True)
    ap.add_argument("--frame", type=Path, required=True)
    ap.add_argument("--frame-id", default="frame")
    ap.add_argument("--build", default="unknown-build")
    ap.add_argument("--minimum-inliers", type=int, default=8)
    args = ap.parse_args()
    try:
        registry = registry_from_export(
            json.loads(args.registry.read_text(encoding="utf-8"))
        )
        exemplars = {
            hashlib.sha256(path.read_bytes()).hexdigest(): path
            for path in args.exemplars.glob("*")
            if path.is_file()
        }
        detections = detect(
            registry,
            exemplars,
            args.frame,
            frame_id=args.frame_id,
            build=args.build,
            minimum_inliers=args.minimum_inliers,
        )
    except (OSError, ValueError, ImportError, json.JSONDecodeError) as error:
        print("ERROR: " + str(error), file=sys.stderr)
        return 2
    print(json.dumps({"schemaVersion": 1, "detections": detections}, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
