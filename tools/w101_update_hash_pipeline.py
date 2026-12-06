"""The orchestration layer for a real "--update-hash": given an unreviewed build hash
(the result of --check-hash finding something not in the reviewed set) and the decompile
exports for the last reviewed build and the new candidate build, run the structural diff
(w101_build_diff.py) and produce a review report.

This is explicitly not "accept the new hash". It never writes to W101BuildHashCheck's
ReviewedBuilds, w101_ui_tree.py's known-image constants, or any other trusted allowlist --
see those modules' own docstrings for why that stays a deliberate, separate, reviewed
step. What this does do: turn a pile of per-function diff findings into one clear answer
to "is this new build safe to even consider reviewing, and what specifically changed",
which is the output a human/Claude Gate-1 pass actually needs to start from.
"""

from __future__ import annotations

from dataclasses import dataclass

from w101_build_diff import (
    DiffFinding,
    diff_builds,
    matched_keys,
    needs_investigation,
    summarize,
)

VERSION = "w101-update-hash-pipeline-v1"


@dataclass(frozen=True)
class UpdateHashReport:
    new_hash: str
    reviewed_reference_hash: str
    summary: dict[str, int]
    pending: list[DiffFinding]
    carries_over: frozenset[tuple[str, str]]
    recommendation: str
    safe_to_review: bool


def build_update_hash_report(
    new_hash: str,
    reviewed_reference_hash: str,
    old_decompile: str,
    new_decompile: str,
) -> UpdateHashReport:
    """Diff the reviewed build's decompile against the new candidate's and summarize what
    a Gate-1 reviewer would need to look at before `new_hash` could ever be added to a
    trusted allowlist. `safe_to_review` only ever means "nothing here blocks trying" -- it
    is not, and must never be read as, "this build is reviewed"."""

    findings = diff_builds(old_decompile, new_decompile)
    counts = summarize(findings)
    pending = needs_investigation(findings)
    carries = frozenset(matched_keys(findings))

    if pending:
        changed = counts.get("candidate", 0)
        removed = counts.get("removed", 0)
        recommendation = (
            f"{len(pending)} function(s) ({changed} changed, {removed} removed) need a "
            f"fresh Gate-1 pass before {new_hash} goes anywhere near a trusted allowlist. "
            f"{len(carries)} function(s) matched the reviewed build exactly and carry "
            "their existing review forward without needing another look. Do not add this "
            "hash as reviewed until the pending list is empty."
        )
        safe_to_review = True
    elif not carries:
        recommendation = (
            "No tracked functions were found in either decompile -- this almost certainly "
            "means the decompile input is empty, wrong, or uses an unrecognized export "
            "format, not that the build is clean. Re-run the decompile before trusting "
            "this result."
        )
        safe_to_review = False
    else:
        recommendation = (
            f"All {len(carries)} tracked function(s) matched the reviewed build "
            f"({reviewed_reference_hash}) exactly. {new_hash} is a strong candidate for a "
            "human/Claude review to promote -- promotion itself is still a deliberate, "
            "separate step, never automatic."
        )
        safe_to_review = True

    return UpdateHashReport(
        new_hash,
        reviewed_reference_hash,
        counts,
        pending,
        carries,
        recommendation,
        safe_to_review,
    )


def main(
    new_hash: str, reviewed_reference_hash: str, old_path: str, new_path: str
) -> int:
    with open(old_path, encoding="utf-8", errors="replace") as handle:
        old_text = handle.read()
    with open(new_path, encoding="utf-8", errors="replace") as handle:
        new_text = handle.read()
    report = build_update_hash_report(
        new_hash, reviewed_reference_hash, old_text, new_text
    )
    print(
        f"matched={report.summary.get('matched', 0)} "
        f"candidate={report.summary.get('candidate', 0)} "
        f"removed={report.summary.get('removed', 0)} "
        f"added={report.summary.get('added', 0)}"
    )
    print(report.recommendation)
    for finding in report.pending:
        print(
            f"  [{finding.classification}] {finding.class_name}::{finding.method_name}: "
            f"{finding.detail}"
        )
    return 0 if not report.pending else 1


if __name__ == "__main__":
    import sys

    if len(sys.argv) != 5:
        print(
            "usage: w101_update_hash_pipeline.py <new-hash> <reviewed-reference-hash> "
            "<old-decompile.c> <new-decompile.c>"
        )
        sys.exit(2)
    sys.exit(main(sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4]))
