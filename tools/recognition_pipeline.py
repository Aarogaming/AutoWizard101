#!/usr/bin/env python
"""recognition_pipeline.py — join saved-frame ORB detections and temporal tracks offline.

Emits candidate records in the format consumed by native DetectionQualificationService:
label, source, dependencies (disjoint per channel), frameId, buildSha256, confidence,
observedAtMs. No client, capture, hook, input or qualification is performed here.
Run with `.local/envs/dance/Scripts/python.exe` (cv2 already available).
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))
from feature_match_orb import detect, registry_from_export  # noqa: E402
from temporal_tracker import Detection, TemporalTracker  # noqa: E402


def join(
    frames: list[Path],
    registry_doc: dict,
    exemplars: Path,
    build: str,
    clock_start_ms: int = 100,
    step_ms: int = 100,
) -> dict:
    if not frames or not registry_doc or not exemplars.is_dir() or not build.strip():
        raise ValueError("frames, registry, exemplar directory and build are required")
    if (
        type(clock_start_ms) is not int
        or clock_start_ms < 0
        or type(step_ms) is not int
        or step_ms <= 0
    ):
        raise ValueError("host clock parameters are invalid")
    registry = registry_from_export(registry_doc)
    hashes = {path.stem: path for path in exemplars.glob("*") if path.is_file()}
    from hashlib import sha256

    exemplar_paths = {
        sha256(path.read_bytes()).hexdigest(): path for path in hashes.values()
    }
    tracker = TemporalTracker()
    rows = []
    for index, frame in enumerate(frames):
        if not frame.is_file():
            raise ValueError("frame unavailable: " + str(frame))
        candidates = detect(
            registry, exemplar_paths, frame, frame_id=f"f{index}", build=build
        )
        now = clock_start_ms + index * step_ms
        tracked = tracker.update(
            [Detection.from_record(candidate) for candidate in candidates], now
        )
        for candidate in candidates:
            rows.append(
                {
                    "label": candidate["label"],
                    "source": "orb+ransac",
                    "dependencies": [
                        "orb-exemplar:" + str(candidate.get("inliers", 0))
                    ],
                    "frameId": candidate["frameId"],
                    "buildSha256": build,
                    "confidence": candidate["confidence"],
                    "observedAtMs": now,
                }
            )
        for track in tracked:
            if track.hits < 2 or track.state != "active":
                continue
            rows.append(
                {
                    "label": track.label,
                    "source": "temporal-tracker",
                    "dependencies": ["track-history:" + str(track.track_id)],
                    "frameId": f"f{index}",
                    "buildSha256": build,
                    "confidence": 0.8,
                    "observedAtMs": now,
                }
            )
    return {
        "schemaVersion": 1,
        "detections": rows,
        "note": "candidate detections only; native challenger must qualify before use",
    }


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--frames", nargs="+", type=Path, required=True)
    ap.add_argument("--registry", type=Path, required=True)
    ap.add_argument("--exemplars", type=Path, required=True)
    ap.add_argument("--build", required=True)
    ap.add_argument("--output", type=Path, required=True)
    args = ap.parse_args()
    try:
        result = join(
            args.frames,
            json.loads(args.registry.read_text(encoding="utf-8")),
            args.exemplars,
            args.build,
        )
    except (OSError, ValueError, json.JSONDecodeError, ImportError) as error:
        print("ERROR: " + str(error), file=sys.stderr)
        return 2
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(result, indent=2), encoding="utf-8")
    print("candidate detections: " + str(len(result["detections"])))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
