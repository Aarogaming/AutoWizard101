"""Convert reviewed combat frames and optional saved traces to offline sessions."""

from __future__ import annotations

import argparse
import hashlib
import json
from datetime import datetime
from pathlib import Path

from game_session import read_session


def read(path):
    return json.loads(path.read_text(encoding="utf-8-sig"))


def sha256(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def within(root, name):
    relative = Path(name)
    if relative.anchor:
        raise ValueError(f"Invalid evidence path: {name}")
    resolved = (root / relative).resolve()
    if not resolved.is_relative_to(root.resolve()) or resolved == root.resolve():
        raise ValueError(f"Invalid evidence path: {name}")
    return resolved


def utc_ticks(stamp):
    # The anchor comes from DateTime.UtcNow, which retains a seventh decimal.
    whole, fraction = stamp.removesuffix("Z").split(".")
    instant = datetime.fromisoformat(whole)
    seconds = (
        (instant.toordinal() - 1) * 86400
        + instant.hour * 3600
        + instant.minute * 60
        + instant.second
    )
    return seconds * 10_000_000 + int(fraction.ljust(7, "0"))


def backend_at(samples, at_ms, kind):
    nearby = [
        (ms, line, record, path)
        for ms, line, record, path in samples
        if record["kind"] == kind and abs(ms - at_ms) <= 750
    ]
    if not nearby:
        return None
    ms, line, record, path = min(nearby, key=lambda item: abs(item[0] - at_ms))
    combat = record.get("combatContext") or {}
    fields = combat.get("fieldCandidates") or {}
    states = record.get("states") or {}
    return {
        "trace": path,
        "line": line,
        "sample_ms": round(ms, 3),
        "offset_ms": round(ms - at_ms, 3),
        "facts": {
            "prompt": record.get("interactionTitle"),
            "loading": record.get("loading"),
            "dialogue": states.get("dialogue"),
            "hand_visible": combat.get("handVisible"),
            "planning_visible": combat.get("planningVisible"),
            "candidate_names": [
                card["templateName"]
                for card in fields.get("cards", [])
                if card.get("templateName")
            ],
            "selected_card": fields.get("selectedCard"),
            "duel_phase": fields.get("phase"),
            # This observer does not export an independently verified winner.
            "victory": None,
        },
    }


def observer_coverage(samples):
    windows = {}
    for ms, _, record, trace in samples:
        if record["kind"] != "tree":
            continue
        window = windows.setdefault(
            trace, {"trace": trace, "first_ms": ms, "last_ms": ms, "trees": 0}
        )
        window["first_ms"] = min(window["first_ms"], ms)
        window["last_ms"] = max(window["last_ms"], ms)
        window["trees"] += 1
    return sorted(windows.values(), key=lambda window: window["first_ms"])


def encounter_sample(samples, windows, at_ms, kind):
    # A frame that falls between observer windows gets no borrowed combat
    # state. A near sample is useful only inside its actual recorded window.
    traces = {
        window["trace"]
        for window in windows
        if window["first_ms"] <= at_ms <= window["last_ms"]
    }
    return backend_at([item for item in samples if item[3] in traces], at_ms, kind)


def build_clip(clip, source_root, output_root):
    if Path(clip["id"]).name != clip["id"] or clip["id"] in {"", ".", ".."}:
        raise ValueError("Clip ID must be one directory name")
    source_kind = clip.get("source_kind", "paired")
    if source_kind not in {"paired", "paired-encounter", "screen-only"}:
        raise ValueError(f"Unknown combat replay source kind: {source_kind}")
    screen_only = source_kind == "screen-only"
    full_encounter = source_kind == "paired-encounter"
    if screen_only:
        if set(clip) - {"id", "source_kind", "video", "timestamps", "frames"}:
            raise ValueError(
                "Screen-only clips cannot include backend or input evidence"
            )
        source = source_root
        timing_file = clip["timestamps"]
        video_file = clip["video"]
    else:
        source = within(source_root, clip["id"])
        timing_file = "video/source-timestamps.json"
        video_file = "video/capture.mp4"

    timing = read(within(source, timing_file))
    if not timing["decoded"]:
        raise ValueError(f'{clip["id"]}: no decoded video frames')
    media = {timing_file, video_file}
    samples = []
    if not screen_only:
        origin = timing["submitted"][0]
        if full_encounter:
            clock_file = "recording-ready.json"
            receipt_file = "encounter.json"
            receipt = read(within(source, receipt_file))
            if (
                receipt.get("videoComplete") is not True
                or receipt.get("inputSent") is not False
                or clip.get("receipt")
            ):
                raise ValueError(
                    "expected finalized observation-only encounter evidence"
                )
            media.add(receipt_file)
            clock = read(within(source, clock_file))["frame"]
            anchor_ticks = utc_ticks(clock["Utc"])
            anchor_offset = 0
        else:
            clock_file = "clock-anchor.json"
            clock = read(within(source, clock_file))
            anchor_ticks = utc_ticks(clock["utcAtStamp"])
            anchor_offset = clock["stampMs"] - origin
        media.update([clock_file, *clip["traces"]])
        for trace in clip["traces"]:
            for line, raw in enumerate(
                within(source, trace).read_text(encoding="utf-8-sig").splitlines(), 1
            ):
                record = json.loads(raw)
                if record["kind"] in {"tree", "loading"} and record.get(
                    "complete", True
                ):
                    ms = (record["observedUtcTicks"] - anchor_ticks) / 10_000
                    samples.append((ms + anchor_offset, line, record, trace))
    coverage = observer_coverage(samples) if full_encounter else []

    rows = []
    for label in clip["frames"]:
        if screen_only and set(label) - {"ms", "cue", "note", "file"}:
            raise ValueError(
                "Screen-only frames cannot include backend or input evidence"
            )
        ms = label["ms"]
        if not 0 <= ms <= timing["decoded"][-1]:
            raise ValueError(f'{clip["id"]}: frame {ms} is outside the recorded video')
        frame = label.get("file", f"replay-{ms}.jpg")
        media.add(frame)
        payload = {
            "reviewed_cue": label["cue"],
            "screen": {"source": frame, "review": "manual", "note": label["note"]},
        }
        if not screen_only:
            backend = (
                encounter_sample(samples, coverage, ms, label["sample"])
                if full_encounter
                else backend_at(samples, ms, label["sample"])
            )
            expected = label.get("expect", {})
            names = label.get("expect_candidates", ())
            if (expected or names) and (
                backend is None
                or any(backend["facts"][k] != v for k, v in expected.items())
                or not set(names).issubset(backend["facts"]["candidate_names"])
            ):
                raise ValueError(
                    f'{clip["id"]} {ms} ms: recorded backend differs from review'
                )
            payload["backend"] = backend
        rows.append((ms, "observation", payload))

    if receipt_file := clip.get("receipt"):
        media.add(receipt_file)
        receipt = read(within(source, receipt_file))
        dispatch = receipt["dispatch"]
        dispatch_ms = round(dispatch["TimeMs"] - origin, 3)
        if not 0 <= dispatch_ms <= timing["decoded"][-1]:
            raise ValueError(f'{clip["id"]}: dispatch is outside the recorded video')
        rows.append(
            (
                dispatch_ms,
                "marker",
                {
                    "recorded_dispatch": dispatch,
                    "observed_prompt": receipt["observedPrompt"],
                    "source": receipt_file,
                },
            )
        )

    destination = within(output_root, clip["id"])
    manifest = {
        "schema_version": 1,
        "session_id": clip["id"],
        "clock_origin": "clip video start, milliseconds",
        "events_file": "events.jsonl",
        "source": {
            "clip": clip["id"],
            "same_clock_as_other_clips": False,
            "decoded_frames": len(timing["decoded"]),
            "queue_rejections": timing["queue_rejected"],
            "sha256": {name: sha256(within(source, name)) for name in sorted(media)},
        },
    }
    if screen_only:
        manifest["source"].update(kind="screen-only", path_scope="captures-root")
    if full_encounter:
        manifest["source"].update(
            kind="paired-encounter",
            observer_windows=coverage,
            capture_stop=receipt["stopReason"],
            terminal_reviewed=any(
                label["cue"].casefold() in {"victory", "defeat"}
                for label in clip["frames"]
            ),
        )
    destination.mkdir(parents=True, exist_ok=False)
    manifest_file = destination / "session.json"
    manifest_file.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    with (destination / manifest["events_file"]).open("w", encoding="utf-8") as events:
        for seq, (ms, kind, payload) in enumerate(sorted(rows, key=lambda row: row[0])):
            entry = {
                "event_id": f'{clip["id"]}-{seq}',
                "sequence": seq,
                "kind": kind,
                "time_ms": ms,
                "payload": payload,
            }
            events.write(json.dumps(entry) + "\n")
    _, validated = read_session(manifest_file)
    return manifest_file, sum(1 for _ in validated)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "review", type=Path, help="Reviewed frame and optional trace references"
    )
    parser.add_argument("captures", type=Path, help="Directory containing saved clips")
    parser.add_argument("output", type=Path, help="Directory for new replay sessions")
    args = parser.parse_args()
    for clip in read(args.review)["clips"]:
        manifest, count = build_clip(clip, args.captures, args.output)
        print(f"{manifest}: {count} validated replay events")


if __name__ == "__main__":
    main()
