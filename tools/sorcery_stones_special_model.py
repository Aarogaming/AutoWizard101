"""Independent model of Sorcery Stones matching with special stones (offline).

Written separately from the native simulator (SorceryStonesChains) to cross-check it. Rules follow the official
player's guide ("Sorcery Stones continued"): a pinwheel (P) or jewel (J) is wild; for each colour, a maximal run
of that colour or wild stones matches when it is 3+ long and holds at least one stone of the colour; a matched
jewel also destroys every stone of that colour. After each wave all stones fall. A line of 3+ wild stones has no
documented outcome, so cases that produce one are excluded. Bombs are not modelled (their reach is undocumented).

Usage: python tools/sorcery_stones_special_model.py <out.json> [--seed N] [--cases N]
"""

import argparse
import json
import random


def is_wild(v):
    return v in ("P", "J")


def color(v):
    return v if isinstance(v, int) and v > 0 else 0


def lines(board):
    """(marked cells, saw an all-wild run of 3+)."""
    height, width = len(board), len(board[0])
    marked, jewel_colors, wild3 = set(), set(), False
    seqs = [[(r, c) for c in range(width)] for r in range(height)]
    seqs += [[(r, c) for r in range(height)] for c in range(width)]
    for seq in seqs:
        run = 0
        for r, c in seq:
            run = run + 1 if is_wild(board[r][c]) else 0
            wild3 = wild3 or run >= 3
        for col in {color(board[r][c]) for r, c in seq} - {0}:
            i = 0
            while i < len(seq):
                j, own, jewel = i, 0, False
                while j < len(seq):
                    v = board[seq[j][0]][seq[j][1]]
                    if color(v) == col:
                        own += 1
                    elif not is_wild(v):
                        break
                    jewel = jewel or v == "J"
                    j += 1
                if j - i >= 3 and own > 0:
                    marked |= set(seq[i:j])
                    if jewel:
                        jewel_colors.add(col)
                i = j if j > i else i + 1
    for col in jewel_colors:
        for r in range(height):
            for c in range(width):
                if color(board[r][c]) == col:
                    marked.add((r, c))
    return marked, wild3


def resolve(board):
    """(final board, waves, value, uncertain); value = sum of stones x 2^(wave-1)."""
    board = [row[:] for row in board]
    height, width = len(board), len(board[0])
    waves = value = 0
    while True:
        marked, wild3 = lines(board)
        if not marked:
            return board, waves, value, wild3
        waves += 1
        value += len(marked) << (waves - 1)
        for r, c in marked:
            board[r][c] = 0
        if wild3:
            return board, waves, value, True
        for c in range(width):
            stack = [board[r][c] for r in range(height) if board[r][c] != 0]
            stack = [0] * (height - len(stack)) + stack
            for r in range(height):
                board[r][c] = stack[r]


def encode(v):
    return v if is_wild(v) else str(v)


def generate(seed, count, height=8, width=6):
    rng = random.Random(seed)
    cases, tries = [], 0
    while len(cases) < count and tries < 200000:
        tries += 1
        board = [[0] * width for _ in range(height)]
        for c in range(width):
            for r in range(height - rng.randint(3, 7), height):
                x = rng.random()
                board[r][c] = (
                    "P" if x < 0.05 else "J" if x < 0.09 else rng.randint(1, 4)
                )
        marked, wild3 = lines(board)
        if marked or wild3:
            continue
        swaps = [
            (r, c)
            for r in range(height)
            for c in range(width - 1)
            if board[r][c] != 0
            and board[r][c + 1] != 0
            and board[r][c] != board[r][c + 1]
        ]
        rng.shuffle(swaps)
        for r, c in swaps[:3]:
            swapped = [row[:] for row in board]
            swapped[r][c], swapped[r][c + 1] = swapped[r][c + 1], swapped[r][c]
            final, waves, value, uncertain = resolve(swapped)
            if uncertain:
                continue
            cases.append(
                {
                    "board": ["".join(encode(v) for v in row) for row in board],
                    "row": r,
                    "column": c,
                    "waves": waves,
                    "value": value,
                    "final": ["".join(encode(v) for v in row) for row in final],
                }
            )
    return cases[:count]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out")
    parser.add_argument("--seed", type=int, default=2026)
    parser.add_argument("--cases", type=int, default=400)
    args = parser.parse_args()
    cases = generate(args.seed, args.cases)
    with open(args.out, "w", encoding="utf-8") as handle:
        json.dump(cases, handle, indent=0)
    print(len(cases), "cases")


if __name__ == "__main__":
    main()
