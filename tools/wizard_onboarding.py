#!/usr/bin/env python
"""wizard_onboarding.py — auto-populate a WizardProfile from reviewed backend data.

Inputs (files or live probe):
  --identity <json>  w101_identity.read_identity() result (status observed, characterKey)
  --stats <json>     optional backend stats: {"school": "Fire", "level": 7}
If stats are unavailable the profile cannot be completed (school/level are required); the
tool reports what is missing instead of inventing values.
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from wizard_profile import validate  # noqa: E402

SCHOOLS = {"fire", "ice", "storm", "life", "myth", "death", "balance"}


def populate(identity, stats=None):
    """Return {ok, profile|reason}: fill the profile only from observed backend data."""
    if not isinstance(identity, dict) or identity.get("status") != "observed":
        return {"ok": False, "reason": "identity-not-observed"}
    key = identity.get("characterKey")
    if not isinstance(key, str) or not re.fullmatch(r"[0-9a-f]{64}", key):
        return {"ok": False, "reason": "characterKey-unqualified"}
    if not isinstance(stats, dict):
        return {"ok": False, "reason": "backend-stats-unavailable"}
    school = stats.get("school")
    level = stats.get("level")
    if not isinstance(school, str) or school.strip().lower() not in SCHOOLS:
        return {"ok": False, "reason": "backend-school-unqualified"}
    if type(level) is not int or not 1 <= level <= 1000:
        return {"ok": False, "reason": "backend-level-unqualified"}
    profile = {
        "SchemaVersion": 1,
        "Id": key[:32],
        "Name": "character:" + key[:12],
        "School": school.strip(),
        "LastKnownLevel": level,
        "VerifiedCharacterId": key,
    }
    error = validate(profile)
    if error:
        return {"ok": False, "reason": "profile-invalid: " + error}
    return {"ok": True, "profile": profile, "source": "reviewed-identity+backend-stats"}


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--identity", required=True, type=Path)
    ap.add_argument("--stats", type=Path, default=None)
    ap.add_argument("--out", type=Path, default=None)
    ap.add_argument(
        "--registry",
        type=Path,
        default=None,
        help="ingest the profile into a backend registry",
    )
    args = ap.parse_args()
    try:
        identity = json.loads(args.identity.read_text(encoding="utf-8"))
        stats = (
            json.loads(args.stats.read_text(encoding="utf-8")) if args.stats else None
        )
    except (OSError, ValueError) as error:
        print("ERROR: " + str(error), file=sys.stderr)
        return 2
    result = populate(identity, stats)
    text = json.dumps(result, indent=2, ensure_ascii=False) + "\n"
    if args.out and result["ok"]:
        args.out.write_text(
            json.dumps(result["profile"], indent=2) + "\n", encoding="utf-8"
        )
        print("profile written: " + str(args.out))
    if args.registry and result["ok"]:
        from backend_registry import Registry

        registry = (
            Registry.load(args.registry)
            if args.registry.is_file()
            else Registry("w101")
        )
        build = identity.get("buildSha256") or "unknown-build"
        events = registry.ingest(
            {
                "wizard.profile": {
                    "value": result["profile"],
                    "qualification": "observed",
                    "buildSha256": build,
                }
            },
            "wizard_onboarding",
            build,
        )
        registry.save(args.registry)
        result["registry"] = str(args.registry)
        result["events"] = events
    if "registry" in result:
        print(json.dumps(result, indent=2, ensure_ascii=False))
    else:
        print(text)
    return 0 if result["ok"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
