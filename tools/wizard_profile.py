#!/usr/bin/env python
"""wizard_profile.py — G: validate + create a WizardProfile (offline, read-only-ish).

Mirrors ProjectMaelstrom WizardProfileStore.Validate bounds + the 7 schools from
W101CharacterOperation.SchoolTitles. Usage: python tools/wizard_profile.py validate|create.
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
# WizardProfile.Validate bounds (ProjectMaelstrom/Utilities/WizardProfileStore.cs).
SCHOOLS = {"fire", "ice", "storm", "life", "myth", "death", "balance"}  # 7 schools


def validate(profile: dict) -> str | None:
    """Return an error string, or None when the profile is valid."""
    if not isinstance(profile, dict):
        return "profile must be a JSON object"
    if (
        type(profile.get("SchemaVersion")) is not int
        or profile.get("SchemaVersion") != 1
    ):
        return "SchemaVersion must be 1"
    if not isinstance(profile.get("Id"), str) or not re.fullmatch(
        r"[0-9a-f]{32}", profile.get("Id", "")
    ):
        return "Id must be a 32-hex GUID"
    name = profile.get("Name")
    if not isinstance(name, str) or not 1 <= len(name.strip()) <= 100:
        return "Name must be 1-100 chars"
    school = profile.get("School")
    if (
        not isinstance(school, str)
        or not 1 <= len(school.strip()) <= 30
        or school.strip().lower() not in SCHOOLS
    ):
        return f"School must be one of {sorted(SCHOOLS)}"
    level = profile.get("LastKnownLevel")
    if type(level) is not int or not 1 <= level <= 1000:
        return "LastKnownLevel must be an integer 1-1000"
    if "Houses" in profile and (
        not isinstance(profile["Houses"], list) or len(profile["Houses"]) > 50
    ):
        return "Houses must be an array of at most 50"
    return None


def main() -> int:
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="command", required=True)
    v = sub.add_parser("validate")
    v.add_argument("profile", type=Path)
    c = sub.add_parser("create")
    c.add_argument("name")
    c.add_argument("school")
    c.add_argument("level", type=int)
    c.add_argument("--id", help="32-hex GUID id; omitted to generate one")
    c.add_argument("--verified-character-id")
    c.add_argument(
        "--out",
        type=Path,
        default=None,
        help="write profile JSON here instead of stdout",
    )
    args = ap.parse_args()
    if args.command == "validate":
        profile = json.loads(args.profile.read_text(encoding="utf-8"))
        error = validate(profile)
        print(
            json.dumps({"valid": error is None, **({"error": error} if error else {})})
        )
        return 0 if error is None else 1
    import uuid

    profile = {
        "SchemaVersion": 1,
        "Id": args.id or uuid.uuid4().hex,
        "Name": args.name.strip(),
        "School": args.school.strip(),
        "LastKnownLevel": args.level,
    }
    if args.verified_character_id:
        profile["VerifiedCharacterId"] = args.verified_character_id
    if (
        args.id
        and len(args.id) != 32
        or (args.id and not re.fullmatch(r"[0-9a-f]{32}", args.id))
    ):
        print("ERROR: --id must be a 32-hex GUID", file=sys.stderr)
        return 2
    error = validate(profile)
    if error:
        print("ERROR: " + error, file=sys.stderr)
        return 2
    text = json.dumps(profile, indent=2) + "\n"
    if args.out:
        args.out.write_text(text, encoding="utf-8")
        print(str(args.out))
    else:
        print(text)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
