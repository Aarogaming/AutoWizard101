#!/usr/bin/env python
"""M4: join an engine decision with a reader observation (offline, read-only).

The reader (tools/w101_combat_reader.py, SHA-pinned into the live battle path) is the
independent witness: it reads source-layout candidates from the client. This tool reports
whether a decision from either combat engine is supported by what the client actually shows.

Inputs:
  --observation <json>  read_combat_fields() output -> {cards:[{controlIndex,...}]}
  --decision <json>     Rust  {"slot_index":0, "spell_name":"Firecat"}
                        C#    {"PrimaryCard":{"Name":"Firecat","HandIndex":0}}

Exit: 0 all checks pass, 1 a check fails, 2 bad input.
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path


def normalize_decision(raw):
    """Accept the Rust CombatDecision::PlayCard shape or the C# SimulationTurnResult shape."""
    if not isinstance(raw, dict):
        raise ValueError("decision must be a JSON object")
    if "slot_index" in raw:
        slot, name = raw.get("slot_index"), raw.get("spell_name")
    elif "PrimaryCard" in raw:
        card = raw.get("PrimaryCard") or {}
        slot, name = card.get("HandIndex"), card.get("Name")
    else:
        raise ValueError("decision needs slot_index/spell_name or PrimaryCard")
    if type(slot) is not int or slot < 0:
        raise ValueError("decision slot must be a non-negative integer")
    if not isinstance(name, str) or not name.strip():
        raise ValueError("decision spell name is missing")
    return {"slot": slot, "name": name.strip()}


def _norm(text):
    return re.sub(r"[^a-z0-9]+", "", text.casefold())


def verify(observation, decision):
    """Run the join checks; returns a verdict dict (never raises on content)."""
    checks = []

    def check(name, ok, detail):
        checks.append({"check": name, "ok": bool(ok), "detail": detail})

    if not isinstance(observation, dict):
        return {
            "ok": False,
            "checks": [
                {
                    "check": "observation_object",
                    "ok": False,
                    "detail": "observation must be a JSON object",
                }
            ],
        }
    cards = observation.get("cards")
    check(
        "observation_has_cards",
        isinstance(cards, list) and len(cards) > 0,
        "cards=%d" % (len(cards) if isinstance(cards, list) else -1),
    )
    check(
        "qualification_present",
        bool(observation.get("qualification")),
        str(observation.get("qualification")),
    )

    slot, name = decision["slot"], decision["name"]
    by_index = (
        {c.get("controlIndex"): c for c in cards} if isinstance(cards, list) else {}
    )
    chosen = by_index.get(slot)
    check(
        "slot_observed",
        chosen is not None,
        "slot %d %s"
        % (slot, "observed" if chosen is not None else "not in observed hand"),
    )

    if chosen is None:
        check("name_match", False, "no card at slot %d" % slot)
        check("castable", False, "no card at slot %d" % slot)
    else:
        observed_name = str(chosen.get("templateName") or "")
        check(
            "name_match",
            _norm(observed_name) == _norm(name),
            "decision=%s observed=%s" % (name, observed_name or "(empty)"),
        )
        castable = chosen.get("castableCandidate")
        check("castable", castable is True, "castableCandidate=%r" % (castable,))

    return {
        "ok": all(c["ok"] for c in checks),
        "checks": checks,
        "decision": {"slot": slot, "name": name},
    }


def main(argv=None):
    ap = argparse.ArgumentParser(
        description="Join an engine decision with a reader observation."
    )
    ap.add_argument("--observation", required=True, type=Path)
    ap.add_argument("--decision", required=True, type=Path)
    args = ap.parse_args(argv)
    try:
        observation = json.loads(args.observation.read_text(encoding="utf-8"))
        decision = normalize_decision(
            json.loads(args.decision.read_text(encoding="utf-8"))
        )
    except (OSError, ValueError) as error:
        print("ERROR: %s" % error, file=sys.stderr)
        return 2
    verdict = verify(observation, decision)
    print(json.dumps(verdict, indent=2, ensure_ascii=False))
    return 0 if verdict["ok"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
