"""Post-patch gate tests: composed offline checks, no live/build-slot work."""

import hashlib
import json
from pathlib import Path
import sys
import tempfile
import unittest

TOOLS = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(TOOLS))

from post_patch_gate import check_image, check_ledger, check_smoke, main  # noqa: E402


class SmokeTests(unittest.TestCase):
    def test_no_selection_is_skipped_not_failed(self):
        self.assertEqual(check_smoke([])["status"], "skip")

    def test_unknown_environment_is_skipped(self):
        self.assertEqual(
            check_smoke(["no-such-env"])["tools"]["no-such-env"]["status"], "skip"
        )


class GateTests(unittest.TestCase):
    def test_image_hash_ok_and_fail(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "client.exe"
            path.write_bytes(b"fake-client-bytes")
            digest = hashlib.sha256(path.read_bytes()).hexdigest()
            self.assertEqual(check_image(path, digest)["status"], "ok")
            self.assertEqual(check_image(path, "0" * 64)["status"], "fail")
            self.assertEqual(
                check_image(Path(tmp) / "absent.exe", digest)["status"], "skip"
            )

    def test_ledger_counts_and_promotion_blockers(self):
        from w101_hypothesis_ledger import (
            HOLDS,
            Hypothesis,
            Ledger,
            _hypothesis_id,
            _statement,
            save,
        )

        with tempfile.TemporaryDirectory() as tmp:
            build = "b" * 64
            ledger = Ledger(
                [
                    Hypothesis(
                        _hypothesis_id(build, "changed", "A::m"),
                        build,
                        "changed",
                        "A::m",
                        _statement("changed", "A::m", build),
                        HOLDS,
                        falsification_attempts=[
                            {"would_disprove": "trace A::m", "result": "no difference"}
                        ],
                        evidence=["offline review"],
                    )
                ]
            )
            path = Path(tmp) / "ledger.json"
            save(ledger, str(path))
            result = check_ledger(path, build)
            self.assertEqual(result["status"], "ok")
            self.assertEqual(result["statuses"], {"holds": 1})
            self.assertEqual(check_ledger(path, "a" * 64)["status"], "fail")

    def test_main_with_no_inputs_skips_and_writes_report(self):
        with tempfile.TemporaryDirectory() as tmp:
            output = Path(tmp) / "report.json"
            argv = [
                "gate",
                "--exe",
                str(Path(tmp) / "absent.exe"),
                "--build",
                "b" * 64,
                "--output",
                str(output),
            ]
            import io
            from contextlib import redirect_stdout
            from unittest import mock

            with mock.patch.object(sys, "argv", argv):
                with redirect_stdout(io.StringIO()):
                    code = main()
            report = json.loads(output.read_text(encoding="utf-8"))
            self.assertEqual(code, 0)
            self.assertEqual(report["mode"], "offline_post_patch_gate")
            self.assertEqual(report["checks"]["image_hash"]["status"], "skip")
            self.assertEqual(report["checks"]["pe_pre_screen"]["status"], "skip")
            self.assertEqual(report["checks"]["registry_ingest"]["status"], "skip")

    def test_main_ingests_environment_snapshot_into_registry(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            snapshot = root / "environment-snapshot.json"
            snapshot.write_text(
                json.dumps(
                    {
                        "environments": {".local/envs/dance": [{"name": "pillow"}]},
                        "sources": {"deimos": {"containing_repository_commit": "abc"}},
                        "tools": [{"name": "a"}],
                    }
                ),
                encoding="utf-8",
            )
            registry = root / "registry.json"
            output = root / "report.json"
            argv = [
                "gate",
                "--exe",
                str(root / "absent.exe"),
                "--build",
                "b" * 64,
                "--environment-snapshot",
                str(snapshot),
                "--registry",
                str(registry),
                "--output",
                str(output),
            ]
            import io
            from contextlib import redirect_stdout
            from unittest import mock

            with mock.patch.object(sys, "argv", argv):
                with redirect_stdout(io.StringIO()):
                    code = main()
            report = json.loads(output.read_text(encoding="utf-8"))
            self.assertEqual(code, 0)
            self.assertEqual(report["checks"]["registry_ingest"]["status"], "ok")
            self.assertGreaterEqual(report["checks"]["registry_ingest"]["entries"], 3)


if __name__ == "__main__":
    unittest.main()
