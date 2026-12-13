"""Consumer accessor tests: registry read with qualification gate, no duplicate store."""

from pathlib import Path
import sys
import tempfile
import unittest

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))

from backend_context import context
from backend_registry import Registry


class ContextTests(unittest.TestCase):
    def test_observed_value_returned_candidate_gated(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "registry.json"
            registry = Registry("w101", build_sha256="b1")
            registry.ingest(
                {
                    "a": {"value": 1, "qualification": "observed"},
                    "b": {"value": 2, "qualification": "candidate"},
                },
                "src",
                "b1",
            )
            registry.save(path)
            self.assertEqual(context("a", path=path), 1)
            self.assertIsNone(context("b", path=path))  # candidate gated by default
            self.assertEqual(context("b", path=path, require_observed=False), 2)
            self.assertEqual(
                context("b", default="fallback", path=path, require_observed=True),
                "fallback",
            )

    def test_missing_file_or_key_falls_back(self):
        with tempfile.TemporaryDirectory() as tmp:
            self.assertEqual(
                context("a", default="d", path=Path(tmp) / "absent.json"), "d"
            )
            path = Path(tmp) / "r.json"
            Registry("w101").save(path)
            self.assertEqual(context("missing", default="d", path=path), "d")
        self.assertEqual(context("a", default="d"), "d")


if __name__ == "__main__":
    unittest.main()
