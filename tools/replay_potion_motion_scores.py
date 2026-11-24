"""Compare saved Potion Motion HUD samples with the pinned match rules."""

from __future__ import annotations

import argparse
import hashlib
import json
from math import isfinite
from pathlib import Path

from potion_motion_board import PotionMotionBoard

SINGLE_GROUP_POINTS = {3: 30, 4: 60, 5: 100}
BUCKET_POINTS = 750
REVIEWED_COLORS = {"red", "orange", "yellow", "clover", "green", "cyan"}


def integer(value, minimum: int, maximum: int) -> bool:
    return type(value) is int and minimum <= value <= maximum


def review_receipt(receipt: dict) -> list[dict]:
    """Review settled slides, including the prefix of an explicitly partial visit."""
    slides = receipt.get("slides")
    if not (
        receipt.get("verified") is True
        and receipt.get("naturalEnd") == "PotionMotionRewards"
        and isinstance(slides, list)
        and slides
    ):
        raise ValueError("Expected a verified visit with settled slide evidence.")
    attempts = receipt.get("attemptedDrags")
    partial = receipt.get("allSlidesVerified") is False
    expected = len(slides) + int(partial)
    if not integer(attempts, expected, expected):
        raise ValueError("Unexpected gap in settled slide receipts.")

    rows = []
    last_observed = -1
    last_score = 0
    for slide in slides:
        if not isinstance(slide, dict) or not isinstance(slide.get("Move"), dict):
            raise ValueError("A slide is missing its recorded move.")
        move = slide.get("Move", {})
        cells = move.get("MatchedCellCount")
        dispatched = slide.get("Dispatched")
        observed = slide.get("Observed")
        before, after = slide.get("BeforeScore"), slide.get("AfterScore")
        level = slide.get("Level")
        if not (
            move.get("AllowWrapping") is True
            and move.get("MoveType") in ("row", "column")
            and integer(cells, 3, 42)
            and integer(before, last_score, 99_999_999)
            and integer(after, before + 1, 99_999_999)
            and integer(level, 1, 100)
            and type(dispatched) in (int, float)
            and type(observed) in (int, float)
            and isfinite(dispatched)
            and isfinite(observed)
            and last_observed < dispatched < observed
        ):
            raise ValueError("A slide is malformed, out of order, or unverified.")
        # A total of six or more might be multiple initial groups. The saved
        # receipt does not identify their individual sizes or later refills.
        points = SINGLE_GROUP_POINTS.get(cells)
        rows.append(
            {
                "matched_cells": cells,
                "visible_level": level,
                "before_score": before,
                "first_hud_score": after,
                "predicted_single_group_points": points,
                "first_hud_delta": after - before,
                "next_before_delta": None,
                "next_before_matches_prediction": None,
            }
        )
        last_observed, last_score = observed, after

    for row, following in zip(rows, rows[1:]):
        delta = following["before_score"] - row["before_score"]
        row["next_before_delta"] = delta
        if row["predicted_single_group_points"] is not None:
            row["next_before_matches_prediction"] = (
                delta == row["predicted_single_group_points"]
            )
    return rows


def review_terminal_hud(receipt: dict) -> dict | None:
    """Summarize repeated footer values without settling the final board."""
    if receipt.get("allSlidesVerified") is not False:
        return None
    delivery = receipt.get("receipt")
    baseline = receipt.get("lastDragBaseline")
    samples = receipt.get("lastDragEvidence")
    dispatched = receipt.get("dispatched")
    last_settled = receipt["slides"][-1]
    if not (
        isinstance(delivery, dict)
        and delivery.get("Accepted") is True
        and delivery.get("InputReleased") is True
        and isinstance(baseline, dict)
        and integer(baseline.get("Score"), last_settled["AfterScore"], 99_999_999)
        and isinstance(samples, list)
        and 2 <= len(samples) <= 32
        and valid_stamp(baseline.get("Stamp"))
        and valid_stamp(dispatched)
        and last_settled["Observed"] < baseline["Stamp"] < dispatched
    ):
        return None

    value: tuple[int, int] | None = None
    matches = 0
    previous_stamp = dispatched
    for sample in samples:
        if not isinstance(sample, dict):
            return None
        frame = sample.get("frame")
        if frame is None:
            continue
        if not isinstance(frame, dict):
            return None
        stamp, checked = frame.get("Stamp"), sample.get("CheckedMs")
        score, level = frame.get("Score"), frame.get("Level")
        if not (
            valid_stamp(stamp)
            and valid_stamp(checked)
            and previous_stamp < stamp <= checked <= stamp + 300
            and integer(score, baseline["Score"] + 1, 99_999_999)
            and integer(level, last_settled["Level"], 100)
        ):
            return None
        previous_stamp = stamp
        if value is not None and value != (score, level):
            return None
        value = (score, level)
        matches += 1

    if value is None or matches < 2:
        return None
    score, level = value
    return {
        "before_score": baseline["Score"],
        "observed_score": score,
        "observed_level": level,
        "matching_fresh_samples": matches,
        "settled_board_verified": False,
    }


def valid_stamp(value) -> bool:
    return type(value) in (int, float) and 0 <= value <= 2**53 - 1


def review_transition(frame: dict) -> dict:
    level, score = frame.get("observed_level"), frame.get("observed_score")
    palette = frame.get("palette_rows")
    if not (
        integer(level, 2, 100)
        and integer(score, 0, 99_999_999)
        and isinstance(frame.get("source"), str)
        and frame["source"]
        and isinstance(palette, list)
        and len(palette) == 6
        and all(isinstance(row, list) and len(row) == 7 for row in palette)
    ):
        raise ValueError("Expected an annotated transition with a 6 × 7 palette.")
    unresolved = sum(
        not isinstance(cell, str) or cell not in REVIEWED_COLORS
        for row in palette
        for cell in row
    )
    return {
        "source": frame["source"],
        "visible_level": level,
        "visible_score": score,
        "visible_score_reaches_nominal_bucket": score >= (level - 1) * BUCKET_POINTS,
        "unresolved_cells": unresolved,
        "settled_board_verified": False,
    }


def known_palette(rows) -> bool:
    return (
        isinstance(rows, list)
        and len(rows) == 6
        and all(
            isinstance(row, list)
            and len(row) == 7
            and all(isinstance(cell, str) and cell in REVIEWED_COLORS for cell in row)
            for row in rows
        )
    )


def replay_refills(rows: list, waves: list) -> tuple[list, list[int]] | None:
    """Replay one observed component per refill. Plain columns require a unique group."""
    if (
        not known_palette(rows)
        or not isinstance(waves, list)
        or not 1 <= len(waves) <= 16
    ):
        return None
    board = PotionMotionBoard(rows)
    awards = []
    for wave in waves:
        groups = board.find_connected_groups()
        if isinstance(wave, dict):
            cells = wave.get("cells")
            if (
                not isinstance(cells, list)
                or not 3 <= len(cells) <= board.rows * board.cols
            ):
                return None
            if any(
                not isinstance(cell, list)
                or len(cell) != 2
                or not integer(cell[0], 0, board.rows - 1)
                or not integer(cell[1], 0, board.cols - 1)
                for cell in cells
            ):
                return None
            selected = sorted(map(tuple, cells))
            group = next((group for group in groups if sorted(group) == selected), None)
            columns = wave.get("refills")
        else:
            group = groups[0] if len(groups) == 1 else None
            columns = wave
        if group is None or not isinstance(columns, list) or len(columns) != board.cols:
            return None
        cleared = set(group)
        settled_columns = []
        for col, refill in enumerate(columns):
            survivors = [
                board.get_cell(row, col)
                for row in range(board.rows)
                if (row, col) not in cleared
            ]
            if (
                not isinstance(refill, list)
                or len(refill) != board.rows - len(survivors)
                or any(
                    not isinstance(tile, str) or tile not in REVIEWED_COLORS
                    for tile in refill
                )
            ):
                return None
            settled_columns.append(refill + survivors)
        awards.append(SINGLE_GROUP_POINTS.get(len(group), 25 * len(group)))
        board = PotionMotionBoard([list(row) for row in zip(*settled_columns)])
    return None if board.find_connected_groups() else (board.to_list(), awards)


def review_cascade(trace: dict) -> dict:
    """Compare a bounded refill replay with two independently annotated settled reads."""
    if not isinstance(trace, dict):
        raise ValueError("Expected an annotated cascade object.")
    before, interim = trace.get("before_score"), trace.get("first_hud_score")
    old_level = trace.get("before_level")
    if not (
        integer(before, 0, 99_999_999)
        and integer(interim, before, 99_999_999)
        and integer(old_level, 1, 100)
    ):
        raise ValueError("Expected a bounded baseline and interim HUD read.")
    result = {
        "first_hud_score": interim,
        "first_hud_crossed_bucket": interim // BUCKET_POINTS != before // BUCKET_POINTS,
        "component_awards": None,
        "expected_settled_score": None,
        "expected_level": None,
        "settled_board_verified": False,
        "reason": "missing-or-inconsistent-refills",
    }
    replay = replay_refills(trace.get("after_shift"), trace.get("refills"))
    if replay is None:
        return result
    board, awards = replay
    score = before + sum(awards)
    result.update(component_awards=awards, expected_settled_score=score)
    # In this bounded replay each award can cross at most one bucket. Wider
    # awards would need the observed engine processing order to prove the level.
    if any(award >= BUCKET_POINTS for award in awards) or score > 99_999_999:
        return dict(result, reason="level-transition-outside-replay-scope")
    level = old_level + score // BUCKET_POINTS - before // BUCKET_POINTS
    if level > 100:
        return dict(result, reason="level-transition-outside-replay-scope")
    result.update(expected_level=level, reason="settled-observations-unverified")
    samples = trace.get("settled")
    if interim > score or not isinstance(samples, list) or len(samples) != 2:
        return result
    for sample in samples:
        if not (
            isinstance(sample, dict)
            and isinstance(sample.get("source"), str)
            and bool(sample["source"])
            and integer(sample.get("observed_ms"), 0, 2**53 - 1)
            and sample.get("palette_rows") == board
            and type(sample.get("score")) is int
            and sample["score"] == score
            and type(sample.get("level")) is int
            and sample["level"] == level
        ):
            return result
    first, second = samples
    if (
        first["source"] == second["source"]
        or not 60 <= second["observed_ms"] - first["observed_ms"] <= 300
    ):
        return result
    return dict(
        result, settled_board_verified=True, reason="settled-observations-match"
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("receipts", metavar="DRAG_JSON", type=Path, nargs="*")
    parser.add_argument("--transitions", type=Path)
    parser.add_argument("--cascades", type=Path)
    args = parser.parse_args()
    if not args.receipts and args.cascades is None:
        parser.error("Supply saved drag receipts or a cascade replay.")
    paths = {path.parent.resolve(): path for path in args.receipts}
    frames = (
        json.loads(args.transitions.read_text(encoding="utf-8"))["frames"]
        if args.transitions
        else []
    )
    runs = []
    for path in paths.values():
        raw = path.read_bytes()
        receipt = json.loads(raw)
        slides = review_receipt(receipt)
        runs.append(
            {
                "source": path.as_posix(),
                "sha256": hashlib.sha256(raw).hexdigest(),
                "slides": slides,
                "terminal_hud": review_terminal_hud(receipt),
                "transitions": [
                    review_transition(frame)
                    for frame in frames
                    if Path(frame["source"]).parent.resolve() == path.parent.resolve()
                ],
            }
        )
    report = {"kind": "potion-motion-score-replay-v1", "runs": runs}
    if args.cascades is not None:
        traces = json.loads(args.cascades.read_text(encoding="utf-8"))["cascades"]
        if not isinstance(traces, list) or not 1 <= len(traces) <= 100:
            raise ValueError("Expected one to 100 bounded cascade replays.")
        report["cascades"] = [review_cascade(trace) for trace in traces]
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
