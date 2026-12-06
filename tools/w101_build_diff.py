"""Structural diff between two Ghidra decompile exports (the pinned reviewed build's and a
new candidate build's) at function granularity -- the binary-diff ("bindiff") step that
a --update-hash pipeline runs before anything gets trusted.

Classification per function, in standard diffing-tool terms:
  - "matched":  present in both builds with an address-normalized identical body. The
    existing Gate-1 review provably still applies -- not because the new build as a whole
    is trusted, but because this specific function's content did not change.
  - "candidate": present in both builds but the body differs. A candidate for
    re-qualification: it needs a fresh Gate-1 pass before anything that cites it is used,
    exactly the same bar every offset in this project already has to clear.
  - "removed": present in the reviewed build, absent from the new one (renamed, inlined,
    or genuinely deleted -- all three need a look).
  - "added": present only in the new build. Informational; nothing in the reviewed set
    depends on it, so it is lower priority than "removed" or "candidate".

This module only classifies; it never writes to _LAYOUTS, ReviewedBuilds, or any other
trusted allowlist. Promoting a "matched" function's offsets into actual use, or resolving
a "candidate"/"removed" finding, stays a deliberate, separate, reviewed step -- the same
discipline every other check in this project holds the memory-offset tables to.
"""

from __future__ import annotations

import re
from dataclasses import dataclass

VERSION = "w101-build-diff-v1"

# The method is an identifier or an MSVC backtick name such as `scalar_deleting_destructor'
# (the Rust port, build_diff.rs, accepts the same set).
_HEADER_RE = re.compile(
    r"^// --- ([A-Za-z0-9_:]+)::(`[A-Za-z0-9_ ~\-]+'|[A-Za-z_~][A-Za-z0-9_~]*)"
    r" @ ([0-9a-fA-F]+)",
    re.M,
)
_LONG_HEX_RE = re.compile(r"\b(?:0x)?[0-9a-fA-F]{6,}\b")


def _normalize(body: str) -> str:
    """Strip address-length hex literals (6+ hex digits), which shift between builds
    even when the logic reading them does not change. Short literals like 0x1A4 or 252
    -- the actual field offsets this project cares about -- are always fewer than 6 hex
    digits and are deliberately left untouched."""

    return _LONG_HEX_RE.sub("<ADDR>", body)


@dataclass(frozen=True)
class FunctionBody:
    address: str
    raw: str
    normalized: str


def parse_decompile(text: str) -> dict[tuple[str, str], FunctionBody]:
    """{(class, method): FunctionBody} for every '// --- Class::Method @ ADDR' header in
    this decompile text. Exports can repeat a (class, method) pair (overloads, or one
    function exported twice), so the first occurrence supplies address and raw text while
    ``normalized`` covers every occurrence: a change in any copy makes it differ."""

    headers = list(_HEADER_RE.finditer(text))
    result: dict[tuple[str, str], FunctionBody] = {}
    bodies: dict[tuple[str, str], list[str]] = {}
    for index, match in enumerate(headers):
        start = match.end()
        end = headers[index + 1].start() if index + 1 < len(headers) else len(text)
        key = (match.group(1), match.group(2))
        raw = text[start:end]
        normalized = _normalize(raw)
        bodies.setdefault(key, []).append(normalized)
        result.setdefault(key, FunctionBody(match.group(3), raw, normalized))
    for key, copies in bodies.items():
        if len(copies) > 1:
            first = result[key]
            result[key] = FunctionBody(
                first.address, first.raw, "\0".join(sorted(copies))
            )
    return result


@dataclass(frozen=True)
class DiffFinding:
    classification: str  # "matched" | "candidate" | "removed" | "added"
    class_name: str
    method_name: str
    old_address: str | None
    new_address: str | None
    detail: str


def diff_builds(old_decompile: str, new_decompile: str) -> list[DiffFinding]:
    old = parse_decompile(old_decompile)
    new = parse_decompile(new_decompile)
    findings: list[DiffFinding] = []
    for (cls, method), old_body in old.items():
        if (cls, method) not in new:
            findings.append(
                DiffFinding(
                    "removed",
                    cls,
                    method,
                    old_body.address,
                    None,
                    f"{cls}::{method} is no longer present in the new build's decompile "
                    "(renamed, inlined, or removed -- needs a look either way).",
                )
            )
            continue
        new_body = new[(cls, method)]
        if old_body.normalized == new_body.normalized:
            findings.append(
                DiffFinding(
                    "matched",
                    cls,
                    method,
                    old_body.address,
                    new_body.address,
                    "Body unchanged after address normalization; the existing review carries "
                    "over for this function.",
                )
            )
        else:
            findings.append(
                DiffFinding(
                    "candidate",
                    cls,
                    method,
                    old_body.address,
                    new_body.address,
                    "Body differs from the reviewed build; a candidate for re-qualification, "
                    "not yet trusted.",
                )
            )
    for (cls, method), new_body in new.items():
        if (cls, method) not in old:
            findings.append(
                DiffFinding(
                    "added",
                    cls,
                    method,
                    None,
                    new_body.address,
                    f"{cls}::{method} appears in the new build with no prior review.",
                )
            )
    return findings


def matched_keys(findings: list[DiffFinding]) -> set[tuple[str, str]]:
    """Functions whose existing review can carry over without a fresh Gate-1 pass."""

    return {
        (f.class_name, f.method_name) for f in findings if f.classification == "matched"
    }


def needs_investigation(findings: list[DiffFinding]) -> list[DiffFinding]:
    """Findings that must not be trusted until a human/Claude Gate-1 pass resolves them."""

    return [f for f in findings if f.classification in ("candidate", "removed")]


def summarize(findings: list[DiffFinding]) -> dict[str, int]:
    counts: dict[str, int] = {}
    for finding in findings:
        counts[finding.classification] = counts.get(finding.classification, 0) + 1
    return counts


def main(old_path: str, new_path: str) -> int:
    with open(old_path, encoding="utf-8", errors="replace") as handle:
        old_text = handle.read()
    with open(new_path, encoding="utf-8", errors="replace") as handle:
        new_text = handle.read()
    findings = diff_builds(old_text, new_text)
    counts = summarize(findings)
    print(
        f"matched={counts.get('matched', 0)} candidate={counts.get('candidate', 0)} "
        f"removed={counts.get('removed', 0)} added={counts.get('added', 0)}"
    )
    pending = needs_investigation(findings)
    for finding in pending:
        print(
            f"  [{finding.classification}] {finding.class_name}::{finding.method_name}: "
            f"{finding.detail}"
        )
    return 0 if not pending else 1


if __name__ == "__main__":
    import sys

    if len(sys.argv) != 3:
        print("usage: w101_build_diff.py <old-decompile.c> <new-decompile.c>")
        sys.exit(2)
    sys.exit(main(sys.argv[1], sys.argv[2]))
