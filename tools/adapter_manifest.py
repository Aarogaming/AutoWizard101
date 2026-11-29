#!/usr/bin/env python
"""adapter_manifest.py — Strict validator for game-neutral AdapterManifest + Skeleton schema v0.

Usage: python tools/adapter_manifest.py validate <manifest.json>
"""

from __future__ import annotations

import json
import math
import re
import sys
from pathlib import Path

MAX_MANIFEST_BYTES = 65536
_GAME_ID = re.compile(r"^[a-z0-9][a-z0-9_-]{0,63}$")
_ALLOWED_TOP_KEYS = {
    "schema_version",
    "game_id",
    "pack_revision",
    "inherits_skills",
    "provides_data",
    "requires_functions",
    "skeleton_slots",
}
_ALLOWED_SENSOR_KINDS = {
    "ocr_region",
    "bar_gauge",
    "template_match",
    "audio_cue",
    "adapter_hook",
}
_ALLOWED_STATUSES = {"Candidate", "Verified", "RolledBack"}


class ManifestError(ValueError):
    """Raised when an AdapterManifest violates schema v0 constraints."""


def validate_manifest(data: object) -> dict:
    if not isinstance(data, dict):
        raise ManifestError("manifest must be a JSON object")

    unknown = sorted(set(data.keys()) - _ALLOWED_TOP_KEYS)
    if unknown:
        raise ManifestError("unknown top-level key(s): " + ", ".join(unknown))

    if data.get("schema_version") != 1:
        raise ManifestError("schema_version must be 1")

    game_id = data.get("game_id")
    if not isinstance(game_id, str) or not _GAME_ID.fullmatch(game_id):
        raise ManifestError(
            "game_id must be lowercase alphanumeric, '-' or '_' (1..64 chars)"
        )

    pack_rev = data.get("pack_revision")
    if not isinstance(pack_rev, str) or not pack_rev.strip():
        raise ManifestError("pack_revision must be a non-empty string")

    skills = data.get("inherits_skills", [])
    if not isinstance(skills, list) or any(
        not isinstance(s, str) or not s.strip() for s in skills
    ):
        raise ManifestError("inherits_skills must be a list of non-empty strings")

    provides = data.get("provides_data", {})
    if not isinstance(provides, dict):
        raise ManifestError("provides_data must be an object")
    for key, sensor in provides.items():
        if not isinstance(key, str) or not key.strip() or not isinstance(sensor, dict):
            raise ManifestError(f"invalid provides_data entry for '{key}'")
        kind = sensor.get("kind")
        if kind not in _ALLOWED_SENSOR_KINDS:
            raise ManifestError(f"unsupported sensor kind '{kind}' for '{key}'")
        if kind == "template_match":
            conf = sensor.get("min_confidence")
            if (
                isinstance(conf, bool)
                or not isinstance(conf, (int, float))
                or not math.isfinite(conf)
                or conf <= 0.0
                or conf > 1.0
            ):
                raise ManifestError(f"invalid min_confidence for '{key}'")

    funcs = data.get("requires_functions", {})
    if not isinstance(funcs, dict):
        raise ManifestError("requires_functions must be an object")
    for intent, binding in funcs.items():
        if (
            not isinstance(intent, str)
            or not intent.strip()
            or not isinstance(binding, dict)
        ):
            raise ManifestError(f"invalid requires_functions entry '{intent}'")
        rev = binding.get("revision")
        if isinstance(rev, bool) or not isinstance(rev, int) or rev < 1:
            raise ManifestError(f"requires_functions '{intent}' revision must be >= 1")
        status = binding.get("status")
        if status not in _ALLOWED_STATUSES:
            raise ManifestError(
                f"requires_functions '{intent}' invalid status '{status}'"
            )

    slots = data.get("skeleton_slots", {})
    if not isinstance(slots, dict):
        raise ManifestError("skeleton_slots must be an object")
    for slot_name, slot in slots.items():
        if (
            not isinstance(slot_name, str)
            or not slot_name.strip()
            or not isinstance(slot, dict)
        ):
            raise ManifestError(f"invalid skeleton_slots entry '{slot_name}'")
        if not isinstance(slot.get("slot_kind"), str) or not slot["slot_kind"].strip():
            raise ManifestError(f"skeleton_slots '{slot_name}' missing slot_kind")
        if slot.get("status") not in _ALLOWED_STATUSES:
            raise ManifestError(f"skeleton_slots '{slot_name}' invalid status")

    return data


def load_manifest(path: Path) -> dict:
    if not path.is_file():
        raise ManifestError(f"manifest not found: {path}")
    if path.stat().st_size > MAX_MANIFEST_BYTES:
        raise ManifestError("manifest exceeds 64 KiB limit")
    try:
        parsed = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, UnicodeDecodeError, json.JSONDecodeError) as err:
        raise ManifestError(f"unreadable manifest: {err}") from None
    return validate_manifest(parsed)


def main() -> int:
    if len(sys.argv) < 3 or sys.argv[1] != "validate":
        print(
            "Usage: python tools/adapter_manifest.py validate <manifest.json>",
            file=sys.stderr,
        )
        return 2
    try:
        manifest = load_manifest(Path(sys.argv[2]))
    except ManifestError as err:
        print(f"ERROR: {err}", file=sys.stderr)
        return 2
    print(json.dumps({"ok": True, "game_id": manifest["game_id"]}, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
