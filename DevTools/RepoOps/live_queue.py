"""Repository maintenance queue. Run with --help. Never executes item text."""

import argparse
import hashlib
import json
import re
import sqlite3
import uuid
from pathlib import Path


def items(path):
    sections = re.split(r"(?m)^## (?=P-\d+\b)", path.read_text(encoding="utf-8-sig"))
    result = {}
    for section in sections[1:]:
        title, _, body = section.partition("\n")
        key = re.match(r"P-\d+", title)[0]
        stage = re.search(r"(?m)^Stage: (\S+)", body)
        if key in result or not stage:
            raise ValueError(f"invalid or repeated item {key}")
        # Only the handoff affects eligibility. Verdict/pickup edits are independent.
        spec = body.partition("Codex result:")[0].strip()
        result[key] = (
            title.strip(),
            stage[1],
            hashlib.sha256(spec.encode()).hexdigest(),
        )
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "operation", choices=["list", "claim", "finish", "release", "history"]
    )
    parser.add_argument("--repo", type=Path, required=True)
    parser.add_argument("--db", type=Path)
    parser.add_argument("--item")
    parser.add_argument("--owner")
    parser.add_argument("--token")
    parser.add_argument("--receipt")
    args = parser.parse_args()
    path = args.db or args.repo / ".local/repo-ops/queue.sqlite3"
    path.parent.mkdir(parents=True, exist_ok=True)
    with sqlite3.connect(path, timeout=10) as db:
        db.row_factory = sqlite3.Row
        db.executescript("""
        CREATE TABLE IF NOT EXISTS jobs(id TEXT PRIMARY KEY,title TEXT,stage TEXT,rev TEXT);
        CREATE TABLE IF NOT EXISTS lease(resource TEXT PRIMARY KEY,id TEXT,rev TEXT,owner TEXT,token TEXT UNIQUE);
        CREATE TABLE IF NOT EXISTS events(seq INTEGER PRIMARY KEY,at TEXT DEFAULT CURRENT_TIMESTAMP,
          event TEXT,id TEXT,rev TEXT,owner TEXT,detail TEXT);
        """)
        db.execute("BEGIN IMMEDIATE")
        current = items(args.repo / "docs/coordination/PIPELINE.md")
        if not current:
            raise ValueError("empty pipeline")

        def event(kind, key, rev, owner=None, detail=None):
            db.execute(
                "INSERT INTO events(event,id,rev,owner,detail) VALUES(?,?,?,?,?)",
                (kind, key, rev, owner, detail),
            )

        for key, (title, stage, rev) in current.items():
            old = db.execute("SELECT rev,stage FROM jobs WHERE id=?", (key,)).fetchone()
            if not old or tuple(old) != (rev, stage):
                event("sync", key, rev, detail=stage)
                db.execute(
                    "INSERT OR REPLACE INTO jobs VALUES(?,?,?,?)",
                    (key, title, stage, rev),
                )
        for row in db.execute(
            "SELECT id,rev FROM jobs WHERE stage!='removed'"
        ).fetchall():
            if row["id"] not in current:
                db.execute("UPDATE jobs SET stage='removed' WHERE id=?", (row["id"],))
                event("removed", row["id"], row["rev"])
        lease = db.execute(
            "SELECT * FROM lease WHERE resource='live-controller'"
        ).fetchone()
        ready = db.execute("""SELECT j.* FROM jobs j WHERE stage='ready-for-live'
            AND NOT EXISTS(SELECT 1 FROM events e WHERE e.id=j.id AND e.rev=j.rev AND e.event='finish')
            ORDER BY CAST(substr(j.id,3) AS INTEGER)""").fetchall()
        if args.operation == "history":
            result = [dict(r) for r in db.execute("SELECT * FROM events ORDER BY seq")]
        elif args.operation == "list":
            result = {
                "ready": [
                    dict(r) for r in ready if not lease or r["id"] != lease["id"]
                ],
                "controller": (
                    {k: lease[k] for k in ("id", "owner", "rev")} if lease else None
                ),
            }
        elif args.operation == "claim":
            if lease or not args.owner or args.item not in [r["id"] for r in ready]:
                raise ValueError("controller busy, missing owner, or item unavailable")
            token = uuid.uuid4().hex
            rev = current[args.item][2]
            db.execute(
                "INSERT INTO lease VALUES('live-controller',?,?,?,?)",
                (args.item, rev, args.owner, token),
            )
            event("claim", args.item, rev, args.owner)
            result = {"item": args.item, "token": token, "revision": rev}
        else:
            if (
                not lease
                or lease["token"] != args.token
                or lease["owner"] != args.owner
            ):
                raise ValueError("lease mismatch")
            key, rev = lease["id"], lease["rev"]
            if args.operation == "finish" and (
                not args.receipt
                or key not in current
                or current[key][1:] != ("ready-for-live", rev)
            ):
                raise ValueError(
                    "receipt required or handoff changed; release after cleanup"
                )
            event(args.operation, key, rev, args.owner, args.receipt)
            db.execute("DELETE FROM lease WHERE token=?", (args.token,))
            result = {"item": key, "event": args.operation}
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, sqlite3.Error) as exc:
        raise SystemExit(str(exc))
