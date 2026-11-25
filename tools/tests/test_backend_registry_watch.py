"""Registry change-broadcast tests (file-based transport, no new IPC surface)."""

from pathlib import Path
import sys
import tempfile
import time
import unittest

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))

from backend_registry import Registry
from backend_registry_watch import changes


class WatchTests(unittest.TestCase):
    def test_notice_on_version_increase_and_no_duplicate(self):
        import queue
        import threading

        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "registry.json"
            Registry("w101", build_sha256="b1").save(path)
            notices = queue.Queue()

            def consume():
                for notice in changes(path, timeout=1.0, interval=0.01):
                    notices.put(notice)

            thread = threading.Thread(target=consume, daemon=True)
            thread.start()
            time.sleep(0.1)  # let the consumer establish its baseline
            registry = Registry.load(path)
            registry.ingest({"x": 1}, "src", "b1", now_ticks=5)
            registry.save(path)
            notice = notices.get(timeout=2.0)
            self.assertEqual(notice["version"], 1)
            self.assertEqual(notice["events"][0]["key"], "x")
            self.assertEqual(notice["buildSha256"], "b1")
            with self.assertRaises(queue.Empty):
                notices.get(timeout=0.2)  # unchanged registry must not rebroadcast
            thread.join(timeout=2.0)

    def test_last_events_persist_in_file(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "registry.json"
            registry = Registry("w101", build_sha256="b1")
            registry.ingest({"y": 2}, "src", "b1", now_ticks=1)
            registry.save(path)
            self.assertEqual(Registry.load(path).last_events[0]["key"], "y")

    def test_missing_registry_times_out_without_event(self):
        with tempfile.TemporaryDirectory() as tmp:
            stream = changes(Path(tmp) / "absent.json", timeout=0.05, interval=0.01)
            self.assertIsNone(next(stream, None))


if __name__ == "__main__":
    unittest.main()
