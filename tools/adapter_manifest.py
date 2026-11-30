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
    "archetype",
    "engine_compat",
    "game_build_fingerprint",
    "default_reversibility",
    "keep_out_semantics",
    "inherits_skills",
    "provides_data",
    "requires_functions",
    "skeleton_slots",
}
_ALLOWED_ARCHETYPES = {
    "3d-action",
    "macro-ui",
    "turn-based",
    "desktop",
    "browser-portal",
}
_ALLOWED_REVERSIBILITY = {"Reversible", "Costly", "Irreversible"}
_ALLOWED_SENSOR_KINDS = {
    "ocr_region",
    "bar_gauge",
    "template_match",
    "audio_cue",
    "adapter_hook",
}
_ALLOWED_STATUSES = {"Unbound", "Provisional", "Candidate", "Verified", "RolledBack"}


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

    archetype = data.get("archetype")
    if archetype is not None and (
        not isinstance(archetype, str) or archetype not in _ALLOWED_ARCHETYPES
    ):
        raise ManifestError(f"unsupported archetype '{archetype}'")

    for opt_key in ("engine_compat", "game_build_fingerprint"):
        opt_val = data.get(opt_key)
        if opt_val is not None and (not isinstance(opt_val, str) or not opt_val.strip()):
            raise ManifestError(f"{opt_key} must be a non-empty string when present")

    default_rev = data.get("default_reversibility", "Reversible")
    if not isinstance(default_rev, str) or default_rev not in _ALLOWED_REVERSIBILITY:
        raise ManifestError(f"invalid default_reversibility '{default_rev}'")

    keep_outs = data.get("keep_out_semantics", [])
    if not isinstance(keep_outs, list) or any(
        not isinstance(k, str) or not k.strip() for k in keep_outs
    ):
        raise ManifestError("keep_out_semantics must be a list of non-empty strings")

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
        rev_tier = binding.get("reversibility", "Reversible")
        if not isinstance(rev_tier, str) or rev_tier not in _ALLOWED_REVERSIBILITY:
            raise ManifestError(
                f"requires_functions '{intent}' invalid reversibility '{rev_tier}'"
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
        slot_rev = slot.get("reversibility", "Reversible")
        if not isinstance(slot_rev, str) or slot_rev not in _ALLOWED_REVERSIBILITY:
            raise ManifestError(
                f"skeleton_slots '{slot_name}' invalid reversibility '{slot_rev}'"
            )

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


def _write_json(path: Path, data: dict) -> None:
    tmp = path.with_suffix(path.suffix + ".tmp")
    tmp.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")
    tmp.replace(path)


def pin_roi(game_dir: Path, roi_key: str, x: float, y: float, width: float, height: float) -> dict:
    if not all(math.isfinite(v) for v in (x, y, width, height)):
        raise ManifestError("ROI coordinates must be finite")
    if x < 0.0 or y < 0.0 or width <= 0.0 or height <= 0.0 or x + width > 1.001 or y + height > 1.001:
        raise ManifestError(f"ROI '{roi_key}' must be normalized within [0, 1]")
    calib_path = game_dir / "hud-calib.json"
    calib = json.loads(calib_path.read_text(encoding="utf-8")) if calib_path.is_file() else {"schemaVersion": 1, "gameId": game_dir.name}
    rect = {"x": round(x, 4), "y": round(y, 4), "width": round(width, 4), "height": round(height, 4)}
    if "." in roi_key:
        section, leaf = roi_key.split(".", 1)
        calib.setdefault(section, {})[leaf] = rect
    else:
        calib[roi_key] = rect
    _write_json(calib_path, calib)
    return calib


def pin_sensor(
    game_dir: Path,
    fact_id: str,
    kind: str,
    roi_key: str,
    *,
    orientation: str = "horizontal",
    min_confidence: float | None = None,
) -> dict:
    manifest_path = game_dir / "manifest.json"
    manifest = load_manifest(manifest_path)
    spec: dict[str, object] = {"kind": kind, "roi_key": roi_key}
    if kind == "bar_gauge":
        spec["orientation"] = orientation
    if min_confidence is not None:
        spec["min_confidence"] = min_confidence
    manifest.setdefault("provides_data", {})[fact_id] = spec
    validate_manifest(manifest)
    _write_json(manifest_path, manifest)
    return manifest


def pin_action(
    game_dir: Path,
    action: str,
    trigger_kind: str,
    trigger_value: int,
    *,
    status: str = "Candidate",
    provenance: str = "EmpiricalLiveObservation",
    cards: list[str] | None = None,
) -> dict:
    manifest_path = game_dir / "manifest.json"
    manifest = load_manifest(manifest_path)
    trigger = {"Key": trigger_value} if trigger_kind == "key" else {"MouseButton": trigger_value}
    deps = list(cards or [])
    if status == "Verified":
        prev_rev = int(manifest.get("requires_functions", {}).get(action, {}).get("revision", 0))
        manifest.setdefault("requires_functions", {})[action] = {
            "trigger": trigger,
            "revision": prev_rev + 1,
            "status": "Verified",
            "provenance": provenance,
            "dependent_cards": deps,
        }
        manifest.get("skeleton_slots", {}).pop(action, None)
    else:
        prev_rev = int(manifest.get("skeleton_slots", {}).get(action, {}).get("active_revision", 0))
        manifest.setdefault("skeleton_slots", {})[action] = {
            "slot_kind": "control_binding",
            "status": status,
            "active_revision": prev_rev + 1,
            "active_trigger": trigger,
            "provenance": provenance,
            "dependent_cards": deps,
        }
    validate_manifest(manifest)
    _write_json(manifest_path, manifest)
    return manifest


def main() -> int:
    if len(sys.argv) < 3:
        print(
            "Usage: python tools/adapter_manifest.py <validate|pin-roi|pin-sensor|pin-action> ...",
            file=sys.stderr,
        )
        return 2
    cmd = sys.argv[1]
    try:
        if cmd == "validate":
            manifest = load_manifest(Path(sys.argv[2]))
            print(json.dumps({"ok": True, "game_id": manifest["game_id"]}, indent=2))
            return 0
        if cmd == "pin-roi" and len(sys.argv) == 8:
            pin_roi(Path(sys.argv[2]), sys.argv[3], float(sys.argv[4]), float(sys.argv[5]), float(sys.argv[6]), float(sys.argv[7]))
            print(json.dumps({"ok": True, "pinned_roi": sys.argv[3]}))
            return 0
        if cmd == "pin-sensor" and len(sys.argv) >= 6:
            pin_sensor(Path(sys.argv[2]), sys.argv[3], sys.argv[4], sys.argv[5])
            print(json.dumps({"ok": True, "pinned_sensor": sys.argv[3]}))
            return 0
        if cmd == "pin-action" and len(sys.argv) >= 6:
            status = sys.argv[6] if len(sys.argv) >= 7 else "Candidate"
            pin_action(Path(sys.argv[2]), sys.argv[3], sys.argv[4], int(sys.argv[5]), status=status)
            print(json.dumps({"ok": True, "pinned_action": sys.argv[3]}))
            return 0
        print("ERROR: invalid arguments", file=sys.stderr)
        return 2
    except (ManifestError, ValueError, OSError) as err:
        print(f"ERROR: {err}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
