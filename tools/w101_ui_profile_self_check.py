"""The "--verify-ui" startup step: offline structural self-check of the UI-tree module's
reviewed-build profile table in w101_ui_tree.py, plus a cross-language drift guard against
the equivalent reviewed-hash list on the C# side (W101BuildHashCheck.cs).

Like w101_layout_self_check.py, this checks configuration, not live memory: it needs no
attached process, window or game input, and is meant to run unconditionally at startup.

Two allowlists of "builds this checkout has reviewed" exist for historical reasons: the
Python UI-tree reader's profile_for() (root-hook byte signature + control-tree root per
build) and the C# W101BuildHashCheck's ReviewedBuilds (the --check-hash step). They are
meant to describe the same three builds. Nothing enforces that today except this check --
if someone updates one list when reviewing a new build and forgets the other, the two
"reviewed" answers silently disagree, which is exactly the kind of drift this whole
future-proofing effort exists to catch before it reaches a live session.
"""

from __future__ import annotations

import re
from dataclasses import dataclass
from pathlib import Path

import w101_ui_tree as ui_tree

VERSION = "w101-ui-profile-self-check-v1"

_HASH_RE = re.compile(r'"([0-9a-fA-F]{64})"')


@dataclass(frozen=True)
class ProfileIssue:
    reason: str
    detail: str


def known_image_hashes() -> set[str]:
    """Every image hash w101_ui_tree.py's profile_for() is known to accept, read from its
    own public constants rather than re-declared here."""

    return {
        ui_tree.CURRENT_IMAGE_SHA256.lower(),
        ui_tree.ARCHIVED_LAYOUT_IMAGE_SHA256.lower(),
        ui_tree.REVIEWED_BUILD_20261118_SHA256.lower(),
        ui_tree.OWNER_ACCEPTED_BUILD_20261124_SHA256.lower(),
    }


def check_profiles() -> list[ProfileIssue]:
    """Structural issues in the Python side's own profile table: every known hash must
    resolve through profile_for() without raising, with a non-empty root-hook pattern,
    and distinct hashes should not silently share one identical root-hook pattern unless
    they are meant to (CURRENT_IMAGE_SHA256 and REVIEWED_BUILD_20261118_SHA256 are
    documented as sharing the r13-current profile; anything else sharing a pattern is
    unexpected)."""

    issues: list[ProfileIssue] = []
    by_pattern: dict[bytes, list[str]] = {}
    for name, image_hash in (
        ("CURRENT_IMAGE_SHA256", ui_tree.CURRENT_IMAGE_SHA256),
        ("ARCHIVED_LAYOUT_IMAGE_SHA256", ui_tree.ARCHIVED_LAYOUT_IMAGE_SHA256),
        ("REVIEWED_BUILD_20261118_SHA256", ui_tree.REVIEWED_BUILD_20261118_SHA256),
        (
            "OWNER_ACCEPTED_BUILD_20261124_SHA256",
            ui_tree.OWNER_ACCEPTED_BUILD_20261124_SHA256,
        ),
    ):
        try:
            profile_name, pattern, control_count = ui_tree.profile_for(image_hash)
        except ui_tree.UiCompatibilityError as error:
            issues.append(ProfileIssue("known-hash-rejected", f"{name}: {error}"))
            continue
        if not pattern:
            issues.append(
                ProfileIssue("empty-root-pattern", f"{name} -> {profile_name}")
            )
        if control_count <= 0:
            issues.append(
                ProfileIssue("non-positive-control-count", f"{name} -> {control_count}")
            )
        by_pattern.setdefault(pattern, []).append(name)
    expected_shared = {
        "CURRENT_IMAGE_SHA256",
        "REVIEWED_BUILD_20261118_SHA256",
        "OWNER_ACCEPTED_BUILD_20261124_SHA256",
    }
    for pattern, names in by_pattern.items():
        if len(names) > 1 and set(names) != expected_shared:
            issues.append(
                ProfileIssue(
                    "unexpected-shared-root-pattern",
                    f"{sorted(names)} share one pattern",
                )
            )
    return issues


def check_cross_language_drift(csharp_path: Path | None = None) -> list[ProfileIssue]:
    """Do the Python and C# reviewed-build allowlists currently agree on the same set of
    hashes? Reads the C# file as plain text (no cross-language import is possible) and
    compares the hash literals it declares against known_image_hashes()."""

    if csharp_path is None:
        csharp_path = (
            Path(__file__).resolve().parents[1]
            / "ProjectMaelstrom"
            / "ProjectMaelstrom"
            / "Utilities"
            / "W101BuildHashCheck.cs"
        )
    if not csharp_path.exists():
        return [ProfileIssue("csharp-allowlist-missing", str(csharp_path))]
    text = csharp_path.read_text(encoding="utf-8")
    csharp_hashes = {match.lower() for match in _HASH_RE.findall(text)}
    python_hashes = known_image_hashes()
    issues: list[ProfileIssue] = []
    only_python = python_hashes - csharp_hashes
    only_csharp = csharp_hashes - python_hashes
    if only_python:
        issues.append(
            ProfileIssue(
                "missing-from-csharp-allowlist", ", ".join(sorted(only_python))
            )
        )
    if only_csharp:
        issues.append(
            ProfileIssue(
                "missing-from-python-allowlist", ", ".join(sorted(only_csharp))
            )
        )
    return issues


def main() -> int:
    issues = check_profiles() + check_cross_language_drift()
    if not issues:
        print("w101 UI profile table and cross-language allowlist: ok")
        return 0
    for issue in issues:
        print(f"{issue.reason}: {issue.detail}")
    return 1


if __name__ == "__main__":
    import sys

    sys.exit(main())
