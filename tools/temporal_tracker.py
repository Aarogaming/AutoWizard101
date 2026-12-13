#!/usr/bin/env python
"""temporal_tracker.py — associate detection candidates across frames into stable tracks.

Pure stdlib: constant-velocity prediction + greedy nearest-cost association with IoU and label
gating. No camera, capture, process or input. Tracks are candidates, never action authority.
"""

from __future__ import annotations

from dataclasses import dataclass, field
from pathlib import Path

TRACK_ACTIVE = "active"
TRACK_LOST = "lost"


@dataclass
class Detection:
    label: str
    box: tuple[float, float, float, float]  # x1,y1,x2,y2
    confidence: float = 1.0
    frame_id: str = "frame"

    @classmethod
    def from_record(cls, record: dict) -> "Detection":
        """Consume an ORB candidate record (label/box/confidence/frameId) without inferring more."""
        if not isinstance(record, dict) or "label" not in record or "box" not in record:
            raise ValueError("detection record must carry label and box")
        box = record["box"]
        if not isinstance(box, (list, tuple)) or len(box) != 4:
            raise ValueError("detection box must be [x1,y1,x2,y2]")
        confidence = record.get("confidence", 1.0)
        if not isinstance(confidence, (int, float)) or not 0 <= confidence <= 1:
            raise ValueError("detection confidence must be in 0..1")
        return cls(
            record["label"],
            tuple(float(v) for v in box),
            float(confidence),
            str(record.get("frameId", "frame")),
        )


@dataclass
class Track:
    track_id: int
    label: str
    box: tuple[float, float, float, float]
    velocity: tuple[float, float] = (0.0, 0.0)
    age: int = 0
    hits: int = 1
    lost: int = 0
    state: str = TRACK_ACTIVE
    last_ms: float = 0.0
    history: list[str] = field(default_factory=list)


def center(box):
    return ((box[0] + box[2]) / 2.0, (box[1] + box[3]) / 2.0)


def iou(a, b) -> float:
    x1, y1 = max(a[0], b[0]), max(a[1], b[1])
    x2, y2 = min(a[2], b[2]), min(a[3], b[3])
    if x2 <= x1 or y2 <= y1:
        return 0.0
    intersection = (x2 - x1) * (y2 - y1)
    area_a = max(0.0, a[2] - a[0]) * max(0.0, a[3] - a[1])
    area_b = max(0.0, b[2] - b[0]) * max(0.0, b[3] - b[1])
    union = area_a + area_b - intersection
    return intersection / union if union > 0 else 0.0


class TemporalTracker:
    def __init__(
        self,
        *,
        maximum_distance: float = 120.0,
        maximum_lost: int = 3,
        position_alpha: float = 0.7,
        velocity_alpha: float = 0.5,
    ):
        if (
            maximum_distance <= 0
            or maximum_lost < 0
            or not 0 < position_alpha <= 1
            or not 0 <= velocity_alpha <= 1
        ):
            raise ValueError("tracker parameters out of bounds")
        self.maximum_distance = maximum_distance
        self.maximum_lost = maximum_lost
        self.position_alpha = position_alpha
        self.velocity_alpha = velocity_alpha
        self._tracks: dict[int, Track] = {}
        self._next_id = 1

    def update(self, detections: list[Detection], now_ms: float) -> list[Track]:
        if not isinstance(detections, list) or not 0 <= now_ms < 1e15:
            raise ValueError("detections and host clock must be qualified")
        for detection in detections:
            if (
                not isinstance(detection, Detection)
                or not detection.label.strip()
                or len(detection.box) != 4
                or not all(v == v and abs(v) < 1e9 for v in detection.box)
                or detection.box[2] < detection.box[0]
                or detection.box[3] < detection.box[1]
            ):
                raise ValueError("unqualified detection")
        predicted = {}
        for track in self._tracks.values():
            dt = max(0.0, (now_ms - track.last_ms) / 1000.0)
            cx, cy = center(track.box)
            predicted[track.track_id] = (
                (cx + track.velocity[0] * dt, cy + track.velocity[1] * dt),
                track,
            )
        used: set[int] = set()
        for detection in sorted(detections, key=lambda d: d.confidence, reverse=True):
            dcx, dcy = center(detection.box)
            candidates = []
            for track_id, (position, track) in predicted.items():
                pcx, pcy = position
                if track_id in used or track.label != detection.label:
                    continue
                distance = ((dcx - pcx) ** 2 + (dcy - pcy) ** 2) ** 0.5
                overlap = iou(detection.box, track.box)
                cost = distance + (1.0 - overlap) * 40.0
                if distance <= self.maximum_distance or overlap >= 0.5:
                    candidates.append((cost, track_id))
            if not candidates:
                track = Track(
                    self._next_id,
                    detection.label,
                    detection.box,
                    last_ms=now_ms,
                    history=[detection.frame_id],
                )
                self._tracks[track.track_id] = track
                used.add(track.track_id)  # newly created tracks are not "lost"
                self._next_id += 1
                continue
            _, track_id = min(candidates)
            used.add(track_id)
            track = self._tracks[track_id]
            dt = max(0.001, (now_ms - track.last_ms) / 1000.0)
            new_velocity = (
                (dcx - center(track.box)[0]) / dt,
                (dcy - center(track.box)[1]) / dt,
            )
            track.velocity = (
                track.velocity[0] * (1 - self.velocity_alpha)
                + new_velocity[0] * self.velocity_alpha,
                track.velocity[1] * (1 - self.velocity_alpha)
                + new_velocity[1] * self.velocity_alpha,
            )
            track.box = tuple(
                track.box[i] * (1 - self.position_alpha)
                + detection.box[i] * self.position_alpha
                for i in range(4)
            )
            track.last_ms = now_ms
            track.age += 1
            track.hits += 1
            track.lost = 0
            track.state = TRACK_ACTIVE
            track.history.append(detection.frame_id)
        for track_id, track in self._tracks.items():
            if track_id in used:
                continue
            track.lost += 1
            track.state = TRACK_LOST
        self._tracks = {
            track_id: track
            for track_id, track in self._tracks.items()
            if track.lost <= self.maximum_lost
        }
        return [
            Track(**vars(track))
            for track in sorted(self._tracks.values(), key=lambda t: t.track_id)
        ]


def main() -> int:
    import argparse
    import json

    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--detections", type=Path, help="JSON array of detection records")
    ap.add_argument("--times", nargs="*", type=float, default=[0.0, 100.0, 200.0])
    args = ap.parse_args()
    if not args.detections:
        ap.error("--detections is required")
    records = json.loads(args.detections.read_text(encoding="utf-8"))
    tracker = TemporalTracker()
    frames = []
    for index, (frame, now) in enumerate(zip(records, args.times)):
        detections = [
            Detection(
                d["label"], tuple(d["box"]), d.get("confidence", 1.0), f"f{index}"
            )
            for d in frame
        ]
        frames.append([vars(track) for track in tracker.update(detections, now)])
    print(json.dumps({"schemaVersion": 1, "frames": frames}, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
