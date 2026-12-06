"""Build offline reward-tier and cue references from selected installed WADs."""

from __future__ import annotations

import argparse
from bisect import bisect_right
import hashlib
import json
from pathlib import Path
import re
import struct
import zlib

from w101_card_catalog import PROPERTY, directory, inflate, string, take

CONFIG = "MinigameConfig.xml"
LANGUAGE = "Locale/en-US/MinigamesCommon.lang"
SIGIL = "StateData/MinigameSigilStates.xml"
HOST_INTERFACE = "Scripts/API/MinigameInterface.lua"
HOST_TEMPLATE = "Scripts/API/MinigameTemplate.lua"
ROOT_MEMBERS = {
    member.casefold()
    for member in (CONFIG, LANGUAGE, SIGIL, HOST_INTERFACE, HOST_TEMPLATE)
}
ASSET_ARCHIVES = (
    "ThePhantomZoneWorld-concentration.wad",
    "ThePhantomZoneWorld-PotionMotion.wad",
)
SCORE_BOUNDARIES = struct.Struct("<12I")
MEMBER_LIMIT = 4 * 1024 * 1024
ARCHIVE_BUDGET = 32 * 1024 * 1024

# Grounded in all 6 decompiled minigame DLLs (MG_CatchAKey.dll, MG_LavaLock.dll,
# MG_PicturePuzzle.dll, MG_Shockalock.dll, MG_Dueling_Diego.dll, MG_HotShots.dll):
# Memory score values are obfuscated with a byte-swapped XOR 0x54 mask.
# Initial canary is 0x54545454 (decodes to 0).
MINIGAME_SCORE_XOR_MASK = 0x54545454


def decode_minigame_score(raw: int) -> int:
    """De-obfuscate raw 32-bit score from minigame DLL memory.

    Matches KeyCatcher::vfunction8, PicturePuzzle, Shockalock, LavaLock,
    and Dueling Diego score de-obfuscation assembly.
    """
    b0 = raw & 0xFF
    b1 = (raw >> 8) & 0xFF
    b2 = (raw >> 16) & 0xFF
    b3 = (raw >> 24) & 0xFF
    return (((b1 ^ 0x54) << 8 | (b0 ^ 0x54)) << 8 | (b2 ^ 0x54)) << 8 | (b3 ^ 0x54)


def encode_minigame_score(score: int) -> int:
    """Obfuscate integer score into raw 32-bit integer matching minigame memory."""
    s_b3 = (score >> 24) & 0xFF
    s_b2 = (score >> 16) & 0xFF
    s_b1 = (score >> 8) & 0xFF
    s_b0 = score & 0xFF
    b1 = s_b3 ^ 0x54
    b0 = s_b2 ^ 0x54
    b2 = s_b1 ^ 0x54
    b3 = s_b0 ^ 0x54
    return b0 | (b1 << 8) | (b2 << 16) | (b3 << 24)


def properties(blob, offset, bound):
    if offset + PROPERTY.size > bound:
        raise ValueError("truncated minigame object")
    kind, bits = PROPERTY.unpack_from(blob, offset)
    end = offset + 4 + bits // 8
    if bits % 8 or not offset + PROPERTY.size <= end <= bound:
        raise ValueError("invalid minigame object size")
    cursor = offset + PROPERTY.size
    fields = {}
    while cursor < end:
        if cursor + PROPERTY.size > end:
            raise ValueError("truncated minigame field")
        size_bits, key = PROPERTY.unpack_from(blob, cursor)
        next_field = cursor + size_bits // 8
        if (
            size_bits % 8
            or not cursor + PROPERTY.size <= next_field <= end
            or key in fields
        ):
            raise ValueError("invalid or duplicate minigame field")
        fields[key] = blob[cursor + PROPERTY.size : next_field]
        cursor = next_field
    return kind, fields, end


def names(blob):
    if not blob or blob[0] != 24:
        raise ValueError("invalid reward name count")
    entries = []
    cursor = 1
    while cursor < len(blob):
        width = 4 if blob[cursor] & 1 else 1
        extent = (
            cursor
            + width
            + (int.from_bytes(blob[cursor : cursor + width], "little") >> 1)
        )
        label = string(blob[cursor:extent])
        if label is None:
            raise ValueError("invalid reward name")
        entries.append(label)
        cursor = extent
    if len(entries) != 12:
        raise ValueError("incorrect reward array length")
    return entries


def decode_thresholds(blob):
    if len(blob) > 65536 or blob[:8] != b"BINd\x07\0\0\0":
        raise ValueError("unsupported minigame config")
    kind, root, end = properties(blob, 8, len(blob))
    if kind != 0x180191EC or end != len(blob) or root.keys() != {0xAE9450FD}:
        raise ValueError("unexpected minigame config schema")
    records = root[0xAE9450FD]
    if not records or records[0] < 2 or records[0] % 2 or records[0] > 64:
        raise ValueError("invalid minigame config record count")
    cursor = 1
    games = {}
    while cursor < len(records):
        kind, row, cursor = properties(records, cursor, len(records))
        if kind != 0x42D664B2 or row.keys() != {
            0x665CD49C,
            0x6663A4D7,
            0x9274CCEB,
            0x6ABA06F6,
            0x99207788,
        }:
            raise ValueError("unexpected minigame record schema")
        game_id = string(row[0x665CD49C])
        values = row[0x6ABA06F6]
        if not game_id or game_id in games or len(values) != 49 or values[0] != 24:
            raise ValueError("invalid ID or score table")
        thresholds = SCORE_BOUNDARIES.unpack_from(values, 1)
        if any(a >= b for a, b in zip(thresholds, thresholds[1:])):
            raise ValueError("unordered score table")
        games[game_id] = {
            "thresholds": list(thresholds),
            "tables": names(row[0x99207788]),
        }
    if records[0] != 2 * len(games):
        raise ValueError("incomplete minigame config")
    return games


def score_tier(game, score):
    if type(score) is not int or not 0 <= score <= 2**31 - 1:
        raise ValueError("score is outside its evidence range")
    index = bisect_right(game["thresholds"], score)
    return None if index == 0 else {"tier": index, "table": game["tables"][index - 1]}


def read_members(path, want):
    with path.open("rb") as source:
        journal, members = directory(source, path.stat().st_size, select=want)
        budget = 0
        for name, (offset, decoded, stored, compressed) in sorted(members.items()):
            budget += decoded
            if (
                budget > ARCHIVE_BUDGET
                or not 0 < decoded <= MEMBER_LIMIT
                or not 0 < stored <= MEMBER_LIMIT
            ):
                raise ValueError("minigame archive evidence exceeds its read budget")
            source.seek(offset)
            raw = take(source, stored)
            if compressed:
                raw = inflate(raw, decoded, maximum=MEMBER_LIMIT)
            yield journal, name, raw


def build(data_dir):
    result = {
        "schema_version": 1,
        "evidence": "installed-archive-reference",
        "archives": {},
        "reward_tiers": {},
    }
    for archive in ("Root.wad", *ASSET_ARCHIVES):

        def want(name):
            folded = name.casefold()
            return (
                folded in ROOT_MEMBERS
                if archive == "Root.wad"
                else folded.endswith((".wav", ".dds"))
            )

        entries = {}
        for journal, name, blob in read_members(data_dir / archive, want):
            key = name.casefold()
            if key in entries:
                raise ValueError("ambiguous archive member")
            record = {
                "member": name,
                "decoded_bytes": len(blob),
                "sha256": hashlib.sha256(blob).hexdigest(),
            }
            if key == CONFIG.casefold():
                result["reward_tiers"] = decode_thresholds(blob)
            elif key == LANGUAGE.casefold():
                text = blob.decode("utf-16")
                record["keys"] = sorted(
                    set(re.findall(r"\bMinigamesCommon_[A-Za-z0-9_]+\b", text))
                )
            elif key.endswith(".wav"):
                if blob[:4] != b"RIFF" or blob[8:12] != b"WAVE":
                    raise ValueError("invalid game sound asset")
                record["format"] = "wav"
            elif key.endswith(".dds"):
                if blob[:4] != b"DDS " or len(blob) < 128:
                    raise ValueError("invalid game texture asset")
                height, width = struct.unpack_from("<II", blob, 12)
                record.update(format="dds", width=width, height=height)
            entries[key] = record
        if not entries or archive == "Root.wad" and set(entries) != ROOT_MEMBERS:
            raise ValueError(f"required references missing from {archive}")
        result["archives"][archive] = {
            "journal_sha256": journal,
            "members": list(entries.values()),
        }
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("game_data", type=Path)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument(
        "--score", nargs=2, metavar=("GAME_ID", "SCORE"), action="append", default=[]
    )
    args = parser.parse_args()
    try:
        report = build(args.game_data)
        report["examples"] = [
            {
                "game": key,
                "score": int(score),
                "selection": score_tier(report["reward_tiers"][key], int(score)),
            }
            for key, score in args.score
        ]
        with args.output.open("x", encoding="utf-8") as out:
            json.dump(report, out, indent=2)
            out.write("\n")
    except (KeyError, OSError, ValueError, struct.error, zlib.error) as error:
        parser.exit(2, f"Could not read minigame archive evidence: {error}\n")


if __name__ == "__main__":
    main()
