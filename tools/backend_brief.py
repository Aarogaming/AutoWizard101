#!/usr/bin/env python
"""backend_brief.py — concise, qualified context read from the backend registry.

Use before building: this is the reference for the current build, workspace, profile and
last observation. All reads go through backend_context.context() (qualification-gated);
nothing is inferred or hardcoded beyond labels.
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path

from backend_context import context


def brief(path: Path) -> dict:
    def get(key, default="<unknown>"):
        return context(key, default=default, path=path)

    return {
        "game": "w101",
        "client_build": get("environment.client_build"),
        "client_pid": get("environment.client_pid"),
        "branch": get("environment.branch"),
        "git_head": get("environment.git_head"),
        "workspace": get("environment.workspace"),
        "python": get("environment.python"),
        "calib_games": get("environment.calib_games", default=[]),
        "last_observation": {
            "state": get("observation.state"),
            "input_count": get("observation.input_count"),
            "live_qualified": get("observation.live_qualified"),
            "cleanup_confirmed": get("observation.cleanup_confirmed"),
        },
    }


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--registry", required=True, type=Path)
    args = ap.parse_args()
    print(json.dumps(brief(args.registry), indent=2, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
