"""Turn a GameClient lifecycle read into a recognition claim for W101RecognitionChallenger.

This is the memory-side channel for the shared fact ``client.loading``; the UI-tree side lives in
ProjectMaelstrom/Utilities/W101ChannelClaims.cs. It reads nothing itself: it only maps the dict
returned by ``w101_combat_reader.read_game_client_lifecycle_state`` into the claim wire format.

Only unambiguous states produce a claim. A missing claim is "no opinion", never "not loading":
  in-zone                       -> client.loading = "false"
  loading / zone-transition     -> client.loading = "true"
  everything else (select, login, character-select, reconnecting, not-admitted, afk-disconnected,
  unknown-N)                    -> no claim

Unproven assumption, deliberately left visible: that the UI tree's is_loading flag is true during
``zone-transition``. If it is not, the challenger reports a contested fact, which is the intended outcome
of a wrong assumption surfacing, not something to patch around here. Gate 1-3 only; never run live.
"""

from __future__ import annotations

import json
from typing import Any, Dict, List, Optional

FACT_LOADING = "client.loading"
CHANNEL = "memory.lifecycle"
# What each reading relies on. Build identity is a precondition handled by the fallback ladder, not a shared
# dependency of the claim: a wrong layout makes these two channels fail differently, not identically.
DEPENDENCIES = ["memory.gameclient-state-offset"]
# Uncalibrated placeholder prior. No measurement backs this number; it only orders channels until one exists.
PRIOR_CONFIDENCE = 0.8

_LOADING_STATES = {"loading", "zone-transition"}
_NOT_LOADING_STATES = {"in-zone"}


def lifecycle_claim(
    lifecycle: Dict[str, Any], observed_at_ms: int
) -> Optional[Dict[str, Any]]:
    if not isinstance(lifecycle, dict):
        raise TypeError(
            "lifecycle must be the dict returned by read_game_client_lifecycle_state"
        )
    if type(observed_at_ms) is not int or observed_at_ms < 0:
        raise ValueError(
            "observed_at_ms must be a non-negative integer (Unix milliseconds)"
        )
    name = lifecycle.get("stateName")
    if not isinstance(name, str):
        raise ValueError("lifecycle has no stateName")
    if name in _LOADING_STATES:
        value = "true"
    elif name in _NOT_LOADING_STATES:
        value = "false"
    else:
        return None
    return {
        "fact": FACT_LOADING,
        "value": value,
        "channel": CHANNEL,
        "confidence": PRIOR_CONFIDENCE,
        "observedAtMs": observed_at_ms,
        "dependencies": list(DEPENDENCIES),
    }


def claims_json(claims: List[Optional[Dict[str, Any]]]) -> str:
    """Wire format read by W101ChannelClaims.FromJson: a JSON array, None entries dropped."""
    return json.dumps(
        [c for c in claims if c is not None], separators=(",", ":"), sort_keys=True
    )
