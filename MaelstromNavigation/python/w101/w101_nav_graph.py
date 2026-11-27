"""Decode installed Wizard101 zone ``.nav`` pathfinding waypoint graphs.

Offline, read-only: opens one installed archive and decodes its ``.nav``
member(s) into a waypoint graph (3D node positions plus edges). No game
client, input or network access is performed, and no installed file is
modified.

Field layout is not a KingsIsle-documented format; it is taken from the
public, open-source ``katsuba-nav`` crate (ISC-licensed,
https://github.com/vbe0201/katsuba, ``src/katsuba-nav/src/lib.rs``), which
already ships a NAV reader for this exact KingsIsle format. This module is
an independent re-implementation of that published struct layout, not a
translation of katsuba's code, and every sampled member decodes to exactly
the archive's recorded size with zero leftover bytes -- see
``docs/coordination/results/W101-NAV-GRAPH-DECODE-01.md`` for the structural
and statistical verification this pass ran against several real zones.

Layout (``NavigationGraph`` in katsuba-nav; little-endian throughout):
    u16  maxNodeId        -- the highest node id present, 0 if no nodes
    u32  nodeCount
    nodeCount x:
        f32 x, f32 y, f32 z   -- world-space position
        u16 id                -- not always a unique index; edges below
                                 reference array position, not this field
    u32  linkCount
    linkCount x:
        u16 first, u16 second -- array-position indices into the node list

katsuba's ``ZoneNavigationGraph`` wraps that same ``NavigationGraph`` and
adds, right after the link list:
    u32  zoneCount
    zoneCount x:
        u32 length, then that many UTF-8 bytes -- a zone path name, e.g.
        ``"Ahmarra/AH_Z00_BaleFlotilla"``

Every per-zone-instance ``.nav`` member sampled by this project (one inside
each zone's own archive) is a bare ``NavigationGraph`` with zero trailing
bytes after the links. ``Root.wad``'s single ``zonemap.nav`` member is the
``ZoneNavigationGraph`` variant instead -- the world-level graph connecting
every zone, one node per zone, with real zone path names as evidence. This
module tries the bare layout first and only reads the zone-name trailer
when bytes remain after the link list; either way, a member that still
leaves bytes unconsumed raises rather than guessing.
"""

from __future__ import annotations
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
for _p in (
    ROOT / "tools",
    ROOT / "MaelstromNavigation" / "python" / "contracts",
    ROOT / "MaelstromNavigation" / "python" / "neutral",
    ROOT / "MaelstromNavigation" / "python" / "w101",
    ROOT / "MaelstromNavigation" / "python" / "research",
):
    if str(_p) not in sys.path:
        sys.path.insert(0, str(_p))

import argparse
import hashlib
import json
import math
import struct

ENTRY = struct.Struct("<IIIBII")
MAX_MEMBER = 4 * 1024 * 1024
NODE = struct.Struct("<fffH")
LINK = struct.Struct("<HH")


def take(stream, size):
    data = stream.read(size)
    if len(data) != size:
        raise ValueError("archive member truncated")
    return data


def directory(stream, archive_bytes, select):
    """Read a KIWAD journal, retaining only members ``select`` accepts."""
    header = take(stream, 13)
    version, count = struct.unpack_from("<II", header, 5)
    if header[:5] != b"KIWAD" or version not in (1, 2) or not 0 <= count <= 300_000:
        raise ValueError("unsupported KIWAD header")
    if version == 2:
        take(stream, 1)
    members = {}
    for _ in range(count):
        offset, decoded, packed, compressed, _, size = ENTRY.unpack(
            take(stream, ENTRY.size)
        )
        if not 0 < size <= 4096 or compressed not in (0, 1):
            raise ValueError("invalid archive directory record")
        raw_name = take(stream, size)
        if not raw_name.endswith(b"\0") or b"\0" in raw_name[:-1]:
            raise ValueError("invalid archive member name")
        name = raw_name[:-1].decode("utf-8")
        if not select(name):
            continue
        stored = packed if compressed else decoded
        if name in members or offset + stored > archive_bytes:
            raise ValueError("duplicate or out-of-range archive member")
        members[name] = (offset, decoded, stored, bool(compressed))
    return members


def inflate(data, size):
    import zlib

    if size > MAX_MEMBER:
        raise ValueError("decoded member exceeds budget")
    result = zlib.decompress(data)
    if len(result) != size:
        raise ValueError("decoded size mismatch")
    return result


def _parse_graph_body(raw):
    """Decode one ``NavigationGraph`` and return it with the byte offset
    just past its link list. Does not check for trailing bytes -- a
    ``ZoneNavigationGraph`` has a zone-name list there instead."""
    if len(raw) < 6:
        raise ValueError("navigation graph truncated before its header")
    max_node_id = struct.unpack_from("<H", raw, 0)[0]
    (node_count,) = struct.unpack_from("<I", raw, 2)
    pos = 6
    nodes = []
    for _ in range(node_count):
        if pos + NODE.size > len(raw):
            raise ValueError("navigation graph truncated inside node list")
        x, y, z, node_id = NODE.unpack_from(raw, pos)
        if not all(math.isfinite(v) for v in (x, y, z)):
            raise ValueError("non-finite node position")
        nodes.append({"x": x, "y": y, "z": z, "id": node_id})
        pos += NODE.size
    if pos + 4 > len(raw):
        raise ValueError("navigation graph truncated before link count")
    (link_count,) = struct.unpack_from("<I", raw, pos)
    pos += 4
    links = []
    for _ in range(link_count):
        if pos + LINK.size > len(raw):
            raise ValueError("navigation graph truncated inside link list")
        first, second = LINK.unpack_from(raw, pos)
        if not (0 <= first < node_count and 0 <= second < node_count):
            raise ValueError("link references an out-of-range node")
        links.append((first, second))
        pos += LINK.size
    return {"maxNodeId": max_node_id, "nodes": nodes, "links": links}, pos


def _parse_zone_names(raw, pos):
    if pos + 4 > len(raw):
        raise ValueError("zone navigation graph truncated before zone count")
    (zone_count,) = struct.unpack_from("<I", raw, pos)
    pos += 4
    names = []
    for _ in range(zone_count):
        if pos + 4 > len(raw):
            raise ValueError("zone navigation graph truncated inside zone list")
        (length,) = struct.unpack_from("<I", raw, pos)
        pos += 4
        if pos + length > len(raw):
            raise ValueError("zone navigation graph truncated inside a zone name")
        names.append(raw[pos : pos + length].decode("utf-8"))
        pos += length
    return names, pos


def parse_navigation_graph(raw):
    """Decode a ``NavigationGraph`` or ``ZoneNavigationGraph``. Tries the
    bare graph first; if bytes remain after the link list, reads the
    zone-name trailer instead. Raises if any byte is still left over
    either way, rather than guessing."""
    graph, pos = _parse_graph_body(raw)
    if pos == len(raw):
        graph["zoneNames"] = None
        return graph
    zone_names, pos = _parse_zone_names(raw, pos)
    if pos != len(raw):
        raise ValueError("navigation graph has unconsumed trailing bytes")
    graph["zoneNames"] = zone_names
    return graph


def summarize(graph):
    nodes, links = graph["nodes"], graph["links"]
    distances = []
    for first, second in links:
        a, b = nodes[first], nodes[second]
        distances.append(
            math.sqrt(
                (a["x"] - b["x"]) ** 2 + (a["y"] - b["y"]) ** 2 + (a["z"] - b["z"]) ** 2
            )
        )
    distances.sort()
    linkset = set(links)
    reciprocal = sum(1 for first, second in links if (second, first) in linkset)
    bounds = None
    if nodes:
        bounds = {
            axis: [min(n[axis] for n in nodes), max(n[axis] for n in nodes)]
            for axis in ("x", "y", "z")
        }
    zone_names = graph.get("zoneNames")
    return {
        "nodeCount": len(nodes),
        "linkCount": len(links),
        "zoneNameCount": len(zone_names) if zone_names is not None else None,
        "boundsMin": bounds and {k: v[0] for k, v in bounds.items()},
        "boundsMax": bounds and {k: v[1] for k, v in bounds.items()},
        "linkDistanceMin": distances[0] if distances else None,
        "linkDistanceMedian": distances[len(distances) // 2] if distances else None,
        "linkDistanceMax": distances[-1] if distances else None,
        "reciprocalLinkFraction": (reciprocal / len(links)) if links else None,
    }


def read_nav_members(path):
    """Decode every ``.nav`` member of the installed archive at ``path``."""
    results = {}
    with path.open("rb") as stream:
        archive_bytes = path.stat().st_size
        members = directory(stream, archive_bytes, lambda n: n.lower().endswith(".nav"))
        for name, (offset, decoded, stored, compressed) in members.items():
            if not 0 < decoded <= MAX_MEMBER or not 0 < stored <= MAX_MEMBER:
                raise ValueError("navigation member exceeds budget")
            stream.seek(offset)
            raw = take(stream, stored)
            raw = inflate(raw, decoded) if compressed else raw
            graph = parse_navigation_graph(raw)
            results[name] = {"graph": graph, "summary": summarize(graph)}
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    members = read_nav_members(args.archive)
    output = {
        "schemaVersion": 1,
        "scope": "offline-decode; no client, input or network access",
        "archive": args.archive.name,
        "archiveSha256": hashlib.sha256(args.archive.read_bytes()).hexdigest(),
        "members": {
            name: {"summary": data["summary"], "graph": data["graph"]}
            for name, data in members.items()
        },
    }
    args.output.write_text(json.dumps(output), encoding="utf-8")
    print(json.dumps({name: data["summary"] for name, data in members.items()}))


if __name__ == "__main__":
    main()
