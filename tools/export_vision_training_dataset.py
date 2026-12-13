"""Export Maelstrom captures (frames/video + ui-observations.jsonl/.events.jsonl + inputs)
into a dense, temporally aligned JSONL training dataset for Wizard101 and generic RPGs.

Outputs `dataset.jsonl` and `manifest.json` with zero runtime model dependencies.
"""

from __future__ import annotations

import argparse
import bisect
import json
import shutil
import subprocess
from collections import Counter
from pathlib import Path
from typing import Any


def _load_jsonl(path: Path) -> list[dict[str, Any]]:
    records: list[dict[str, Any]] = []
    if not path.exists():
        return records
    with path.open("r", encoding="utf-8", errors="replace") as handle:
        for line in handle:
            text = line.strip()
            if not text:
                continue
            try:
                obj = json.loads(text)
            except json.JSONDecodeError:
                continue
            if isinstance(obj, dict):
                records.append(obj)
    return records


def _load_input_events(capture_dir: Path) -> list[dict[str, Any]]:
    for candidate in ("input-events.json", "inputs.json"):
        path = capture_dir / candidate
        if not path.exists():
            continue
        try:
            data = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError):
            continue
        if isinstance(data, list):
            return [item for item in data if isinstance(item, dict)]
        if isinstance(data, dict) and isinstance(data.get("events"), list):
            return [item for item in data["events"] if isinstance(item, dict)]
    return []


def _extract_tags(obs: dict[str, Any], game: str) -> list[str]:
    tags = [f"game:{game}"]
    if obs.get("loading") is True:
        tags.append("state:loading")
    states = obs.get("states") or {}
    if isinstance(states, dict):
        for key, val in states.items():
            if val is True:
                tags.append(f"state:{key}")
    title = obs.get("stableInteractionTitle") or obs.get("interactionTitle")
    if isinstance(title, str) and title.strip():
        tags.append(f"interaction:{title.strip()}")
    facts = obs.get("facts") or {}
    if isinstance(facts, dict):
        for fact_key, fact_val in facts.items():
            if fact_val is True:
                tags.append(f"fact:{fact_key}")
    return sorted(set(tags))


def _nearest_prior(
    sorted_ticks: list[int], items: list[dict[str, Any]], target_tick: int
) -> dict[str, Any] | None:
    if not sorted_ticks:
        return None
    idx = bisect.bisect_right(sorted_ticks, target_tick) - 1
    if idx < 0:
        return items[0]
    return items[idx]


def _extract_video_frames(
    capture_dir: Path, output_dir: Path, max_frames: int = 300
) -> list[Path]:
    videos = sorted(capture_dir.rglob("*.mp4"))
    if not videos or max_frames <= 0:
        return []
    video_path = videos[0]
    frames_dir = output_dir / "frames"
    frames_dir.mkdir(parents=True, exist_ok=True)

    try:
        import cv2  # type: ignore

        cap = cv2.VideoCapture(str(video_path))
        if cap.isOpened():
            total = int(cap.get(cv2.CAP_PROP_FRAME_COUNT) or 0)
            step = max(1, total // max_frames) if total > 0 else 1
            extracted: list[Path] = []
            idx = 0
            while len(extracted) < max_frames:
                ok, frame = cap.read()
                if not ok:
                    break
                if idx % step == 0:
                    out_file = frames_dir / f"frame_{idx:06d}.jpg"
                    cv2.imwrite(str(out_file), frame)
                    extracted.append(out_file)
                idx += 1
            cap.release()
            if extracted:
                return extracted
    except Exception:
        pass

    ffmpeg = shutil.which("ffmpeg")
    if ffmpeg:
        pattern = str(frames_dir / "frame_%06d.jpg")
        subprocess.run(
            [
                ffmpeg,
                "-y",
                "-i",
                str(video_path),
                "-vf",
                "fps=2",
                "-frames:v",
                str(max_frames),
                pattern,
            ],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            check=False,
        )
        return sorted(frames_dir.glob("frame_*.jpg"))
    return []


def export_capture(
    capture_dir: Path,
    output_dir: Path,
    game: str = "wizard101",
    extract_video_frames: bool = False,
) -> dict[str, Any]:
    """Export one capture directory into `dataset.jsonl` and `manifest.json`."""
    capture_dir = capture_dir.resolve()
    output_dir = output_dir.resolve()
    output_dir.mkdir(parents=True, exist_ok=True)

    obs_candidates = list(capture_dir.rglob("*.events.jsonl")) + list(
        capture_dir.rglob("ui-observations.jsonl")
    )
    observations: list[dict[str, Any]] = []
    for obs_file in obs_candidates:
        observations.extend(_load_jsonl(obs_file))

    def _tick_of(item: dict[str, Any]) -> int:
        for key in (
            "sourceObservedUtcTicks",
            "observedUtcTicks",
            "subscriberUtcTicks",
            "utcTicks",
        ):
            val = item.get(key)
            if isinstance(val, int) and val > 0:
                return val
        return 0

    observations = [o for o in observations if _tick_of(o) > 0]
    observations.sort(key=_tick_of)
    obs_ticks = [_tick_of(o) for o in observations]

    inputs = _load_input_events(capture_dir)
    inputs.sort(key=_tick_of)
    input_ticks = [_tick_of(i) for i in inputs]

    # Collect saved image frames if present (PNG/JPG), or decode capture.mp4 if requested.
    frames = sorted(
        [
            p
            for p in capture_dir.rglob("*")
            if p.suffix.lower() in {".png", ".jpg", ".jpeg"}
        ],
        key=lambda p: p.name,
    )
    extracted_from_video = False
    if not frames and extract_video_frames:
        frames = _extract_video_frames(capture_dir, output_dir)
        extracted_from_video = len(frames) > 0

    dataset_path = output_dir / "dataset.jsonl"
    tag_counts: Counter[str] = Counter()
    written = 0

    with dataset_path.open("w", encoding="utf-8") as out:
        if observations:
            for idx, obs in enumerate(observations):
                tick = _tick_of(obs)
                next_obs = (
                    observations[idx + 1] if idx + 1 < len(observations) else None
                )
                inp = _nearest_prior(input_ticks, inputs, tick)
                tags = _extract_tags(obs, game)
                for tag in tags:
                    tag_counts[tag] += 1
                frame_ref = None
                if idx < len(frames):
                    frame_ref = str(
                        frames[idx].relative_to(
                            output_dir if extracted_from_video else capture_dir
                        )
                    )
                record = {
                    "schemaVersion": 1,
                    "sampleIndex": idx,
                    "game": game,
                    "observedUtcTicks": tick,
                    "kind": obs.get("kind", "tree"),
                    "loading": obs.get("loading"),
                    "states": obs.get("states"),
                    "stableStates": obs.get("stableStates"),
                    "interactionTitle": obs.get("stableInteractionTitle")
                    or obs.get("interactionTitle"),
                    "questContext": obs.get("stableQuestContext")
                    or obs.get("questContext"),
                    "resources": obs.get("resources"),
                    "facts": obs.get("facts"),
                    "metaTags": tags,
                    "inputEvent": inp,
                    "nextStates": next_obs.get("states") if next_obs else None,
                    "framePath": frame_ref,
                }
                out.write(json.dumps(record, ensure_ascii=False) + "\n")
                written += 1
        else:
            for idx, frame in enumerate(frames):
                tags = [f"game:{game}", "kind:frame-only"]
                tag_counts.update(tags)
                record = {
                    "schemaVersion": 1,
                    "sampleIndex": idx,
                    "game": game,
                    "observedUtcTicks": 0,
                    "kind": "frame",
                    "metaTags": tags,
                    "framePath": str(frame.relative_to(capture_dir)),
                }
                out.write(json.dumps(record, ensure_ascii=False) + "\n")
                written += 1

    manifest = {
        "schemaVersion": 1,
        "game": game,
        "captureDirectory": str(capture_dir),
        "datasetPath": str(dataset_path),
        "samplesWritten": written,
        "observationRecords": len(observations),
        "inputEvents": len(inputs),
        "imageFrames": len(frames),
        "tagVocabulary": dict(tag_counts.most_common()),
    }
    (output_dir / "manifest.json").write_text(
        json.dumps(manifest, indent=2) + "\n", encoding="utf-8"
    )
    return manifest


def main() -> int:
    parser = argparse.ArgumentParser(
        description="Export Maelstrom capture into vision/state training JSONL."
    )
    parser.add_argument(
        "--capture-dir",
        required=True,
        help="Capture directory containing observations/frames.",
    )
    parser.add_argument(
        "--output-dir",
        required=True,
        help="Output directory for dataset.jsonl and manifest.json.",
    )
    parser.add_argument(
        "--game", default="wizard101", help="Game label, e.g. wizard101 or generic-rpg."
    )
    parser.add_argument(
        "--extract-video-frames",
        action="store_true",
        help="Decode frames from video/capture.mp4 when no PNG/JPG frames exist.",
    )
    args = parser.parse_args()
    manifest = export_capture(
        Path(args.capture_dir),
        Path(args.output_dir),
        game=args.game,
        extract_video_frames=args.extract_video_frames,
    )
    print(json.dumps(manifest, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
