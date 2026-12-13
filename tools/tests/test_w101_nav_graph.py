import hashlib
from pathlib import Path
import struct
import tempfile
import unittest

from tools import w101_nav_graph as nav


def node_bytes(x, y, z, node_id):
    return struct.pack("<fffH", x, y, z, node_id)


def link_bytes(first, second):
    return struct.pack("<HH", first, second)


def graph_bytes(nodes, links, max_node_id=None):
    if max_node_id is None:
        max_node_id = max((n[3] for n in nodes), default=0)
    body = struct.pack("<HI", max_node_id, len(nodes))
    body += b"".join(node_bytes(*n) for n in nodes)
    body += struct.pack("<I", len(links))
    body += b"".join(link_bytes(*link) for link in links)
    return body


def zone_name_bytes(names):
    out = struct.pack("<I", len(names))
    for name in names:
        encoded = name.encode("utf-8")
        out += struct.pack("<I", len(encoded)) + encoded
    return out


class ParseNavigationGraphTests(unittest.TestCase):
    def test_bare_graph_with_no_nodes_or_links(self):
        graph = nav.parse_navigation_graph(graph_bytes([], []))
        self.assertEqual(graph["nodes"], [])
        self.assertEqual(graph["links"], [])
        self.assertIsNone(graph["zoneNames"])

    def test_decodes_node_positions_and_link_indices(self):
        nodes = [(0.0, 1.5, -2.0, 0), (10.0, 0.0, 0.0, 1), (20.0, 0.0, 0.0, 2)]
        links = [(0, 1), (1, 0), (1, 2)]
        graph = nav.parse_navigation_graph(graph_bytes(nodes, links))
        self.assertEqual(graph["maxNodeId"], 2)
        self.assertEqual([n["x"] for n in graph["nodes"]], [0.0, 10.0, 20.0])
        self.assertEqual(graph["links"], links)
        self.assertIsNone(graph["zoneNames"])

    def test_zone_navigation_graph_reads_trailing_zone_names(self):
        nodes = [(0.0, 0.0, 0.0, 0), (0.0, 0.0, 0.0, 1)]
        links = [(0, 1)]
        raw = graph_bytes(nodes, links) + zone_name_bytes(
            ["Ahmarra/AH_Z00", "WizardCity/WC_Z00"]
        )
        graph = nav.parse_navigation_graph(raw)
        self.assertEqual(graph["zoneNames"], ["Ahmarra/AH_Z00", "WizardCity/WC_Z00"])

    def test_rejects_unconsumed_trailing_bytes(self):
        raw = (
            graph_bytes([], []) + zone_name_bytes(["Ahmarra/AH_Z00"]) + b"\x00\x00\x00"
        )
        with self.assertRaisesRegex(ValueError, "unconsumed trailing bytes"):
            nav.parse_navigation_graph(raw)

    def test_rejects_truncation_inside_node_list(self):
        raw = graph_bytes([(0.0, 0.0, 0.0, 0), (0.0, 0.0, 0.0, 1)], [])[:-7]
        with self.assertRaisesRegex(ValueError, "truncated inside node list"):
            nav.parse_navigation_graph(raw)

    def test_rejects_truncation_inside_link_list(self):
        raw = graph_bytes([(0.0, 0.0, 0.0, 0), (0.0, 0.0, 0.0, 1)], [(0, 1)])[:-1]
        with self.assertRaisesRegex(ValueError, "truncated inside link list"):
            nav.parse_navigation_graph(raw)

    def test_rejects_link_referencing_an_out_of_range_node(self):
        raw = graph_bytes([(0.0, 0.0, 0.0, 0)], [(0, 1)])
        with self.assertRaisesRegex(ValueError, "out-of-range node"):
            nav.parse_navigation_graph(raw)

    def test_rejects_non_finite_node_position(self):
        raw = graph_bytes([(float("nan"), 0.0, 0.0, 0)], [])
        with self.assertRaisesRegex(ValueError, "non-finite"):
            nav.parse_navigation_graph(raw)

    def test_rejects_truncation_inside_a_zone_name(self):
        raw = (
            graph_bytes([], [])
            + struct.pack("<I", 1)
            + struct.pack("<I", 10)
            + b"short"
        )
        with self.assertRaisesRegex(ValueError, "truncated inside a zone name"):
            nav.parse_navigation_graph(raw)


class SummarizeTests(unittest.TestCase):
    def test_summary_reports_bounds_and_reciprocal_fraction(self):
        nodes = [(0.0, 0.0, 0.0, 0), (10.0, 0.0, 0.0, 1), (10.0, 10.0, 0.0, 2)]
        links = [(0, 1), (1, 0), (1, 2)]
        graph = nav.parse_navigation_graph(graph_bytes(nodes, links))
        summary = nav.summarize(graph)
        self.assertEqual(summary["nodeCount"], 3)
        self.assertEqual(summary["linkCount"], 3)
        self.assertIsNone(summary["zoneNameCount"])
        self.assertEqual(summary["boundsMax"], {"x": 10.0, "y": 10.0, "z": 0.0})
        self.assertAlmostEqual(summary["linkDistanceMin"], 10.0)
        self.assertAlmostEqual(summary["reciprocalLinkFraction"], 2 / 3)

    def test_summary_on_empty_graph_reports_none_rather_than_dividing_by_zero(self):
        summary = nav.summarize(nav.parse_navigation_graph(graph_bytes([], [])))
        self.assertIsNone(summary["boundsMin"])
        self.assertIsNone(summary["linkDistanceMin"])
        self.assertIsNone(summary["reciprocalLinkFraction"])


class ReadNavMembersTests(unittest.TestCase):
    def _write_archive(self, path, members):
        """``members`` maps archive member name -> raw payload bytes."""
        entries = list(members.items())
        names = [name.encode("utf-8") + b"\0" for name, _ in entries]
        header = b"KIWAD" + struct.pack("<II", 1, len(names))
        start = len(header) + sum(nav.ENTRY.size + len(name) for name in names)
        records = b""
        payloads = b""
        offset = start
        for name, (_, payload) in zip(names, entries):
            records += (
                nav.ENTRY.pack(offset, len(payload), 0xFFFFFFFF, 0, 0, len(name)) + name
            )
            payloads += payload
            offset += len(payload)
        path.write_bytes(header + records + payloads)

    def test_reads_only_dot_nav_members_and_decodes_each(self):
        graph_payload = graph_bytes([(1.0, 2.0, 3.0, 0)], [])
        members = {
            "zone.nav": graph_payload,
            "Textures/ignored.dds": b"not a nav file",
        }
        with tempfile.TemporaryDirectory() as tmp:
            wad = Path(tmp) / "Zone.wad"
            self._write_archive(wad, members)
            result = nav.read_nav_members(wad)
            self.assertEqual(list(result.keys()), ["zone.nav"])
            self.assertEqual(result["zone.nav"]["summary"]["nodeCount"], 1)

    def test_rejects_an_oversized_member_before_decoding(self):
        original = nav.MAX_MEMBER
        nav.MAX_MEMBER = 4
        try:
            with tempfile.TemporaryDirectory() as tmp:
                wad = Path(tmp) / "Zone.wad"
                self._write_archive(wad, {"zone.nav": graph_bytes([], [])})
                with self.assertRaisesRegex(ValueError, "exceeds budget"):
                    nav.read_nav_members(wad)
        finally:
            nav.MAX_MEMBER = original


if __name__ == "__main__":
    unittest.main()
