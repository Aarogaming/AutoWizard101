#!/usr/bin/env python
"""backend_registry.py — qualified, versioned live-context registry (offline core).

The registry is the single source of truth for backend context. Every entry carries its
qualification, source, observation time and build digest; unknown or cross-build entries
never enter. Consumers read via get()/entry(); the change events from ingest() are the
broadcast payload (transport lives outside this core).
"""

from __future__ import annotations

import json
import os
import tempfile
import time
from pathlib import Path

QUALIFICATIONS = {"observed", "candidate"}


class Registry:
    def __init__(
        self, game_id, version=0, build_sha256=None, entries=None, updated_utc=None
    ):
        self.game_id = game_id
        self.version = version
        self.build_sha256 = build_sha256
        self.entries = dict(entries or {})
        self.updated_utc = updated_utc
        self.last_events = []

    @classmethod
    def load(cls, path):
        data = json.loads(Path(path).read_text(encoding="utf-8"))
        if data.get("schemaVersion") != 1 or not isinstance(data.get("entries"), dict):
            raise ValueError("Unsupported registry")
        registry = cls(
            data["gameId"],
            data.get("version", 0),
            data.get("buildSha256"),
            data["entries"],
            data.get("updatedUtc"),
        )
        registry.last_events = data.get("lastEvents", [])
        return registry

    def to_dict(self):
        return {
            "schemaVersion": 1,
            "gameId": self.game_id,
            "version": self.version,
            "buildSha256": self.build_sha256,
            "updatedUtc": self.updated_utc,
            "entries": self.entries,
            "lastEvents": self.last_events,
        }

    def save(self, path):
        """Atomic, bounded write; same-directory temp file avoids cross-volume replace."""
        path = Path(path)
        path.parent.mkdir(parents=True, exist_ok=True)
        text = (
            json.dumps(self.to_dict(), indent=2, ensure_ascii=False, allow_nan=False)
            + "\n"
        )
        fd, temporary = tempfile.mkstemp(prefix=".registry-", dir=path.parent)
        try:
            with os.fdopen(fd, "w", encoding="utf-8") as handle:
                handle.write(text)
            os.replace(temporary, path)
        except Exception:
            os.unlink(temporary)
            raise
        return path

    def get(self, key):
        entry = self.entries.get(key)
        return entry["value"] if entry else None

    def entry(self, key):
        return self.entries.get(key)

    def ingest(self, snapshot, source, build_sha256, now_ticks=None):
        """Merge a backend snapshot; return change events. Unknown/cross-build are ignored."""
        if not isinstance(snapshot, dict):
            raise ValueError("snapshot must be a dict")
        now = time.time_ns() if now_ticks is None else now_ticks
        if self.build_sha256 is None:
            self.build_sha256 = build_sha256
        events = []
        for key, raw in sorted(snapshot.items()):
            if not isinstance(key, str) or not key or len(key) > 120:
                continue
            value = raw.get("value") if isinstance(raw, dict) else raw
            qualification = (
                raw.get("qualification", "candidate")
                if isinstance(raw, dict)
                else "candidate"
            )
            entry_build = (
                raw.get("buildSha256", build_sha256)
                if isinstance(raw, dict)
                else build_sha256
            )
            if qualification not in QUALIFICATIONS or entry_build != self.build_sha256:
                continue
            observed = (
                raw.get("observedUtcTicks", now) if isinstance(raw, dict) else now
            )
            entry = {
                "value": value,
                "qualification": qualification,
                "source": source,
                "observedUtcTicks": observed,
                "buildSha256": entry_build,
            }
            previous = self.entries.get(key)
            if (
                previous is not None
                and previous["value"] == value
                and previous["qualification"] == qualification
            ):
                # Same observable fact, fresher timestamp: refresh silently, no broadcast.
                previous["observedUtcTicks"] = observed
                continue
            self.entries[key] = entry
            events.append(
                {
                    "key": key,
                    "action": "added" if previous is None else "updated",
                    "qualification": qualification,
                    "previousQualification": (
                        previous["qualification"] if previous else None
                    ),
                }
            )
        if events:
            self.version += 1
            self.updated_utc = now
            self.last_events = events
        return events
