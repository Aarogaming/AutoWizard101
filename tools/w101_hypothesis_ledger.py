"""Hypothesis ledger for a patched-client review (the "new findings become hypotheses" half of
a differential --update-hash).

``w101_update_hash_pipeline`` says what changed between the reviewed build and a candidate
build. This module keeps the follow-up honest: every changed, removed or newly added function
becomes one *hypothesis* ("<function> in build X still behaves as it did in the reviewed
build"), and a hypothesis stays open until evidence resolves it.

What this module is not:
- It never runs an investigation, reads the game, or touches any allowlist. It only records
  state. ``next_investigations`` hands back work *only* when the caller says investigations are
  currently permitted, and the caller does the work.
- It never promotes a build. ``promotion_blockers`` lists what stands in the way; an empty list
  means "nothing in the ledger blocks a human/Claude promotion decision", not "promoted".

Adversarial rule (the same posture as W101RecognitionChallenger): a hypothesis cannot be marked
``holds`` unless a falsification attempt was recorded first, and that attempt must name what
would have shown the hypothesis wrong. Confirming without trying to disprove is rejected.
"""

from __future__ import annotations

import hashlib
import json
import os
import tempfile
from dataclasses import dataclass, field
from typing import Iterable

from w101_build_diff import DiffFinding

VERSION = "w101-hypothesis-ledger-v1"

OPEN = "open"
INVESTIGATING = "investigating"
HOLDS = "holds"
BROKEN = "broken"
STATUSES = frozenset({OPEN, INVESTIGATING, HOLDS, BROKEN})

# A matched function carries its review over, so it never becomes a hypothesis.
_HYPOTHESIS_KINDS = {"candidate": "changed", "removed": "removed", "added": "added"}
MAX_TEXT = 2000
MAX_HYPOTHESES = 5000


class LedgerError(ValueError):
    """Raised for any transition or file the ledger refuses to accept."""


@dataclass
class Hypothesis:
    id: str
    build_hash: str
    kind: str  # "changed" | "removed" | "added"
    subject: str  # "Class::method"
    statement: str
    status: str = OPEN
    permission: str = ""
    falsification_attempts: list[dict[str, str]] = field(default_factory=list)
    evidence: list[str] = field(default_factory=list)
    history: list[str] = field(default_factory=list)


def _hypothesis_id(build_hash: str, kind: str, subject: str) -> str:
    digest = hashlib.sha256(f"{build_hash}|{kind}|{subject}".encode("utf-8"))
    return digest.hexdigest()[:12]


def _statement(kind: str, subject: str, build_hash: str) -> str:
    if kind == "changed":
        return (
            f"{subject} has a different body in build {build_hash[:12]} and still behaves "
            "as it did in the reviewed build."
        )
    if kind == "removed":
        return (
            f"{subject} is absent from build {build_hash[:12]} (renamed, inlined or removed) "
            "and nothing the reviewed build relied on from it has been lost."
        )
    return (
        f"{subject} is new in build {build_hash[:12]} and does not change the behaviour of "
        "anything the reviewed build relied on."
    )


class Ledger:
    def __init__(self, hypotheses: Iterable[Hypothesis] = ()) -> None:
        self._items: dict[str, Hypothesis] = {}
        for item in hypotheses:
            if item.id in self._items:
                raise LedgerError(f"duplicate hypothesis id {item.id}")
            self._items[item.id] = item
        if len(self._items) > MAX_HYPOTHESES:
            raise LedgerError("ledger exceeds the hypothesis limit")

    def __len__(self) -> int:
        return len(self._items)

    def get(self, hypothesis_id: str) -> Hypothesis:
        try:
            return self._items[hypothesis_id]
        except KeyError:
            raise LedgerError(f"unknown hypothesis {hypothesis_id}") from None

    def all(self) -> list[Hypothesis]:
        return sorted(
            self._items.values(), key=lambda h: (h.build_hash, h.subject, h.kind)
        )

    def add_findings(
        self, build_hash: str, findings: Iterable[DiffFinding]
    ) -> list[Hypothesis]:
        """Record one hypothesis per changed/removed/added finding. Re-adding the same finding is
        a no-op and never resets a hypothesis that already has progress."""
        if not build_hash:
            raise LedgerError("build_hash is required")
        created: list[Hypothesis] = []
        for finding in findings:
            kind = _HYPOTHESIS_KINDS.get(finding.classification)
            if kind is None:
                continue
            subject = f"{finding.class_name}::{finding.method_name}"
            hypothesis_id = _hypothesis_id(build_hash, kind, subject)
            if hypothesis_id in self._items:
                continue
            if len(self._items) >= MAX_HYPOTHESES:
                raise LedgerError("ledger exceeds the hypothesis limit")
            item = Hypothesis(
                hypothesis_id,
                build_hash,
                kind,
                subject,
                _statement(kind, subject, build_hash),
            )
            item.history.append(f"opened: {finding.detail}"[:MAX_TEXT])
            self._items[hypothesis_id] = item
            created.append(item)
        return created

    def next_investigations(
        self, permitted: bool, build_hash: str | None = None
    ) -> list[Hypothesis]:
        """Open hypotheses that could be investigated now. Empty unless ``permitted`` is true:
        the ledger never decides that an investigation is allowed."""
        if permitted is not True:
            return []
        return [
            h
            for h in self.all()
            if h.status == OPEN and (build_hash is None or h.build_hash == build_hash)
        ]

    def start_investigation(self, hypothesis_id: str, permission: str) -> Hypothesis:
        """open -> investigating, recording who/what allowed it. A blank permission is refused."""
        item = self.get(hypothesis_id)
        if not _text(permission):
            raise LedgerError("an investigation needs a recorded permission")
        if item.status != OPEN:
            raise LedgerError(
                f"cannot start an investigation from status {item.status}"
            )
        item.status = INVESTIGATING
        item.permission = _text(permission)
        item.history.append(f"investigating under: {item.permission}")
        return item

    def record_falsification_attempt(
        self, hypothesis_id: str, would_disprove: str, result: str
    ) -> Hypothesis:
        """Record one attempt to prove the hypothesis wrong. ``would_disprove`` names what
        observation would have refuted it; ``result`` says what was actually found."""
        item = self.get(hypothesis_id)
        if item.status != INVESTIGATING:
            raise LedgerError(
                "falsification attempts are only recorded while investigating"
            )
        if not _text(would_disprove) or not _text(result):
            raise LedgerError(
                "a falsification attempt needs both what would disprove it and the result"
            )
        item.falsification_attempts.append(
            {"would_disprove": _text(would_disprove), "result": _text(result)}
        )
        return item

    def resolve_holds(self, hypothesis_id: str, evidence: str) -> Hypothesis:
        """investigating -> holds. Refused without at least one falsification attempt and some
        evidence, so a hypothesis cannot be confirmed without having tried to break it.
        """
        item = self.get(hypothesis_id)
        if item.status != INVESTIGATING:
            raise LedgerError(f"cannot resolve from status {item.status}")
        if not item.falsification_attempts:
            raise LedgerError(
                "cannot confirm a hypothesis that was never tested for falsification"
            )
        if not _text(evidence):
            raise LedgerError("confirming a hypothesis needs recorded evidence")
        item.evidence.append(_text(evidence))
        item.status = HOLDS
        item.history.append("holds: " + item.evidence[-1])
        return item

    def resolve_broken(self, hypothesis_id: str, evidence: str) -> Hypothesis:
        """investigating -> broken (the function no longer behaves as reviewed)."""
        item = self.get(hypothesis_id)
        if item.status != INVESTIGATING:
            raise LedgerError(f"cannot resolve from status {item.status}")
        if not _text(evidence):
            raise LedgerError("a broken hypothesis needs recorded evidence")
        item.evidence.append(_text(evidence))
        item.status = BROKEN
        item.history.append("broken: " + item.evidence[-1])
        return item

    def reopen(self, hypothesis_id: str, reason: str) -> Hypothesis:
        """holds/broken -> open again, e.g. when later evidence contradicts an earlier call. A
        confirmed result is not final: this is how a settled hypothesis gets challenged.
        """
        item = self.get(hypothesis_id)
        if item.status not in (HOLDS, BROKEN):
            raise LedgerError(f"cannot reopen from status {item.status}")
        if not _text(reason):
            raise LedgerError("reopening needs a reason")
        item.history.append("reopened: " + _text(reason))
        item.status = OPEN
        item.permission = ""
        item.falsification_attempts = []
        return item

    def promotion_blockers(self, build_hash: str) -> list[str]:
        """What stops ``build_hash`` from being considered for promotion. A build with no
        hypotheses at all is *not* clear: the ledger has no evidence the diff was ever run.
        """
        items = [h for h in self.all() if h.build_hash == build_hash]
        if not items:
            return [
                "no hypotheses recorded for this build (diff not recorded, or nothing to compare)"
            ]
        blockers = []
        for item in items:
            if item.status != HOLDS:
                blockers.append(f"{item.subject} [{item.kind}] is {item.status}")
        return blockers

    def to_json(self) -> str:
        payload = {
            "version": VERSION,
            "hypotheses": [_to_dict(h) for h in self.all()],
        }
        return json.dumps(payload, indent=2, sort_keys=True) + "\n"

    @classmethod
    def from_json(cls, text: str) -> "Ledger":
        try:
            payload = json.loads(text)
        except json.JSONDecodeError as error:
            raise LedgerError(f"ledger is not valid JSON: {error}") from None
        if not isinstance(payload, dict) or payload.get("version") != VERSION:
            raise LedgerError("ledger version is missing or unsupported")
        entries = payload.get("hypotheses")
        if not isinstance(entries, list):
            raise LedgerError("ledger hypotheses must be a list")
        return cls(_from_dict(entry) for entry in entries)


def _text(value: object) -> str:
    return value.strip()[:MAX_TEXT] if isinstance(value, str) else ""


def _to_dict(item: Hypothesis) -> dict[str, object]:
    return {
        "id": item.id,
        "build_hash": item.build_hash,
        "kind": item.kind,
        "subject": item.subject,
        "statement": item.statement,
        "status": item.status,
        "permission": item.permission,
        "falsification_attempts": item.falsification_attempts,
        "evidence": item.evidence,
        "history": item.history,
    }


def _from_dict(entry: object) -> Hypothesis:
    if not isinstance(entry, dict):
        raise LedgerError("each hypothesis must be an object")
    strings = (
        "id",
        "build_hash",
        "kind",
        "subject",
        "statement",
        "status",
        "permission",
    )
    for key in strings:
        if not isinstance(entry.get(key), str):
            raise LedgerError(f"hypothesis field {key} must be a string")
    if entry["status"] not in STATUSES:
        raise LedgerError(f"unknown hypothesis status {entry['status']}")
    if entry["kind"] not in _HYPOTHESIS_KINDS.values():
        raise LedgerError(f"unknown hypothesis kind {entry['kind']}")
    if entry["id"] != _hypothesis_id(
        entry["build_hash"], entry["kind"], entry["subject"]
    ):
        raise LedgerError(f"hypothesis id {entry['id']} does not match its content")
    attempts = entry.get("falsification_attempts")
    if not isinstance(attempts, list) or not all(
        isinstance(a, dict)
        and set(a) == {"would_disprove", "result"}
        and all(isinstance(v, str) and v.strip() for v in a.values())
        for a in attempts
    ):
        raise LedgerError(
            "falsification_attempts must be a list of {would_disprove, result}"
        )
    for key in ("evidence", "history"):
        values = entry.get(key)
        if not isinstance(values, list) or not all(isinstance(v, str) for v in values):
            raise LedgerError(f"hypothesis field {key} must be a list of strings")
    # A hand-edited file must not be able to claim a result that the rules would have refused.
    if entry["status"] == HOLDS and (not attempts or not entry["evidence"]):
        raise LedgerError(
            "a holds hypothesis needs a falsification attempt and evidence"
        )
    if entry["status"] == BROKEN and not entry["evidence"]:
        raise LedgerError("a broken hypothesis needs evidence")
    if entry["status"] == INVESTIGATING and not entry["permission"].strip():
        raise LedgerError("an investigating hypothesis needs a recorded permission")
    return Hypothesis(
        entry["id"],
        entry["build_hash"],
        entry["kind"],
        entry["subject"],
        entry["statement"],
        entry["status"],
        entry["permission"],
        [dict(a) for a in attempts],
        list(entry["evidence"]),
        list(entry["history"]),
    )


def save(ledger: Ledger, path: str) -> None:
    """Write the ledger atomically so a crash cannot leave a half-written file."""
    directory = os.path.dirname(os.path.abspath(path))
    handle, temporary = tempfile.mkstemp(dir=directory, suffix=".tmp")
    try:
        with os.fdopen(handle, "w", encoding="utf-8", newline="\n") as stream:
            stream.write(ledger.to_json())
        os.replace(temporary, path)
    except BaseException:
        if os.path.exists(temporary):
            os.unlink(temporary)
        raise


def load(path: str) -> Ledger:
    """A missing file is an empty ledger; an unreadable or invalid one raises, never resets."""
    if not os.path.exists(path):
        return Ledger()
    with open(path, encoding="utf-8") as stream:
        return Ledger.from_json(stream.read())
