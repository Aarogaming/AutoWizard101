"""Thin local bridge to the native deck owner. Never simulates game outcomes."""

from __future__ import annotations

import json
import os
from pathlib import Path
import subprocess
import tempfile
from typing import Any


def call_deck(
    command: str, arguments: dict[str, Any] | None = None, request_id: str | None = None
) -> dict[str, Any]:
    """Use an explicitly configured executable; do not auto-start a controller.

    MAELSTROM_EXE selects the installed/current native executable.
    MAELSTROM_DATA_ROOT must match the running owner's data directory.
    Requests time out and are never retried automatically after ambiguous outcomes.
    """
    exe = os.environ.get("MAELSTROM_EXE")
    root = os.environ.get("MAELSTROM_DATA_ROOT")
    if not exe or not root:
        return {
            "ok": False,
            "error": "Configure MAELSTROM_EXE and MAELSTROM_DATA_ROOT, then open Maelstrom's Card Deck or start --deck-host. No game state is available.",
        }
    executable = Path(exe)
    if (
        not executable.is_absolute()
        or not executable.is_file()
        or not Path(root).is_absolute()
    ):
        return {
            "ok": False,
            "error": "Use existing absolute Maelstrom executable and data-root paths.",
        }
    try:
        if arguments is not None and not isinstance(arguments, dict):
            raise ValueError("Arguments must be an object")
        request = json.dumps(
            {"command": command, "arguments": arguments or {}, "requestId": request_id},
            allow_nan=False,
        )
    except (ValueError, TypeError):
        return {"ok": False, "error": "Deck arguments must contain finite JSON values."}
    if len(request.encode("utf-8")) > 262144:
        return {"ok": False, "error": "Deck request exceeds its size budget."}
    try:
        with tempfile.TemporaryDirectory(prefix="maelstrom-deck-client-") as folder:
            incoming = Path(folder) / "request.json"
            outgoing = Path(folder) / "response.json"
            incoming.write_text(request, encoding="utf-8")
            result = subprocess.run(
                [str(executable), "--deck-api", root, str(incoming), str(outgoing)],
                shell=False,
                stdin=subprocess.DEVNULL,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
                timeout=12,
                creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
            )
            if outgoing.is_file() and 0 < outgoing.stat().st_size <= 262144:
                payload = json.loads(outgoing.read_text(encoding="utf-8-sig"))
                if isinstance(payload, dict) and isinstance(payload.get("ok"), bool):
                    return payload
            return {
                "ok": False,
                "transport_unconfirmed": True,
                "error": f"Native deck bridge returned no valid result (exit {result.returncode}). No completion is inferred.",
            }
    except (OSError, subprocess.TimeoutExpired, ValueError) as error:
        return {
            "ok": False,
            "transport_unconfirmed": True,
            "error": f"Deck owner unavailable or response unconfirmed: {type(error).__name__}. Inspect state before retrying with the same request ID.",
        }


def _validate_request_id(request_id: str) -> str | None:
    if not isinstance(request_id, str):
        return None
    stripped = request_id.strip()
    if (
        not stripped
        or stripped != request_id
        or len(stripped) > 128
        or any(ord(ch) < 32 or ord(ch) == 127 for ch in stripped)
    ):
        return None
    return stripped


def lookup_request(request_id: str) -> dict[str, Any]:
    """Read-only lookup of a stable caller request_id on the running deck host (P-21)."""
    valid = _validate_request_id(request_id)
    if valid is None:
        return {
            "ok": False,
            "error": "request_id must be 1..=128 printable characters without surrounding whitespace.",
        }
    return call_deck("lookup-request", {}, valid)


def call_deck_step_with_retry(request_id: str, max_attempts: int = 2) -> dict[str, Any]:
    """Submits a keyed `step` and retries ONLY on `transport_unconfirmed` failures while
    retaining the exact same caller `request_id` (P-21). Never allocates a fresh key on retry
    and never retries after any confirmed host reply (including `reconciliation_required`).
    """
    valid = _validate_request_id(request_id)
    if valid is None:
        return {
            "ok": False,
            "error": "request_id must be 1..=128 printable characters without surrounding whitespace.",
        }
    if (
        not isinstance(max_attempts, int)
        or isinstance(max_attempts, bool)
        or not (1 <= max_attempts <= 8)
    ):
        return {"ok": False, "error": "max_attempts must be an integer in 1..=8."}

    last_reply: dict[str, Any] = {
        "ok": False,
        "transport_unconfirmed": True,
        "request_id": valid,
        "error": "No attempt executed.",
    }
    for attempt in range(1, max_attempts + 1):
        reply = call_deck("step", {}, valid)
        last_reply = reply
        if reply.get("ok") is True:
            return reply
        if reply.get("reconciliation_required") is True:
            return reply
        if reply.get("transport_unconfirmed") is not True:
            return reply
        last_reply = {
            **reply,
            "request_id": valid,
            "attempts": attempt,
        }
    return last_reply
