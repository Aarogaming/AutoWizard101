"""backend brief tests: reads only qualified values from the registry."""

from pathlib import Path
import sys
import tempfile
import unittest

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))

from backend_brief import brief
from backend_registry import Registry


class BriefTests(unittest.TestCase):
    def test_brief_reads_observed_entries_and_defaults_missing(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "r.json"
            registry = Registry("w101", build_sha256="b" * 64)
            registry.ingest(
                {
                    "environment.branch": {
                        "value": "refs/heads/main",
                        "qualification": "observed",
                    },
                    "environment.client_build": {
                        "value": "b" * 64,
                        "qualification": "observed",
                    },
                    "observation.input_count": {
                        "value": 0,
                        "qualification": "observed",
                    },
                },
                "src",
                "b" * 64,
            )
            registry.save(path)
            result = brief(path)
            self.assertEqual(result["client_build"], "b" * 64)
            self.assertEqual(result["branch"], "refs/heads/main")
            self.assertEqual(result["last_observation"]["input_count"], 0)
            self.assertEqual(result["last_observation"]["state"], "<unknown>")
            self.assertEqual(result["calib_games"], [])


if __name__ == "__main__":
    unittest.main()
