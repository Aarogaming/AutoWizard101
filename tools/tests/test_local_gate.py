"""Local gate tests (offline; commands are recorded, never run)."""

import subprocess
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import local_gate  # noqa: E402


class Recorder:
    def __init__(self, fail_on=()):
        self.calls = []
        self.fail_on = fail_on

    def __call__(self, line, **kwargs):
        self.calls.append((line, kwargs))
        failed = any(word in line for word in self.fail_on)
        return subprocess.CompletedProcess(
            line, 1 if failed else 0, stdout="out\nlast line\n", stderr=""
        )


class LocalGateTests(unittest.TestCase):
    def test_build_mode_checks_and_full_mode_tests(self):
        out = Path("C:/tmp/gate")
        quick, env = local_gate.commands("rust", False, out)
        self.assertEqual(quick[0][:2], ["cargo", "check"])
        self.assertIn("--all-targets", quick[0])
        self.assertEqual(env["CARGO_BUILD_JOBS"], "2")
        full, _ = local_gate.commands("rust", True, out)
        self.assertEqual(full[0][:2], ["cargo", "test"])
        build, _ = local_gate.commands("dotnet", False, out)
        self.assertIn("-warnaserror", build[0])
        self.assertTrue(any(arg.startswith("-p:BaseOutputPath=") for arg in build[0]))

    def test_build_output_never_goes_into_the_repository(self):
        out = Path("C:/tmp/gate")
        _, env = local_gate.commands("rust", False, out)
        self.assertFalse(str(env["CARGO_TARGET_DIR"]).startswith(str(local_gate.ROOT)))

    def test_a_failing_check_fails_the_gate_and_keeps_its_tail(self):
        runner = Recorder(fail_on=("cargo",))
        results = local_gate.gate(
            ["rust", "python"],
            head=False,
            full=False,
            out_dir=Path("C:/tmp"),
            runner=runner,
        )
        self.assertFalse(results[0]["ok"])
        self.assertIn("last line", results[0]["tail"])
        self.assertTrue(results[1]["ok"])

    def test_head_mode_checks_a_throwaway_checkout_and_removes_it(self):
        runner = Recorder()
        local_gate.gate(
            ["encoding"], head=True, full=False, out_dir=Path("C:/tmp"), runner=runner
        )
        lines = [call[0] for call in runner.calls]
        self.assertEqual(lines[0][:4], ["git", "worktree", "add", "--detach"])
        checkout = lines[0][4]
        self.assertEqual(runner.calls[1][1]["cwd"], checkout)
        self.assertEqual(lines[-1][:3], ["git", "worktree", "remove"])

    def test_head_mode_restores_dotnet_before_building(self):
        lines, _ = local_gate.commands("dotnet", False, Path("C:/tmp"), restore=True)
        self.assertEqual(lines[0][:2], ["dotnet", "restore"])
        self.assertEqual(lines[1][:2], ["dotnet", "build"])
        plain, _ = local_gate.commands("dotnet", False, Path("C:/tmp"))
        self.assertEqual(len(plain), 1)

    def test_full_dotnet_builds_the_rust_library_its_ffi_tests_load(self):
        lines, env = local_gate.commands("dotnet", True, Path("C:/tmp"))
        self.assertEqual(lines[0][:4], ["cargo", "build", "-p", "maelstrom-ffi"])
        self.assertEqual(lines[-1][:2], ["dotnet", "test"])
        self.assertEqual("target", env["CARGO_TARGET_DIR"])
        quick, _ = local_gate.commands("dotnet", False, Path("C:/tmp"))
        self.assertEqual(1, len(quick))

    def test_missing_tool_is_a_failure_not_a_crash(self):
        def missing(line, **kwargs):
            raise FileNotFoundError(line[0])

        result = local_gate.run_check(
            "rust", Path("."), False, Path("C:/tmp"), runner=missing
        )
        self.assertFalse(result["ok"])
        self.assertIn("tool not found", result["tail"])

    def test_unknown_check_is_rejected(self):
        with self.assertRaises(SystemExit):
            local_gate.main(["--only", "rust,banana"])

    def test_ci_board_claim_and_response_gates_are_available(self):
        self.assertEqual(
            ("rust", "dotnet", "python", "board", "claims", "response", "encoding"),
            local_gate.CHECKS,
        )
        board, _ = local_gate.commands("board", False, Path("C:/tmp"))
        self.assertEqual(
            board[0][1:],
            [
                "tools/check_project_board.py",
                "--allow-missing-local",
                "--strict-claims",
            ],
        )
        claims, _ = local_gate.commands("claims", False, Path("C:/tmp"))
        self.assertEqual(claims[0][1:], ["tools/check_claim_evidence.py", "--strict"])
        response, _ = local_gate.commands("response", False, Path("C:/tmp"))
        self.assertEqual(
            response[0][1:], ["tools/check_response_format.py", "--strict"]
        )

    def test_full_python_builds_the_navigation_bridge_for_ctypes_tests(self):
        lines, env = local_gate.commands("python", True, Path("C:/tmp"))
        self.assertEqual(lines[0][:4], ["cargo", "build", "-p", "maelstrom-navigation"])
        self.assertIn("--offline", lines[0])
        self.assertEqual(lines[-1][:3], [sys.executable, "-m", "unittest"])
        self.assertEqual("target", env["CARGO_TARGET_DIR"])
        quick, quick_env = local_gate.commands("python", False, Path("C:/tmp"))
        self.assertEqual(1, len(quick))
        self.assertEqual({}, quick_env)


if __name__ == "__main__":
    unittest.main()
