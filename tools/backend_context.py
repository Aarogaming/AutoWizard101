#!/usr/bin/env python
"""backend_context.py — consumer-facing read from the registry (thin, no duplicate store).

Consumers call context(key, default) instead of reaching into their own backend source.
Qualification is enforced at read time: candidate values never satisfy an observed-only
read. Missing file/key falls back to the caller default.
"""

from __future__ import annotations

from pathlib import Path

from backend_registry import Registry


def context(key, default=None, path=None, require_observed=True):
    if path is None or not Path(path).is_file():
        return default
    entry = Registry.load(path).entry(key)
    if entry is None:
        return default
    if require_observed and entry["qualification"] != "observed":
        return default
    return entry["value"]
