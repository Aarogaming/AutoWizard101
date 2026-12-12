import concurrent.futures
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name("live_queue.py")


class QueueTest(unittest.TestCase):
    def test_competing_workers_and_revision_change(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            doc = root / "docs/coordination/PIPELINE.md"
            doc.parent.mkdir(parents=True)
            doc.write_text(
                "## P-1 example\nStage: ready-for-live\nBuild one\nCodex result:\n"
            )

            def run(*args):
                return subprocess.run(
                    [sys.executable, str(SCRIPT), *args, "--repo", tmp],
                    capture_output=True,
                    text=True,
                )

            with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
                replies = list(
                    pool.map(
                        lambda i: run("claim", "--item", "P-1", "--owner", str(i)),
                        range(8),
                    )
                )
            self.assertEqual(sum(r.returncode == 0 for r in replies), 1)
            i = next(i for i, r in enumerate(replies) if r.returncode == 0)
            auth = [
                "--token",
                json.loads(replies[i].stdout)["token"],
                "--owner",
                str(i),
            ]
            doc.write_text(doc.read_text().replace("Build one", "Build two"))
            self.assertNotEqual(run("finish", *auth, "--receipt", "old").returncode, 0)
            self.assertEqual(run("release", *auth).returncode, 0)
            new = json.loads(run("claim", "--item", "P-1", "--owner", "new").stdout)
            auth = ["--owner", "new", "--token", new["token"]]
            self.assertEqual(
                run("finish", *auth, "--receipt", "record:1").returncode, 0
            )
            self.assertNotEqual(
                run("finish", *auth, "--receipt", "record:1").returncode, 0
            )
            self.assertEqual(json.loads(run("list").stdout)["ready"], [])
            self.assertEqual(
                sum(e["event"] == "finish" for e in json.loads(run("history").stdout)),
                1,
            )
