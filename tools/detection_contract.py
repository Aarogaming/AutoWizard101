#!/usr/bin/env python
"""detection_contract.py — neutral candidate-detection interchange for offline detectors.

Normalizes the record shapes emitted by Diego exemplar matching, conjuration slot evidence,
ORB+RANSAC (`feature_match_orb`), temporal tracks and C# `VisualStateRecognizer` predictions
into the candidate shape read by native `DetectionQualificationService`.

This module emits **candidates only**. It invents no observations, sends no input and never
qualifies a detection; the native challenger remains the admission authority. Every adapter
requires the caller to supply frame/build/clock facts and a real evidence dependency.
"""

from __future__ import annotations

import math
from collections.abc import Mapping
from dataclasses import dataclass
from typing import Any

SCHEMA_VERSION = 1
TRACK_CONFIDENCE = 0.8
NOTE = "candidate detections only; native challenger must qualify before use"


@dataclass(frozen=True)
class CandidateDetection:
    """One candidate in the native wire shape (camelCase keys on export)."""

    label: str
    source: str
    dependencies: tuple[str, ...]
    frame_id: str
    build_sha256: str
    confidence: float
    observed_at_ms: int

    def validate(self) -> None:
        for name, value in (
            ("label", self.label),
            ("source", self.source),
            ("frameId", self.frame_id),
            ("buildSha256", self.build_sha256),
        ):
            if not isinstance(value, str) or not value.strip():
                raise ValueError("candidate needs a nonblank " + name)
        if (
            not isinstance(self.confidence, (int, float))
            or isinstance(self.confidence, bool)
            or not math.isfinite(self.confidence)
            or not 0.0 <= self.confidence <= 1.0
        ):
            raise ValueError("candidate confidence must be finite and in [0,1]")
        if (
            not isinstance(self.observed_at_ms, int)
            or isinstance(self.observed_at_ms, bool)
            or self.observed_at_ms < 0
        ):
            raise ValueError("candidate clock must be a nonnegative integer (ms)")
        if not self.dependencies or any(
            not isinstance(item, str) or not item.strip() for item in self.dependencies
        ):
            raise ValueError("candidate needs nonblank evidence dependencies")

    def export(self) -> dict:
        self.validate()
        return {
            "label": self.label,
            "source": self.source,
            "dependencies": list(self.dependencies),
            "frameId": self.frame_id,
            "buildSha256": self.build_sha256,
            "confidence": float(self.confidence),
            "observedAtMs": self.observed_at_ms,
        }


def document(candidates: list[CandidateDetection]) -> dict:
    """Wrap candidates in the root object consumed by `DetectionQualificationService.ReadSaved`."""
    return {
        "schemaVersion": SCHEMA_VERSION,
        "detections": [candidate.export() for candidate in candidates],
        "note": NOTE,
    }


def _get(record: Any, name: str) -> Any:
    if isinstance(record, Mapping) and name in record:
        return record[name]
    if hasattr(record, name):
        return getattr(record, name)
    raise ValueError("detector record is missing " + name)


def _get_any(record: Any, *names: str) -> Any:
    for name in names:
        if isinstance(record, Mapping) and name in record:
            return record[name]
        if hasattr(record, name):
            return getattr(record, name)
    raise ValueError("detector record is missing one of: " + ", ".join(names))


def from_orb(
    record: Any, *, observed_at_ms: int, build_sha256: str | None = None
) -> CandidateDetection:
    """ORB+RANSAC record -> candidate; dependency is the RANSAC inlier evidence."""
    build = build_sha256 or _get(record, "buildSha256")
    return CandidateDetection(
        label=str(_get(record, "label")),
        source="orb+ransac",
        dependencies=(f"orb-exemplar:{_get(record, 'inliers')}",),
        frame_id=str(_get(record, "frameId")),
        build_sha256=str(build),
        confidence=float(_get_any(record, "confidence", "score")),
        observed_at_ms=observed_at_ms,
    )


def from_track(
    track: Any,
    *,
    build_sha256: str,
    frame_id: str,
    observed_at_ms: int,
    confidence: float = TRACK_CONFIDENCE,
) -> CandidateDetection:
    """Temporal track -> candidate; dependency is the track history, not the detector."""
    return CandidateDetection(
        label=str(_get(track, "label")),
        source="temporal-tracker",
        dependencies=(f"track-history:{_get(track, 'track_id')}",),
        frame_id=frame_id,
        build_sha256=build_sha256,
        confidence=confidence,
        observed_at_ms=observed_at_ms,
    )


def from_diego(
    detection: Any,
    *,
    example_sha256: str,
    build_sha256: str,
    frame_id: str,
    observed_at_ms: int,
) -> CandidateDetection:
    """Diego exemplar detection (label/box/similarity) -> candidate."""
    return CandidateDetection(
        label=str(_get(detection, "label")),
        source="diego-exemplar",
        dependencies=(f"diego-example:{example_sha256}",),
        frame_id=frame_id,
        build_sha256=build_sha256,
        confidence=float(_get(detection, "similarity")),
        observed_at_ms=observed_at_ms,
    )


def from_conjuration(
    slot: Any,
    *,
    board_id: str,
    build_sha256: str,
    frame_id: str,
    observed_at_ms: int,
) -> CandidateDetection:
    """Conjuration slot evidence -> candidate; identity wins over caller-supplied state."""
    return CandidateDetection(
        label=str(_get(slot, "identity") or _get(slot, "state")),
        source="conjuration-slot",
        dependencies=(f"conjuration-board:{board_id}",),
        frame_id=frame_id,
        build_sha256=build_sha256,
        confidence=float(_get(slot, "similarity")),
        observed_at_ms=observed_at_ms,
    )


def from_visual_exemplar(
    prediction: Any,
    *,
    pack_sha256: str,
    build_sha256: str,
    frame_id: str,
    observed_at_ms: int,
) -> CandidateDetection:
    """C# VisualStateRecognizer prediction (state/similarity/reason) -> candidate."""
    return CandidateDetection(
        label=str(_get_any(prediction, "State", "state")),
        source="visual-exemplar",
        dependencies=(f"exemplar-pack:{pack_sha256}",),
        frame_id=frame_id,
        build_sha256=build_sha256,
        confidence=float(_get_any(prediction, "Similarity", "similarity")),
        observed_at_ms=observed_at_ms,
    )
