import struct
import sys
from pathlib import Path
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from w101_minigame_evidence import (
    MINIGAME_SCORE_XOR_MASK,
    decode_minigame_score,
    decode_thresholds,
    encode_minigame_score,
    score_tier,
)


def field(key, data):
    return struct.pack("<II", (8 + len(data)) * 8, key) + data


def record(kind, *fields):
    payload = b"".join(fields)
    return struct.pack("<II", kind, (4 + len(payload)) * 8) + payload


def text(value):
    raw = value.encode("ascii")
    return bytes([2 * len(raw)]) + raw


def config(scores, record_count=2):
    tables = b"\x18" + b"".join(text(f"Table{i}") for i in range(1, 13))
    game = record(
        0x42D664B2,
        field(0x665CD49C, text("testgame")),
        field(0x6663A4D7, text("zone")),
        field(0x9274CCEB, b"\x00"),
        field(0x6ABA06F6, b"\x18" + struct.pack("<12I", *scores)),
        field(0x99207788, tables),
    )
    return b"BINd\x07\0\0\0" + record(
        0x180191EC, field(0xAE9450FD, bytes([record_count]) + game)
    )


class MinigameEvidenceTests(unittest.TestCase):
    def test_score_uses_highest_tier_met_including_equality(self):
        game = decode_thresholds(config(range(100, 1300, 100)))["testgame"]
        self.assertIsNone(score_tier(game, 99))
        for index, end in enumerate(game["thresholds"], 1):
            with self.subTest(end=end):
                self.assertEqual(
                    {"tier": index, "table": f"Table{index}"}, score_tier(game, end)
                )
                self.assertEqual(index, score_tier(game, end + 1)["tier"])
        self.assertEqual(12, score_tier(game, 9_000)["tier"])

    def test_declared_sizes_and_order_must_agree(self):
        data = config(range(1, 13))
        for bad in (
            data[:-1],
            data + b"\0",
            config([1] * 12),
            config(range(1, 13), record_count=4),
        ):
            with self.subTest(bad=bad[:16]), self.assertRaises(ValueError):
                decode_thresholds(bad)

    def test_minigame_score_xor_deobfuscation_roundtrip(self):
        # 0x54545454 is the initial DLL memory canary across all minigame DLLs
        self.assertEqual(0, decode_minigame_score(MINIGAME_SCORE_XOR_MASK))
        self.assertEqual(MINIGAME_SCORE_XOR_MASK, encode_minigame_score(0))

        test_scores = [0, 1, 10, 42, 100, 500, 1337, 25000, 999999, 10000000]
        for score in test_scores:
            with self.subTest(score=score):
                encoded = encode_minigame_score(score)
                decoded = decode_minigame_score(encoded)
                self.assertEqual(score, decoded)
