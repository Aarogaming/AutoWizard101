"""Backend adapter tests: all available kinds -> qualified registry entries."""

from pathlib import Path
import sys
import tempfile
import unittest

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))

from backend_adapter import apply, collect, collect_reports, collect_windows_report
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


class ReportIngestTests(unittest.TestCase):
    def test_collects_qualified_entries_from_saved_operation_report(self):
        import json

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            artifact = root / "module-observation.json"
            wrapper = root / "module-observe.json"
            artifact.write_text(
                json.dumps(
                    {
                        "schemaVersion": 1,
                        "inputCount": 0,
                        "liveQualified": False,
                        "cleanupConfirmed": True,
                        "state": "Completed",
                        "observation": {
                            "Reading": {"Target": {"ImageSha256": "b" * 64}}
                        },
                    }
                ),
                encoding="utf-8",
            )
            wrapper.write_text(
                json.dumps(
                    {
                        "attachment": {"processId": 65248, "startedUtcTicks": 123},
                        "receipt": {"artifacts": [str(artifact)]},
                    }
                ),
                encoding="utf-8",
            )
            snapshot = collect_reports([wrapper], "b")
            self.assertEqual(snapshot["environment.client_pid"]["value"], 65248)
            self.assertEqual(snapshot["environment.client_build"]["value"], "b" * 64)
            self.assertEqual(snapshot["observation.input_count"]["value"], 0)
            self.assertFalse(snapshot["observation.live_qualified"]["value"])
            self.assertTrue(snapshot["observation.cleanup_confirmed"]["value"])
            self.assertEqual(
                snapshot["observation.cleanup_confirmed"]["qualification"], "observed"
            )

    def test_apply_ingests_report_entries(self):
        import json

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            artifact = root / "module-observation.json"
            wrapper = root / "module-observe.json"
            artifact.write_text(
                json.dumps({"inputCount": 0, "cleanupConfirmed": True}),
                encoding="utf-8",
            )
            wrapper.write_text(
                json.dumps({"receipt": {"artifacts": [str(artifact)]}}),
                encoding="utf-8",
            )
            registry = Registry("w101")
            events = apply(registry, root, "b", reports=[wrapper])
            keys = {e["key"] for e in events}
            self.assertIn("observation.input_count", keys)
            self.assertIn("observation.cleanup_confirmed", keys)
            self.assertEqual(registry.get("observation.cleanup_confirmed"), True)


class EnvironmentSnapshotTests(unittest.TestCase):
    def test_ingests_isolated_environment_inventory(self):
        import json

        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "environment-snapshot.json"
            path.write_text(
                json.dumps(
                    {
                        "environments": {
                            ".local/envs/dance": [{"name": "pillow"}, {"name": "cv2"}]
                        },
                        "sources": {
                            "deimos": {"containing_repository_commit": "abc123"}
                        },
                        "tools": [{"name": "a"}, {"name": "b"}],
                    }
                ),
                encoding="utf-8",
            )
            registry = Registry("w101")
            events = apply(registry, Path(tmp), "b", environment_snapshot=path)
            keys = {e["key"] for e in events}
            self.assertIn("environment.python_environments", keys)
            self.assertIn("environment.source_commits", keys)
            self.assertIn("environment.tool_count", keys)
            self.assertEqual(registry.get("environment.tool_count"), 2)
            self.assertEqual(
                registry.get("environment.python_environments")[".local/envs/dance"], 2
            )


class WindowsReportTests(unittest.TestCase):
    def test_candidate_window_inventory(self):
        import json

        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "windows.json"
            path.write_text(
                json.dumps(
                    {
                        "schemaVersion": 1,
                        "command": "windows",
                        "windows": [
                            {
                                "handle": 1,
                                "processId": 2,
                                "startedUtcTicks": 3,
                                "processName": "WizardGraphicalClient",
                                "title": "Wizard101",
                                "foreground": False,
                            },
                            {
                                "handle": 4,
                                "processId": 5,
                                "startedUtcTicks": 6,
                                "processName": "chrome",
                                "title": "Chrome",
                                "foreground": False,
                            },
                        ],
                    }
                ),
                encoding="utf-8",
            )
            snapshot = collect_windows_report(path, "b")
            self.assertEqual(snapshot["session.window_count"]["value"], 2)
            self.assertEqual(snapshot["session.wizard_window"]["value"]["processId"], 2)
            self.assertEqual(snapshot["session.windows"]["qualification"], "candidate")

    def test_missing_report_is_skipped(self):
        self.assertEqual(collect_windows_report(None), {})
        self.assertEqual(collect_windows_report(Path("X:/absent.json")), {})


if __name__ == "__main__":
    unittest.main()
