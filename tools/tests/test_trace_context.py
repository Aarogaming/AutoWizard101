"""Trace-correlation format tests (tools layer)."""

import sys
from pathlib import Path
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from trace_context import child, is_span_id, is_trace_id, root  # noqa: E402


class TraceContextTests(unittest.TestCase):
    def test_root_and_child_share_trace(self):
        r = root("job-1", "host", 1000)
        self.assertTrue(is_trace_id(r["traceId"]))
        self.assertTrue(is_span_id(r["spanId"]))
        self.assertIsNone(r["parentSpanId"])
        c = child(r, "tools", 1100)
        self.assertEqual(c["traceId"], r["traceId"])
        self.assertEqual(c["parentSpanId"], r["spanId"])
        self.assertNotEqual(c["spanId"], r["spanId"])
        self.assertEqual(c["operationId"], "job-1")

    def test_grandchild(self):
        c = child(child(root("j", "host", 1), "decision", 2), "dispatch", 3)
        self.assertTrue(is_trace_id(c["traceId"]))
        self.assertTrue(is_span_id(c["parentSpanId"]))

    def test_fail_closed(self):
        with self.assertRaises(ValueError):
            root("", "host", 1)
        with self.assertRaises(ValueError):
            root("j", "host", 0)
        with self.assertRaises(ValueError):
            child({"traceId": "short", "spanId": "abc"}, "tools", 2)
        self.assertFalse(is_span_id("UPPERCASEABCDEF12"))


if __name__ == "__main__":
    unittest.main()
