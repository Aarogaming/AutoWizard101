"""Join installed Wizard101 card templates to an exact-build localization index."""

from __future__ import annotations

import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import re
import struct
import zlib

ENTRY = struct.Struct("<IIIBII")
PROPERTY = struct.Struct("<II")
MAX_MEMBER = 256 * 1024
MAX_DECODED = 128 * 1024 * 1024
SPELL_TYPES = {0x6F1DC130, 0x3C87D9BE}
SNACK_TYPES = {0x44A54A31}
SPELL_TEXT = {
    0x665CD49C: "internal_name",
    0x624F765F: "description_key",
    0x91D8BC92: "display_name_key",
    0x79563758: "school",
    0xD56E74F1: "spell_category",
}
SNACK_TEXT = {
    0x8071C6F3: "internal_name",
    0x91D8BC92: "display_name_key",
    0x915990A3: "school",
}
# Hash 0x61883165 is not a recovered KingsIsle property name (no client-side type
# list was dumped; that requires an attached, running client and is out of scope
# here). It is identified purely by its value distribution: a 4-byte field present
# on every plain spell record whose per-school mode matches Wizard101's publicly
# known base accuracy rates exactly (Storm 70, Fire 75, Ice/Myth 80, Death/Balance
# 85, Life 90, non-attack schools 100), both overall and restricted to
# spell_category == "Damage" alone. Treat this mapping as evidence-backed but
# unconfirmed against KingsIsle's own property names.
SPELL_NUMERIC = {
    0x61883165: "accuracy",
}
# A spell's effect list (0x1618D5EB) is itself a nested, recursively-framed
# property object: one leading byte (observed as exactly 2x the effect count),
# then that many back-to-back sub-objects, each sharing type_id 0x4908BC79 and
# the same ~22-field layout. Of those fields, three are evidence-identified the
# same way as SPELL_NUMERIC above (value distribution, not a recovered KI name):
# EFFECT_TYPE (an enum string: "kDamage", "kDamageOverTime",
# "kModifyOutgoingDamage", "kStun", "kInvalidSpellEffect" for tiered spells whose
# real values live in a separate per-rank template, ...), EFFECT_MAGNITUDE (a
# signed int32, -1 meaning not applicable) and EFFECT_TARGET (an enum string:
# "kEnemySingle", "kFriendlySingle", "kEnemyTeam", "kSelf", "kBoth"). Cross-checked
# against public knowledge of named spells: Fireblade -> kModifyOutgoingDamage
# magnitude 35 (its well-known +35% blade), Scald -> kDamageOverTime magnitude 525
# (its well-known 525 total damage-over-time), Frostbite -> kDamage 80 plus
# kDamageOverTime 495 (its known immediate-plus-DoT split). Verified structurally
# over the entire installed archive: all 18,611 plain spell and treasure-card
# records parse to the exact end of their effect-list bytes with zero failures.
# The remaining ~19 fields per effect (duration, chance, secondary magnitude,
# conditional-effect strings, ...) are not yet identified and are left out.
EFFECT_LIST_HASH = 0x1618D5EB
EFFECT_TYPE_HASH = 0x99AD0DBF
EFFECT_MAGNITUDE_HASH = 0x15556D18
EFFECT_TARGET_HASH = 0x9290746B
LOCALIZATION_KEY = re.compile(r"(Spell|Spells|TieredSpells|PetSnacks)_(\d{8})")


def take(stream, size):
    data = stream.read(size)
    if len(data) != size:
        raise ValueError("truncated archive")
    return data


def inflate(data, size):
    if not 0 < size <= MAX_MEMBER:
        raise ValueError("decoded member exceeds budget")
    decoder = zlib.decompressobj()
    result = decoder.decompress(data, size + 1)
    if len(result) != size or not decoder.eof or decoder.unused_data:
        raise ValueError("compressed member length mismatch")
    return result


def directory(stream, archive_bytes):
    """Read the journal once. Only catalog member records survive the scan."""
    digest = hashlib.sha256()

    def journal(size):
        if stream.tell() + size > 32 * 1024 * 1024:
            raise ValueError("archive directory exceeds budget")
        data = take(stream, size)
        digest.update(data)
        return data

    header = journal(13)
    version, count = struct.unpack_from("<II", header, 5)
    if header[:5] != b"KIWAD" or version not in (1, 2) or not 0 < count <= 300_000:
        raise ValueError("unsupported KIWAD header")
    if version == 2:
        journal(1)
    members = {}
    for _ in range(count):
        offset, decoded, packed, compressed, _, size = ENTRY.unpack(journal(ENTRY.size))
        if not 0 < size <= 4096 or compressed not in (0, 1):
            raise ValueError("invalid archive directory record")
        raw_name = journal(size)
        if not raw_name.endswith(b"\0") or b"\0" in raw_name[:-1]:
            raise ValueError("invalid archive member name")
        name = raw_name[:-1].decode("utf-8")
        if not name.startswith(
            ("Spells/", "ObjectData/PetSnacks/")
        ) or not name.endswith(".xml"):
            continue
        stored = packed if compressed else decoded
        if name in members or offset + stored > archive_bytes:
            raise ValueError("duplicate or out-of-range catalog member")
        members[name] = (offset, decoded, stored, bool(compressed))
    if any(entry[0] < stream.tell() for entry in members.values()):
        raise ValueError("catalog member overlaps archive directory")
    return digest.hexdigest(), members


def string(data):
    if not data:
        return None
    width = 4 if data[0] & 1 else 1
    if (
        len(data) < width
        or (int.from_bytes(data[:width], "little") >> 1) != len(data) - width
    ):
        return None
    value = data[width:].decode("utf-8")
    return value if value and value.isprintable() else None


def decode_effects(blob):
    """Read a spell's nested effect-list field: a leading byte followed by that
    many back-to-back size-prefixed sub-objects, each walked the same way as a
    top-level BINd object's properties."""
    if not blob:
        return []
    cursor = 8
    end_of_blob = len(blob) * 8
    effects = []
    while cursor < end_of_blob:
        position = cursor // 8
        if position + PROPERTY.size > len(blob):
            raise ValueError("truncated BINd effect header")
        type_id, object_bits = PROPERTY.unpack_from(blob, position)
        header_start = (position + 4) * 8
        end = header_start + object_bits
        if not header_start + 32 <= end <= end_of_blob:
            raise ValueError("invalid BINd effect length")
        sub_cursor = header_start + 32
        effect = {}
        while sub_cursor < end:
            sub_position = (sub_cursor + 7) // 8
            value_start = sub_position + PROPERTY.size
            if value_start * 8 > end:
                raise ValueError("truncated BINd effect property")
            size, field_hash = PROPERTY.unpack_from(blob, sub_position)
            stop = sub_cursor + size
            if not value_start * 8 <= stop <= end:
                raise ValueError("invalid BINd effect property length")
            if stop % 8 == 0:
                value_bytes = blob[value_start : stop // 8]
                if field_hash == EFFECT_TYPE_HASH or field_hash == EFFECT_TARGET_HASH:
                    key = "effect_type" if field_hash == EFFECT_TYPE_HASH else "target"
                    value = string(value_bytes)
                    if value is not None:
                        effect[key] = value
                elif field_hash == EFFECT_MAGNITUDE_HASH and len(value_bytes) == 4:
                    effect["magnitude"] = struct.unpack("<i", value_bytes)[0]
            sub_cursor = stop
        if sub_cursor != end:
            raise ValueError("BINd effect object did not end on its boundary")
        effects.append(effect)
        cursor = end
    return effects


def decode_template(data, snack):
    """Read known top-level text fields from a size-prefixed BINd object."""
    if len(data) < 16 or data[:4] != b"BINd":
        raise ValueError("member is not a BINd object")
    flags = struct.unpack_from("<I", data, 4)[0]
    if flags not in (7, 15):
        raise ValueError("unsupported BINd flags")
    payload = data[8:]
    if flags & 8:
        if payload[0] == 1 and len(payload) >= 5:
            payload = inflate(payload[5:], struct.unpack_from("<I", payload, 1)[0])
        elif payload[0] == 0:
            payload = payload[1:]
        else:
            raise ValueError("invalid BINd compression header")
    if len(payload) < PROPERTY.size:
        raise ValueError("truncated BINd object")
    type_id, object_bits = PROPERTY.unpack_from(payload)
    if type_id not in (SNACK_TYPES if snack else SPELL_TYPES):
        raise ValueError("unmapped BINd template type")
    end = object_bits + 32
    if not 64 <= end <= len(payload) * 8 or (end + 7) // 8 != len(payload):
        raise ValueError("invalid BINd object length")

    cursor = 64
    result = {"serialized_type": f"{type_id:08x}"}
    names = SNACK_TEXT if snack else SPELL_TEXT
    numeric_names = {} if snack else SPELL_NUMERIC
    known = set()
    while cursor < end:
        position = (cursor + 7) // 8
        value_start = position + PROPERTY.size
        if value_start * 8 > end:
            raise ValueError("truncated BINd property")
        size, field_hash = PROPERTY.unpack_from(payload, position)
        stop = cursor + size
        if not value_start * 8 <= stop <= end:
            raise ValueError("invalid BINd property length")
        if field := names.get(field_hash):
            if field in known:
                raise ValueError("duplicate mapped BINd property")
            known.add(field)
            if stop % 8 == 0:
                value = string(payload[value_start : stop // 8])
                if value is not None:
                    result[field] = value
        elif field := numeric_names.get(field_hash):
            if field in known:
                raise ValueError("duplicate mapped BINd property")
            known.add(field)
            if stop % 8 == 0 and stop // 8 - value_start == 4:
                result[field] = struct.unpack_from("<i", payload, value_start)[0]
        elif not snack and field_hash == EFFECT_LIST_HASH:
            if "effects" in known:
                raise ValueError("duplicate mapped BINd property")
            known.add("effects")
            if stop % 8 == 0:
                result["effects"] = decode_effects(payload[value_start : stop // 8])
        cursor = stop
    return result


def join_text(key, tables):
    if match := LOCALIZATION_KEY.fullmatch(key or ""):
        table, record = match.groups()
        return tables.get(table, {}).get(record)
    return None


def build(path, localization):
    if localization.get("schemaVersion") != 1 or localization.get("locale") != "en-US":
        raise ValueError("unsupported localization index")
    tables = {}
    for name, table in localization["tables"].items():
        records = table["records"]
        rows = {row["key"]: row["text"] for row in records}
        if len(rows) != len(records):
            raise ValueError(f"duplicate localization keys in {name}")
        tables[name] = rows
    before = path.stat()
    rows = []
    issues = Counter()
    total = 0
    with path.open("rb") as stream:
        digest, members = directory(stream, before.st_size)
        if digest != localization["journalSha256"]:
            raise ValueError("archive journal differs from the localization source")
        for name, (offset, size, stored, compressed) in members.items():
            if not 0 < size <= MAX_MEMBER or not 0 < stored <= MAX_MEMBER:
                issues["member exceeds budget"] += 1
                continue
            total += size
            if total > MAX_DECODED:
                raise ValueError("catalog aggregate decode exceeds budget")
            stream.seek(offset)
            raw = take(stream, stored)
            try:
                raw = inflate(raw, size) if compressed else raw
                snack = name.startswith("ObjectData/PetSnacks/")
                record = decode_template(raw, snack)
            except (ValueError, UnicodeError, zlib.error) as error:
                issues[
                    (
                        str(error)
                        if type(error) is ValueError
                        else "invalid member encoding"
                    )
                ] += 1
                continue
            record.update(
                source_member=name,
                source_member_sha256=hashlib.sha256(raw).hexdigest(),
                kind=(
                    "snack"
                    if snack
                    else (
                        "treasure"
                        if name.startswith("Spells/TreasureCards/")
                        else "spell"
                    )
                ),
                display_name=join_text(record.get("display_name_key"), tables),
                description=join_text(record.get("description_key"), tables),
            )
            rows.append(record)
    after = path.stat()
    if (before.st_size, before.st_mtime_ns) != (after.st_size, after.st_mtime_ns):
        raise ValueError("archive changed during catalog creation")
    totals = Counter((row["kind"], row["display_name"] is not None) for row in rows)
    return {
        "schema_version": 1,
        "qualification": "archive-fields-and-localization",
        "action_authority": False,
        "journal_sha256": digest,
        "locale": localization["locale"],
        "localization_sources": {
            name: {"member": info["sourceMember"], "sha256": info["sha256"]}
            for name, info in localization["tables"].items()
        },
        "directory_candidates": len(members),
        "statistics": {
            kind: {"joined": totals[kind, True], "unjoined": totals[kind, False]}
            for kind in ("spell", "treasure", "snack")
        },
        "skipped_by_reason": dict(issues),
        "records": rows,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("localization", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    catalog = build(
        args.archive, json.loads(args.localization.read_text(encoding="utf-8"))
    )
    with args.output.open("x", encoding="utf-8") as out:
        json.dump(catalog, out, indent=2, ensure_ascii=False)
        out.write("\n")
    print(json.dumps(catalog["statistics"]))


if __name__ == "__main__":
    main()
