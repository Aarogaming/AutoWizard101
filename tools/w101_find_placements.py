"""Build a Find quest catalog from local Wizard101 archive members."""

import argparse
from hashlib import sha256
import json
from math import hypot, isfinite
from pathlib import Path
import re
import struct
import zlib

MEMBER = struct.Struct("<IIIBII")
VERTEX = struct.Struct("<fffh")
OBJECT_TAG = struct.pack("<I", 0x2AB83225)
POSITION = 0x857EDC1B
NAME = 0xCAFA03F3
TEMPLATE = 0x25C8A9AF
MAX_MEMBER = 4 * 1024 * 1024


def read_members(path, wanted):
    """Read only requested members. The compressed size of raw entries is unused."""
    with path.open("rb") as source:
        length = path.stat().st_size
        if source.read(5) != b"KIWAD":
            raise ValueError("Invalid WAD signature")
        version, count = struct.unpack("<II", source.read(8))
        if version not in (1, 2) or not 0 < count <= 250_000:
            raise ValueError("Unsupported WAD header")
        if version == 2:
            source.read(1)
        found = {}
        for _ in range(count):
            off, size, packed, flag, _, name_size = MEMBER.unpack(
                source.read(MEMBER.size)
            )
            if (
                not 1 <= name_size <= 4096
                or source.tell() + name_size > 32 * 1024 * 1024
            ):
                raise ValueError("WAD directory budget exceeded")
            raw_name = source.read(name_size)
            if not raw_name.endswith(b"\0"):
                raise ValueError("Unterminated WAD name")
            name = raw_name[:-1].decode("utf-8")
            if name in wanted:
                stored = packed if flag else size
                if (
                    name in found
                    or flag > 1
                    or not 0 < size <= MAX_MEMBER
                    or not 0 < stored <= MAX_MEMBER
                    or off + stored > length
                ):
                    raise ValueError("Invalid requested WAD member")
                found[name] = (off, size, stored, flag)
        if found.keys() != wanted:
            raise ValueError(
                f"{path.name}: missing members {sorted(wanted - found.keys())}"
            )
        end = source.tell()
        result = {}
        for name, (off, size, stored, flag) in sorted(
            found.items(), key=lambda item: item[1][0]
        ):
            if off < end:
                raise ValueError("Overlapping WAD member")
            end = off + stored
            source.seek(off)
            raw = source.read(stored)
            if flag:
                decoder = zlib.decompressobj()
                raw = decoder.decompress(raw, size + 1)
                if not decoder.eof or decoder.unused_data:
                    raise ValueError("Invalid compressed WAD member")
            if len(raw) != size:
                raise ValueError("Unexpected WAD member size")
            result[name] = raw
        return result


def placement_records(raw, instance_name, template_id):
    """Read named placed-object records with the reviewed property encoding."""
    name_bytes = instance_name.encode("utf-8")
    encoded_name = struct.pack("<IH", NAME, len(name_bytes)) + name_bytes
    for match in re.finditer(re.escape(OBJECT_TAG), raw):
        offset = match.start()
        if offset + 8 > len(raw):
            continue
        (bits,) = struct.unpack_from("<I", raw, offset + 4)
        size, extra = divmod(bits, 8)
        end = offset + 4 + size
        if extra or size < 12 or end > len(raw):
            continue
        if raw.find(encoded_name, offset + 8, end) < 0:
            continue
        properties = {}
        cursor = (offset + 8) * 8
        while cursor < end * 8:
            header = (cursor + 7) // 8
            if end - header < 8:
                raise ValueError("Truncated placed-object property")
            bits, key = struct.unpack_from("<II", raw, header)
            next_cursor = cursor + bits
            if not (header + 8) * 8 <= next_cursor <= end * 8 or key in properties:
                raise ValueError("Invalid placed-object property")
            properties[key] = (
                raw[header + 8 : next_cursor // 8] if next_cursor % 8 == 0 else None
            )
            cursor = next_cursor
        if properties.get(NAME) != encoded_name[4:]:
            continue
        if properties.get(TEMPLATE) != struct.pack("<Q", template_id):
            raise ValueError("Named instance does not match the expected template ID")
        value = properties.get(POSITION)
        if value is None or len(value) != 12:
            raise ValueError("Missing or malformed placement vector")
        position = struct.unpack("<fff", value)
        if not all(
            isfinite(coordinate) and abs(coordinate) < 1_000_000
            for coordinate in position
        ):
            raise ValueError("Invalid placement vector")
        yield offset, position


def neighborhood(raw, pos):
    """Return nearby stored graph edges for the overlay's schematic map."""
    count, records, _ = struct.unpack_from("<hhh", raw)
    if (
        not 0 <= count <= records <= 32767
        or records == 0
        or len(raw) < 10 + records * VERTEX.size
    ):
        raise ValueError("Unsupported zone.nav header")
    points = []
    for index in range(records):
        x, y, z, key = VERTEX.unpack_from(raw, 6 + index * VERTEX.size)
        if not (all(isfinite(v) for v in (x, y, z)) and 0 <= key < records):
            raise ValueError("Invalid zone.nav vertex")
        if key == len(points):
            points.append((x, y, z))
    offset = 6 + records * VERTEX.size
    (edge_count,) = struct.unpack_from("<I", raw, offset)
    if not points or edge_count > 250_000 or offset + 4 + edge_count * 4 != len(raw):
        raise ValueError("Unsupported zone.nav edge table")
    distances = [hypot(*(p[i] - pos[i] for i in range(3))) for p in points]
    nearest = min(range(len(points)), key=distances.__getitem__)
    if distances[nearest] > 600:
        raise ValueError("Placement has no nearby navigation vertex for corroboration")
    edges = set()
    for a, b in struct.iter_unpack("<hh", memoryview(raw)[offset + 4 :]):
        if not 0 <= a < len(points) or not 0 <= b < len(points):
            raise ValueError("Invalid zone.nav edge")
        if a != b and max(distances[a], distances[b]) <= 850:
            edges.add(tuple(sorted((a, b))))
    selected = sorted(edges, key=lambda edge: (max(distances[i] for i in edge), edge))[
        :80
    ]
    return (
        nearest,
        round(distances[nearest], 2),
        [[round(v, 2) for i in edge for v in points[i][:2]] for edge in selected],
    )


def confirmed_text(raw, key, expected):
    lines = raw.decode("utf-16").splitlines()
    if (
        sum(lines[i] == key and lines[i + 2] == expected for i in range(len(lines) - 2))
        != 1
    ):
        raise ValueError(f"Missing or ambiguous localization key {key}")
    return {"key": key, "text": expected, "sha256": sha256(raw).hexdigest()}


def build(game_data, recipe):
    title = recipe["title"]
    journal = recipe["journal"]
    members = read_members(
        game_data / "Root.wad", {"Locale/en-US/QuestTitle.lang", journal["member"]}
    )
    title_source = confirmed_text(
        members["Locale/en-US/QuestTitle.lang"], journal["titleKey"], title
    )
    goal_source = confirmed_text(
        members[journal["member"]], journal["itemKey"], recipe["item"]
    )
    entries = []
    for area in recipe["areas"]:
        zone = area["zone"]
        archive_name = zone.replace("/", "-") + ".wad"
        if any(part in {"", ".", ".."} for part in zone.split("/")) or any(
            c in zone for c in "\\:"
        ):
            raise ValueError("Invalid zone ID")
        contents = read_members(game_data / archive_name, {"gamedata.bin", "zone.nav"})
        data, nav = contents["gamedata.bin"], contents["zone.nav"]
        records = list(
            placement_records(data, recipe["instanceName"], recipe["templateId"])
        )
        if len(records) != 1:
            raise ValueError(
                f"{zone}: expected one matching placement, found {len(records)}"
            )
        offset, position = records[0]
        vertex, distance, lines = neighborhood(nav, position)
        entries.append(
            {
                **area,
                "position": position,
                "mapLines": lines,
                "source": {
                    "archive": archive_name,
                    "member": "gamedata.bin",
                    "sha256": sha256(data).hexdigest(),
                    "objectOffset": offset,
                    "navSha256": sha256(nav).hexdigest(),
                    "nearestVertex": vertex,
                    "nearestDistance": distance,
                },
            }
        )
    return {
        "schemaVersion": 1,
        "quests": [
            {
                "title": title,
                "item": recipe["item"],
                "aliases": recipe["aliases"],
                "areas": entries,
                "journal": {
                    "member": journal["member"],
                    "title": title_source,
                    "item": goal_source,
                },
            }
        ],
    }


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("game_data", type=Path)
    cli.add_argument("recipe", type=Path)
    cli.add_argument("output", type=Path)
    args = cli.parse_args()
    game_data = args.game_data.resolve()
    if args.output.resolve().is_relative_to(game_data.parent.parent):
        cli.error("Write the catalog outside the Wizard101 installation")
    catalog = build(game_data, json.loads(args.recipe.read_text(encoding="utf-8")))
    with args.output.open("x", encoding="utf-8") as output:
        output.write(
            json.dumps(catalog, ensure_ascii=False, separators=(",", ":")) + "\n"
        )
    print(f'Built {len(catalog["quests"][0]["areas"])} archive placements')


if __name__ == "__main__":
    main()
