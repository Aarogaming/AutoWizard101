#!/usr/bin/env python
"""Shared trace-correlation format for the tools layer (opaque IDs, no authority)."""

from __future__ import annotations

import re
import secrets

TRACE_RE = re.compile(r"^[0-9a-f]{32}$")
SPAN_RE = re.compile(r"^[0-9a-f]{16}$")


def is_trace_id(value) -> bool:
    return isinstance(value, str) and TRACE_RE.fullmatch(value) is not None


def is_span_id(value) -> bool:
    return isinstance(value, str) and SPAN_RE.fullmatch(value) is not None


def root(operation_id: str, source: str, started_utc_ticks: int) -> dict:
    if not isinstance(operation_id, str) or not operation_id.strip():
        raise ValueError("A trace root needs an operation id")
    if not isinstance(source, str) or not source.strip():
        raise ValueError("A trace root needs a source")
    if type(started_utc_ticks) is not int or started_utc_ticks <= 0:
        raise ValueError("A trace root needs a host-clock start")
    return {
        "traceId": secrets.token_hex(16),
        "spanId": secrets.token_hex(8),
        "parentSpanId": None,
        "operationId": operation_id,
        "source": source,
        "startedUtcTicks": started_utc_ticks,
    }


def child(parent: dict, source: str, started_utc_ticks: int) -> dict:
    if (
        not isinstance(parent, dict)
        or not is_trace_id(parent.get("traceId"))
        or not is_span_id(parent.get("spanId"))
    ):
        raise ValueError("Parent trace identifiers are not qualified")
    if not isinstance(source, str) or not source.strip():
        raise ValueError("A child span needs a source")
    if type(started_utc_ticks) is not int or started_utc_ticks <= 0:
        raise ValueError("A child span needs a host-clock start")
    return {
        "traceId": parent["traceId"],
        "spanId": secrets.token_hex(8),
        "parentSpanId": parent["spanId"],
        "operationId": parent["operationId"],
        "source": source,
        "startedUtcTicks": started_utc_ticks,
    }
