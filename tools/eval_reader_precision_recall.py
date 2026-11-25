#!/usr/bin/env python
"""eval_reader_precision_recall.py — G5 Q3: per-class precision/recall harness (skeleton).

Readers under test: w101_ui_tree / w101_pose_reader / w101_combat_reader (load via sys.path).
Golden = expected.json fixtures; predicted = the reader output for a set of frames.
Offline: use saved captures/fixtures (no live). See docs/G5_NEGATIVES_DATASET_START.md (Q2).
"""
from __future__ import annotations

import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def main() -> int:
    sys.path.insert(0, str(ROOT / "tools"))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
