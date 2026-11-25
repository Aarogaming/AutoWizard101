"""Backend adapter tests: all available kinds -> qualified registry entries."""

from pathlib import Path
import sys
import tempfile
import unittest

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))

from backend_adapter import apply, collect
from backend_registry import Registry


class AdapterTests(unittest.TestCase):
    def test_collects_environment_from_local_state(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / ".git").mkdir()
            (root / ".git" / "HEAD").write_text("ref: refs/heads/maelstrom/test\n")
            (root / ".local" / "game-packs").mkdir(parents=True)
            (root / ".local" / "game-packs" / "pack-a").mkdir()
            snapshot = collect(root, "b1")
            self.assertEqual(
                snapshot["environment.branch"]["value"], "refs/heads/maelstrom/test"
            )
            self.assertEqual(snapshot["environment.game_packs"]["value"], 1)
            self.assertEqual(
                snapshot["environment.python"]["qualification"], "observed"
            )
            self.assertTrue(snapshot["environment.python"]["value"].startswith("3."))

    def test_extra_kinds_are_candidate_by_default(self):
        snapshot = collect(
            Path(tempfile.mkdtemp()),
            "b1",
            {
                "counter.round": 3,
                "timer.turn_ms": {"value": 1500},
                "profile.wizard": {
                    "value": {"name": "Mae"},
                    "qualification": "observed",
                },
            },
        )
        self.assertEqual(snapshot["counter.round"]["qualification"], "candidate")
        self.assertEqual(snapshot["timer.turn_ms"]["value"], 1500)
        self.assertEqual(snapshot["profile.wizard"]["qualification"], "observed")

    def test_apply_ingests_all_kinds_and_broadcasts(self):
        registry = Registry("w101")
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / ".git").mkdir()
            (root / ".git" / "HEAD").write_text("ref: refs/heads/test\n")
            ref = root / ".git" / "refs" / "heads"
            ref.mkdir(parents=True)
            (ref / "test").write_text("a" * 40 + "\n")
            (root / "games" / "w101").mkdir(parents=True)
            (root / "games" / "w101" / "calib.json").write_text("{}")
            (root / ".local" / "game-packs").mkdir(parents=True)
            events = apply(registry, root, "b1", {"counter.round": 3})
            self.assertGreaterEqual(len(events), 4)
            keys = {e["key"] for e in events}
            for key in (
                "environment.python",
                "environment.branch",
                "environment.workspace",
                "environment.git_head",
                "environment.calib_games",
                "environment.game_packs",
                "counter.round",
            ):
                self.assertIn(key, keys)
            self.assertEqual(registry.get("environment.calib_games"), ["w101"])
            self.assertEqual(registry.get("counter.round"), 3)
            self.assertEqual(registry.version, 1)
            self.assertEqual(registry.last_events[0]["key"], sorted(keys)[0])


if __name__ == "__main__":
    unittest.main()
