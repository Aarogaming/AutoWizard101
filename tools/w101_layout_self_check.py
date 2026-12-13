"""The "--verify-memory" startup step: offline structural self-check of the reviewed
combat-field layout table in w101_combat_reader.py.

This checks the *configuration* that live memory reads are interpreted through -- not
live memory itself. It catches the class of bug a bad edit to _LAYOUTS would introduce
(two distinct fields aliasing the same offset, a negative or wildly out-of-range offset)
before any reader ever uses that layout against a real client. It needs no attached
process, no window and no game input, and is meant to run every time Maelstrom starts,
regardless of whether Wizard101 is even open.

Live, per-field memory validation against an attached client already exists and is a
separate concern: read_combat_fields() in w101_combat_reader.py already rejects a
field that fails its type-stub or range check and reports why in its "rejected" list.
That live check needs a bound control (a real participant or card on screen); this one
does not, which is exactly why it is the piece that can run unconditionally on startup.
"""

from __future__ import annotations

from dataclasses import dataclass, fields

from w101_combat_reader import MAX_BYTES, _LAYOUTS, _Layout

VERSION = "w101-layout-self-check-v1"


@dataclass(frozen=True)
class LayoutIssue:
    layout_id: str
    reason: str
    detail: str


def _offsets(layout: _Layout) -> list[tuple[str, int]]:
    """Every integer-offset field on a _Layout, by name. `pip_pointer` is a bool flag,
    not an offset, and is excluded; `checked` is an offset only when it is not None."""

    result = []
    for field in fields(layout):
        if field.name == "pip_pointer":
            continue
        value = getattr(layout, field.name)
        if value is None:
            continue
        result.append((field.name, value))
    return result


def check_layout(layout_id: str, layout: _Layout) -> list[LayoutIssue]:
    """Structural issues in one named layout. An empty list means this layout's own
    configuration is internally well-formed -- not that it is correct for any
    particular build; only a live Gate-1/Gate-2 review establishes that."""

    issues: list[LayoutIssue] = []
    offsets = _offsets(layout)
    for name, value in offsets:
        if not isinstance(value, int) or isinstance(value, bool):
            issues.append(
                LayoutIssue(layout_id, "non-integer-offset", f"{name}={value!r}")
            )
        elif value < 0:
            issues.append(LayoutIssue(layout_id, "negative-offset", f"{name}={value}"))
        elif value >= MAX_BYTES:
            issues.append(
                LayoutIssue(
                    layout_id,
                    "offset-exceeds-read-budget",
                    f"{name}={value} >= {MAX_BYTES}",
                )
            )
    seen: dict[int, str] = {}
    for name, value in offsets:
        if not isinstance(value, int) or isinstance(value, bool) or value < 0:
            continue
        if value in seen:
            issues.append(
                LayoutIssue(
                    layout_id,
                    "duplicate-offset",
                    f"{seen[value]} and {name} both use {value}",
                )
            )
        else:
            seen[value] = name
    return issues


def check_all_layouts() -> dict[str, list[LayoutIssue]]:
    """Every reviewed layout's structural issues, keyed by layout id. An empty dict
    value means that layout passed; a missing key never happens, every layout in
    _LAYOUTS is always checked."""

    return {
        layout_id: check_layout(layout_id, layout)
        for layout_id, layout in _LAYOUTS.items()
    }


def main() -> int:
    results = check_all_layouts()
    ok = True
    for layout_id, issues in results.items():
        if not issues:
            print(f"{layout_id}: ok")
            continue
        ok = False
        print(f"{layout_id}: {len(issues)} issue(s)")
        for issue in issues:
            print(f"  - {issue.reason}: {issue.detail}")
    return 0 if ok else 1


if __name__ == "__main__":
    import sys

    sys.exit(main())
