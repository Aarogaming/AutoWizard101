#!/usr/bin/env python
"""skeleton_autofill.py — offline demo-to-skeleton Candidate generator (Stage R0 Parity Oracle).

DEPRECATION NOTICE (docs/LEGACY_SURFACE_RETIREMENT_PLAN.md):
    This Python tool is retained strictly as an offline parity oracle at Stage R0.
    The canonical implementation is pure Rust (`crates/maelstrom-core/src/skeleton_autofill.rs`,
    exposed via `maelstrom-runner --autofill-skeleton`, pipe `autofill-skeleton`, and MCP
    `autofill_skeleton`).

Reads a synchronized demonstration trace plus an optional compiled knowledge
snapshot and emits a *candidate patch* JSON. It never edits games/*/manifest.json,
never dispatches input, and never promotes anything to Verified.

Usage:
    python tools/skeleton_autofill.py --trace demo.json --output patch.json
    python tools/skeleton_autofill.py --trace demo.json --knowledge index.json --output patch.json
"""

from __future__ import annotations

import argparse
import hashlib
import json
import sys
from pathlib import Path
from typing import Any

SCHEMA_VERSION = 1
TOOL_VERSION = 1
ALLOWED_EVENT_TYPES = {
    "keyDown",
    "keyUp",
    "mouseClick",
    "mouseDown",
    "mouseUp",
}
ALLOWED_SENSOR_KINDS = {
    "ocr_region",
    "bar_gauge",
    "template_match",
    "audio_cue",
    "adapter_hook",
}
MOUSE_TOKENS = {1: "MOUSE_LEFT", 2: "MOUSE_RIGHT", 3: "MOUSE_MIDDLE"}


class AutofillError(ValueError):
    """Raised when a trace or knowledge snapshot violates the offline schema."""


def load_json(path: Path, label: str) -> dict:
    if not path.is_file():
        raise AutofillError(f"{label} not found: {path}")
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, UnicodeDecodeError, json.JSONDecodeError) as err:
        raise AutofillError(f"unreadable {label}: {err}") from None
    if not isinstance(data, dict):
        raise AutofillError(f"{label} must be a JSON object")
    return data


def _require_text(value: object, label: str) -> str:
    if not isinstance(value, str) or not value.strip():
        raise AutofillError(f"{label} must be a non-empty string")
    return value.strip()


def _event_token(event: dict) -> str:
    if "token" in event:
        return _require_text(event["token"], "event.token")
    raise AutofillError("event.token is required")


def _mouse_token(event: dict) -> str:
    if "token" in event:
        return _require_text(event["token"], "event.token")
    button = event.get("button")
    if isinstance(button, int) and not isinstance(button, bool):
        return MOUSE_TOKENS.get(button, f"MOUSE_{button}")
    raise AutofillError("mouse event needs token or integer button")


def _position(observation: dict) -> tuple[float, float] | None:
    pose = observation.get("pose")
    if not isinstance(pose, dict):
        return None
    x, y = pose.get("x"), pose.get("y")
    if (
        isinstance(x, (int, float))
        and not isinstance(x, bool)
        and isinstance(y, (int, float))
        and not isinstance(y, bool)
    ):
        return float(x), float(y)
    return None


def _prompt(observation: dict) -> str:
    text = observation.get("promptText", "")
    return text.strip() if isinstance(text, str) else ""


def _add_binding(
    bindings: dict[tuple[str, str, str], dict],
    action: str,
    input_kind: str,
    token: str,
    note: str,
    deck: str | None,
) -> None:
    key = (action, input_kind, token)
    entry = bindings.setdefault(
        key,
        {
            "semanticAction": action,
            "inputKind": input_kind,
            "inputToken": token,
            "status": "Candidate",
            "revision": 1,
            "provenance": "EmpiricalDemo",
            "occurrences": 0,
            "evidenceNotes": [],
            "dependentCards": [],
        },
    )
    entry["occurrences"] += 1
    if note not in entry["evidenceNotes"]:
        entry["evidenceNotes"].append(note)
    if deck and deck not in entry["dependentCards"]:
        entry["dependentCards"].append(deck)


def discover_bindings(
    samples: list[dict],
) -> tuple[list[dict], list[tuple[str, str]]]:
    """Discover Candidate control bindings and ordered (action, deck) pairs."""
    bindings: dict[tuple[str, str, str], dict] = {}
    ordered: list[tuple[str, str]] = []
    active_key: tuple[str, dict] | None = None

    for index, sample in enumerate(samples):
        event = sample.get("event")
        observation = sample.get("observation")
        if not isinstance(event, dict) or not isinstance(observation, dict):
            raise AutofillError(f"sample[{index}] needs event and observation objects")
        event_type = _require_text(event.get("type"), f"sample[{index}].event.type")
        if event_type not in ALLOWED_EVENT_TYPES:
            raise AutofillError(f"unsupported event type '{event_type}'")
        deck = sample.get("deckId")
        deck = deck.strip() if isinstance(deck, str) and deck.strip() else None
        intent = event.get("intent")
        intent = intent.strip() if isinstance(intent, str) and intent.strip() else None

        if event_type == "keyDown":
            token = _event_token(event)
            if intent:
                _add_binding(bindings, intent, "key", token, "labelled-demo", deck)
                ordered.append((intent, deck or ""))
            active_key = (token, observation)
            continue

        if event_type == "keyUp":
            token = _event_token(event)
            if active_key is not None and active_key[0] == token:
                start_pos = _position(active_key[1])
                end_pos = _position(observation)
                moved = (
                    start_pos is not None
                    and end_pos is not None
                    and (end_pos[0] - start_pos[0]) ** 2
                    + (end_pos[1] - start_pos[1]) ** 2
                    > 1.0
                )
                appeared = bool(_prompt(observation)) and not bool(
                    _prompt(active_key[1])
                )
                if intent:
                    _add_binding(bindings, intent, "key", token, "labelled-demo", deck)
                    ordered.append((intent, deck or ""))
                elif moved:
                    _add_binding(
                        bindings,
                        "MoveForward",
                        "key",
                        token,
                        "pose-delta-after-hold",
                        deck,
                    )
                    ordered.append(("MoveForward", deck or ""))
                elif appeared:
                    _add_binding(
                        bindings,
                        "MoveForward",
                        "key",
                        token,
                        "prompt-appeared-after-hold",
                        deck,
                    )
                    ordered.append(("MoveForward", deck or ""))
                active_key = None
            continue

        if event_type in ("mouseClick", "mouseDown"):
            token = _mouse_token(event)
            prompt = _prompt(observation)
            if intent:
                _add_binding(bindings, intent, "mouse", token, "labelled-demo", deck)
                ordered.append((intent, deck or ""))
            elif prompt:
                _add_binding(
                    bindings,
                    "Interact",
                    "mouse",
                    token,
                    "click-on-visible-prompt",
                    deck,
                )
                ordered.append(("Interact", deck or ""))

    result = []
    for key in sorted(bindings):
        entry = bindings[key]
        entry["evidenceNotes"] = sorted(entry["evidenceNotes"])
        entry["dependentCards"] = sorted(entry["dependentCards"])
        result.append(entry)
    return result, ordered


def discover_sensors(samples: list[dict]) -> list[dict]:
    sensors: dict[str, dict] = {}
    for index, sample in enumerate(samples):
        observation = sample.get("observation")
        if not isinstance(observation, dict):
            raise AutofillError(f"sample[{index}] needs an observation object")
        specs = observation.get("sensors", [])
        if not isinstance(specs, list):
            raise AutofillError(f"sample[{index}].observation.sensors must be a list")
        for spec in specs:
            if not isinstance(spec, dict):
                raise AutofillError(f"sample[{index}] sensor spec must be an object")
            fact_id = _require_text(spec.get("factId"), "sensor.factId")
            roi_key = _require_text(spec.get("roiKey"), "sensor.roiKey")
            kind = _require_text(spec.get("kind"), "sensor.kind")
            if kind not in ALLOWED_SENSOR_KINDS:
                raise AutofillError(f"unsupported sensor kind '{kind}'")
            orientation = spec.get("orientation", "horizontal")
            if not isinstance(orientation, str) or not orientation:
                raise AutofillError("sensor.orientation must be a non-empty string")
            min_confidence = spec.get("minConfidence")
            if min_confidence is not None and (
                isinstance(min_confidence, bool)
                or not isinstance(min_confidence, (int, float))
                or not 0.0 < float(min_confidence) <= 1.0
            ):
                raise AutofillError("sensor.minConfidence must be in (0, 1]")
            entry = {
                "factId": fact_id,
                "kind": kind,
                "roiKey": roi_key,
                "orientation": orientation if kind == "bar_gauge" else "",
                "status": "Candidate",
                "provenance": "EmpiricalDemo",
            }
            if min_confidence is not None:
                entry["minConfidence"] = round(float(min_confidence), 4)
            sensors[fact_id] = entry
    return [sensors[key] for key in sorted(sensors)]


def discover_decks(
    ordered: list[tuple[str, str]], min_occurrences: int = 2
) -> list[dict]:
    sequences: dict[tuple[str, ...], int] = {}
    current: list[str] = []
    current_deck = ""

    def flush() -> None:
        if len(current) >= 2:
            key = tuple(current)
            sequences[key] = sequences.get(key, 0) + 1
        current.clear()

    for action, deck in ordered:
        if not action:
            continue
        if deck != current_deck and current:
            flush()
        current_deck = deck
        if current and current[-1] == action:
            continue
        current.append(action)
    flush()

    decks = []
    for actions in sorted(sequences):
        count = sequences[actions]
        if count < min_occurrences:
            continue
        digest = hashlib.sha1("|".join(actions).encode("utf-8")).hexdigest()[:8]
        decks.append(
            {
                "deckId": f"deck.auto.{digest}",
                "title": "Learned sequence: " + " -> ".join(actions),
                "status": "Candidate",
                "provenance": "EmpiricalDemo",
                "occurrences": count,
                "entries": [
                    {
                        "entryId": f"{digest}.{i}",
                        "label": action,
                        "leafActionId": action,
                        "costUnits": 2 if action == "MoveForward" else 1,
                    }
                    for i, action in enumerate(actions, start=1)
                ],
            }
        )
    return decks


def bind_knowledge(snapshot: dict, observed_entities: list[str]) -> dict:
    """Build O(1) lookups from a compiled snapshot for observed entities only."""
    entities = snapshot.get("entities", [])
    relationships = snapshot.get("relationships", [])
    if not isinstance(entities, list) or not isinstance(relationships, list):
        raise AutofillError("knowledge snapshot needs entity and relationship lists")
    by_name: dict[str, dict] = {}
    outgoing: dict[str, list[dict]] = {}
    for entity in entities:
        if not isinstance(entity, dict):
            raise AutofillError("knowledge entity must be an object")
        name = _require_text(entity.get("displayName"), "entity.displayName")
        by_name[name.strip().lower()] = entity
        eid = _require_text(entity.get("entityId"), "entity.entityId")
        outgoing.setdefault(eid, [])
    for rel in relationships:
        if not isinstance(rel, dict):
            raise AutofillError("knowledge relationship must be an object")
        subject = _require_text(
            rel.get("subjectEntityId"), "relationship.subjectEntityId"
        )
        if subject in outgoing:
            outgoing[subject].append(rel)

    bound: list[dict] = []
    unbound: list[dict] = []
    for name in sorted(set(observed_entities)):
        entity = by_name.get(name.strip().lower())
        if entity is None:
            unbound.append({"entity": name, "reason": "unknown-entity"})
            continue
        rels = sorted(
            outgoing.get(entity["entityId"], []),
            key=lambda r: (str(r.get("typeId", "")), str(r.get("objectEntityId", ""))),
        )
        bound.append(
            {
                "entityId": entity["entityId"],
                "displayName": entity["displayName"],
                "relationships": rels,
            }
        )
    return {"entities": bound, "unbound": unbound}


def build_patch(
    trace: dict, knowledge: dict | None = None, min_occurrences: int = 2
) -> dict:
    if trace.get("schemaVersion") != SCHEMA_VERSION:
        raise AutofillError(f"trace schemaVersion must be {SCHEMA_VERSION}")
    game_id = _require_text(trace.get("gameId"), "trace.gameId")
    pack_revision = _require_text(trace.get("packRevision"), "trace.packRevision")
    samples = trace.get("samples", [])
    if not isinstance(samples, list) or not samples:
        raise AutofillError("trace.samples must be a non-empty list")

    bindings, ordered = discover_bindings(samples)
    sensors = discover_sensors(samples)
    decks = discover_decks(ordered, min_occurrences)
    observed: list[str] = []
    for sample in samples:
        observation = sample.get("observation") if isinstance(sample, dict) else None
        if isinstance(observation, dict):
            names = observation.get("entities", [])
            if isinstance(names, list):
                observed.extend(n for n in names if isinstance(n, str) and n.strip())

    canonical = json.dumps(trace, sort_keys=True, separators=(",", ":"))
    source_hash = hashlib.sha256(canonical.encode("utf-8")).hexdigest()[:16]
    return {
        "schemaVersion": SCHEMA_VERSION,
        "tool": "skeleton_autofill",
        "toolVersion": TOOL_VERSION,
        "gameId": game_id,
        "packRevision": pack_revision,
        "session": trace.get("session", ""),
        "sourceTraceSha256Prefix": source_hash,
        "candidates": {
            "bindings": bindings,
            "sensors": sensors,
            "decks": decks,
        },
        "knowledge": (
            bind_knowledge(knowledge, observed)
            if knowledge is not None
            else {"entities": [], "unbound": []}
        ),
        "limits": [
            "all entries are Candidate",
            "source manifest and calibration files are never modified",
            "offline replay verification is required before promotion",
        ],
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--trace", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--knowledge", type=Path)
    parser.add_argument("--min-occurrences", type=int, default=2)
    args = parser.parse_args(argv)
    if args.min_occurrences < 1:
        print("ERROR: --min-occurrences must be >= 1", file=sys.stderr)
        return 2
    try:
        trace = load_json(args.trace, "trace")
        knowledge = (
            load_json(args.knowledge, "knowledge snapshot") if args.knowledge else None
        )
        patch = build_patch(trace, knowledge, args.min_occurrences)
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_text(
            json.dumps(patch, indent=2, sort_keys=True) + "\n", encoding="utf-8"
        )
    except (AutofillError, OSError) as err:
        print(f"ERROR: {err}", file=sys.stderr)
        return 2
    print(
        json.dumps(
            {
                "ok": True,
                "gameId": patch["gameId"],
                "bindings": len(patch["candidates"]["bindings"]),
                "sensors": len(patch["candidates"]["sensors"]),
                "decks": len(patch["candidates"]["decks"]),
                "knowledgeEntities": len(patch["knowledge"]["entities"]),
                "unboundEntities": len(patch["knowledge"]["unbound"]),
            },
            sort_keys=True,
        )
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
