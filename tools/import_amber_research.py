#!/usr/bin/env python
"""Import candidate Amber-farming research into a fresh offline knowledge bundle.

Community statements are recorded with uncertainty tentative/disputed and realm='unknown'.
Nothing here verifies a drop rate, grants authority or automates gameplay. SQL values are
parameters only; the reviewed schema is trusted code.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import sqlite3
import sys
from datetime import datetime
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SCHEMA = ROOT / "research/game_knowledge_schema.sql"
GAME = "maelstrom.game.wizard101"
DOMAIN = "amber-farming-candidate"
MAX_INPUT_BYTES = 512 * 1024


def import_research(input_path: Path, output_path: Path) -> dict:
    if output_path.exists():
        raise ValueError("Refusing to overwrite an existing knowledge bundle.")
    raw = input_path.read_bytes()
    if len(raw) > MAX_INPUT_BYTES:
        raise ValueError("Research input exceeds its budget.")
    data = json.loads(raw.decode("utf-8"))
    if data.get("schemaVersion") != 1 or not isinstance(data.get("methods"), list):
        raise ValueError("Unsupported research document.")

    connection = sqlite3.connect(str(output_path))
    try:
        connection.executescript(SCHEMA.read_text(encoding="utf-8"))
        connection.execute(
            "INSERT INTO games(game_id,title,identity_note) VALUES (?,?,?)",
            (GAME, "Wizard101", "Candidate research bundle; not verified"),
        )
        connection.execute(
            "INSERT INTO domains(game_id,domain_id,title) VALUES (?,?,?)",
            (GAME, DOMAIN, "Amber farming candidate methods"),
        )
        source_id = "maelstrom.source.amber-community-20261125"
        digest = hashlib.sha256(raw).hexdigest()
        retrieved = data["source"]["retrievedOn"]
        connection.execute(
            "INSERT INTO sources(source_id,kind,locator,identity_note) VALUES (?,?,?,?)",
            (
                source_id,
                "community",
                data["source"]["locator"],
                data["source"]["additionalLocator"],
            ),
        )
        revision_id = "maelstrom.source-revision.amber-community-20261125-r1"
        connection.execute(
            """INSERT INTO source_revisions(source_revision_id,source_id,revision_no,title,publisher,
               published_on,modified_on,retrieved_on,retrieved_timezone,content_sha256,revision_note)
               VALUES (?,?,?,?,?,?,?,?,?,?,?)""",
            (
                revision_id,
                source_id,
                1,
                data["title"],
                "user-provided",
                None,
                None,
                retrieved,
                "UTC",
                digest,
                "Candidate community research with author audit notes",
            ),
        )
        count = 0
        for method in data["methods"]:
            entity_id = "maelstrom.entity.amber-" + method["id"]
            connection.execute(
                """INSERT INTO entities(entity_id,game_id,domain_id,kind,display_name,identity_note)
                   VALUES (?,?,?,?,?,?)""",
                (
                    entity_id,
                    GAME,
                    DOMAIN,
                    "mechanic",
                    method["name"],
                    method["location"],
                ),
            )
            series_id = "maelstrom.assertion.amber-" + method["id"]
            connection.execute(
                """INSERT INTO claim_series(series_id,game_id,entity_id,relationship_id,predicate)
                   VALUES (?,?,?,?,?)""",
                (series_id, GAME, entity_id, None, "amber-farming-method"),
            )
            statement = " | ".join(
                [
                    f"Location: {method['location']}",
                    "Prerequisites: " + "; ".join(method["prerequisites"]),
                    "Mechanics: " + "; ".join(method["mechanics"]),
                    "Counters: " + "; ".join(method["counters"]),
                    "Loot caveat: " + method["lootCaveat"],
                ]
            )
            claim_id = "maelstrom.claim.amber-" + method["id"]
            connection.execute(
                """INSERT INTO claims(claim_id,series_id,game_id,revision_no,disposition,statement,
                   value_kind,value_text,uncertainty,realm,primary_source_revision_id,source_location,
                   authored_by) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?)""",
                (
                    claim_id,
                    series_id,
                    GAME,
                    1,
                    "asserted",
                    statement,
                    "text",
                    statement,
                    method["uncertainty"],
                    "unknown",
                    revision_id,
                    "method:" + method["id"],
                    "assistant-review",
                ),
            )
            connection.execute(
                """INSERT INTO claim_evidence(evidence_id,claim_id,source_revision_id,stance,
                   source_location,note) VALUES (?,?,?,?,?,?)""",
                (
                    "maelstrom.evidence.amber-" + method["id"],
                    claim_id,
                    revision_id,
                    "context",
                    "method:" + method["id"],
                    "Unverified community report; do not automate",
                ),
            )
            count += 1
        connection.commit()
        return {
            "bundle": str(output_path),
            "methods": count,
            "source_sha256": digest,
            "uncertainties": sorted({m["uncertainty"] for m in data["methods"]}),
        }
    finally:
        connection.close()


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument(
        "--input", type=Path, default=ROOT / "research/amber-farming-20261125.json"
    )
    ap.add_argument("--output", type=Path, required=True)
    args = ap.parse_args()
    try:
        result = import_research(args.input, args.output)
    except (
        OSError,
        ValueError,
        KeyError,
        json.JSONDecodeError,
        sqlite3.Error,
    ) as error:
        print("ERROR: " + str(error), file=sys.stderr)
        return 2
    print(json.dumps(result, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
