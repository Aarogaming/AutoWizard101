#!/usr/bin/env python
"""pack_authoring_flow.py — G11: one navigable authoring flow over the existing pack tools.

Thin delegation only (no new pack logic): create a draft, run the acceptance gates, and
print the next step. The full flow map lives in docs/AUTHORING_FLOW.md.

Usage:
  python tools/pack_authoring_flow.py new <pack_id> <title> <game_id> [--library DIR]
  python tools/pack_authoring_flow.py check <pack_dir> [--expect expected.json]
  python tools/pack_authoring_flow.py guide

Offline and read-only except `new`, which writes an immutable draft version into the library.
Live qualification (gate G4) always requires the owner's bounded live scope; this tool never
attaches, captures or dispatches.
"""

from __future__ import annotations

import argparse
import sys
from pathlib import Path

from game_packs import PackError, new_pack, save_pack

FLOW_STEPS = [
    (
        "1. Game library",
        "list/open packs",
        "Maelstrom.exe -> Game Pack Workshop, or tools/create_game_pack.py",
    ),
    (
        "2. Attach/observe",
        "verify target identity (live, owner scope)",
        "native W101Adapter.Attach / Wizwalker observe",
    ),
    (
        "3. Record",
        "bounded session capture (live, owner scope)",
        "native recording; saved session.json + events.jsonl",
    ),
    (
        "4. Review/label",
        "teach states from saved evidence",
        "Workshop review, tools/replay_session.py",
    ),
    (
        "5. Draft pack",
        "author actions/skills as data",
        "Workshop rule editor, tools/create_game_pack.py",
    ),
    (
        "6. Test on a separate session",
        "offline acceptance gates G1-G3",
        "tools/pack_authoring_flow.py check <pack_dir>",
    ),
    (
        "7. Inspect results",
        "replay evidence + gate report",
        "Workshop report view, tools/evaluate_game_pack.py",
    ),
    (
        "8. Live qualification",
        "gate G4 (live, owner scope)",
        "coordinator-gated bounded run; never automatic",
    ),
]


def print_guide() -> None:
    print(
        "Maelstrom authoring flow (data-only packs; live steps need the owner's bounded scope):"
    )
    for step, what, surface in FLOW_STEPS:
        print(f"  {step:32s} {what:48s} {surface}")
    print(
        "Next after a passing offline check: package the draft (PACKAGING.md) or request a live G4 run."
    )


def cmd_new(args: argparse.Namespace) -> int:
    try:
        path = save_pack(new_pack(args.pack_id, args.title, args.game_id), args.library)
    except PackError as error:
        print("ERROR: " + str(error), file=sys.stderr)
        return 2
    print(f"Draft saved: {path}")
    print(
        "Next: add actions/skills in the Workshop (data only), attach a recorded session,"
    )
    print(f'then run: python tools/pack_authoring_flow.py check "{path}"')
    return 0


def cmd_check(args: argparse.Namespace) -> int:
    from check_core_pack_contract_gates import main as gate_main

    argv = [str(args.pack_dir)]
    if args.expect is not None:
        argv += ["--expect", str(args.expect)]
    code = gate_main(argv)
    if code == 0:
        print(
            "Offline gates passed. Next: inspect the replay evidence, then request a live G4"
        )
        print("qualification run (owner scope) or package the draft per PACKAGING.md.")
    else:
        print(
            "Offline gates failed. Fix the FAIL stages above (pack schema, expected proposals"
        )
        print("or session evidence) and re-run this check; no live step is implied.")
    return code


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    new = sub.add_parser("new", help="create an immutable draft pack version")
    new.add_argument("pack_id")
    new.add_argument("title")
    new.add_argument("game_id")
    new.add_argument("--library", default=".local/game-packs")
    check = sub.add_parser("check", help="run the offline acceptance gates for a pack")
    check.add_argument("pack_dir", type=Path)
    check.add_argument("--expect", type=Path)
    sub.add_parser("guide", help="print the authoring flow map")
    args = parser.parse_args(argv)
    if args.command == "new":
        return cmd_new(args)
    if args.command == "check":
        return cmd_check(args)
    print_guide()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
