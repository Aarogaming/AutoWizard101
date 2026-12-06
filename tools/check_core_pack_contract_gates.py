#!/usr/bin/env python
"""check_core_pack_contract_gates.py — run the CORE-PACK-CONTRACTS-02 (G2) 4-stage acceptance
gates offline for a pack. Read-only (no live, no mutation). Stages 1–3 offline; stage 4
prints a skip note (live qualification requires the owner's bounded live scope).
Usage: python tools/check_core_pack_contract_gates.py <pack_dir> [--expect <expected.json>]
"""

import argparse
from pathlib import Path

from evaluate_game_pack import evaluate
from game_packs import load_pack


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pack_dir", type=Path)
    parser.add_argument("--expect", type=Path)
    args = parser.parse_args(argv)

    gates = []
    try:
        pack = load_pack(args.pack_dir)
    except (OSError, ValueError) as error:
        print_result([("G1_static_dump_audit", False, f"pack rejected: {error}")])
        return 1
    gates.append(
        (
            "G1_static_dump_audit",
            True,
            f"pack.json valid (schema {pack['schema_version']})",
        )
    )

    session = args.pack_dir / "session.json"
    sessions = sorted((args.pack_dir / "sessions").glob("*.json"))
    if sessions:
        session = sessions[0]
    elif not session.is_file():
        session = None
    comparison = ("G2_synthetic_fixture_tests", None, "no expected proposals supplied")
    replay = ("G3_recorded_replay", None, "no session found")
    try:
        if session is None and args.expect is not None:
            raise ValueError("expected proposals require a replay session")
        if session is not None:
            report = evaluate(args.pack_dir, session, expected_path=args.expect)
            matches = report.get("expectations")
            if matches is not None:
                comparison = (
                    "G2_synthetic_fixture_tests",
                    matches["passed"],
                    f"{len(matches['actual'])} actual, {len(matches['expected'])} expected proposals",
                )
            replay = (
                "G3_recorded_replay",
                matches is None or matches["passed"],
                f"{session.name}: {report['observations']} observations, {report['dispatches']} dispatches",
            )
    except (OSError, ValueError) as error:
        replay = ("G3_recorded_replay", False, f"replay rejected: {error}")
        if args.expect is not None:
            comparison = ("G2_synthetic_fixture_tests", None, "replay rejected")
    gates.extend((comparison, replay))
    gates.append(("G4_live_qualification", None, "requires a separate live run"))
    print_result(gates)
    return 1 if any(result is False for _, result, _ in gates) else 0


def print_result(gates):
    for name, ok, note in gates:
        mark = {True: "PASS", False: "FAIL", None: "SKIP"}[ok]
        print(f"{name:28s} {mark}  {note}")


if __name__ == "__main__":
    raise SystemExit(main())
