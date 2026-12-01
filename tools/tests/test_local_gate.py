"""Local gate tests (offline; commands are recorded, never run)."""

import io
import json
import subprocess
import time
import sys
import unittest
from contextlib import redirect_stdout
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
        self.assertEqual(
            quick[0][1:], ["tools/check_glassbox.py", "--strict", "--root", "."]
        )
        self.assertEqual(quick[1][:2], ["cargo", "check"])
        self.assertIn("--all-targets", quick[1])
        self.assertEqual(env["CARGO_BUILD_JOBS"], "2")
        full, _ = local_gate.commands("rust", True, out)
        self.assertEqual(full[1][:2], ["cargo", "test"])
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
        self.assertIn("maelstrom_ffi.dll", lines[1][-1])
        self.assertEqual(lines[-1][:2], ["dotnet", "test"])
        self.assertTrue(env["CARGO_TARGET_DIR"].endswith("ffi-target"))
        quick, _ = local_gate.commands("dotnet", False, Path("C:/tmp"))
        self.assertEqual(1, len(quick))

    def test_staged_changes_select_only_the_checks_they_need(self):
        self.assertEqual(["encoding"], local_gate.area_checks(["docs/INDEX.md"]))
        self.assertEqual(
            ["rust", "encoding"],
            local_gate.area_checks(["crates/maelstrom-core/src/lib.rs"]),
        )
        self.assertEqual(["rust", "encoding"], local_gate.area_checks(["Cargo.lock"]))
        self.assertEqual(
            ["dotnet", "encoding"],
            local_gate.area_checks(
                ["ProjectMaelstrom/ProjectMaelstrom/Utilities/X.cs"]
            ),
        )
        self.assertEqual(
            ["dotnet", "python", "encoding"],
            local_gate.area_checks(
                ["games/w101/primitives.json", "tools/local_gate.py"]
            ),
        )

    def test_coordination_docs_select_board_claim_and_response_checks(self):
        self.assertEqual(
            ["board", "claims", "response", "encoding"],
            local_gate.area_checks(["docs/coordination/claims.json"]),
        )
        self.assertEqual(
            ["board", "claims", "response", "encoding"],
            local_gate.area_checks(["docs/coordination/results/EXAMPLE-01.md"]),
        )

    def test_ffi_abi_changes_also_select_dotnet_checks(self):
        self.assertEqual(
            ["rust", "dotnet", "encoding"],
            local_gate.area_checks(["crates/maelstrom-ffi/src/lib.rs"]),
        )

    def test_program_cli_changes_select_cli_test_classes(self):
        root = self._tree(
            {
                "ProjectMaelstrom/ProjectMaelstrom/Program.cs": "internal static class Program {}\n",
                "ProjectMaelstrom/ProjectMaelstrom.Tests/MaelstromCliTests.cs": "public sealed class MaelstromCliTests {}\n",
                "ProjectMaelstrom/ProjectMaelstrom.Tests/W101HeadingCliTests.cs": "public sealed class W101HeadingCliTests {}\n",
            }
        )
        self.assertEqual(
            ["MaelstromCliTests", "W101HeadingCliTests"],
            local_gate.affected_dotnet(
                ["ProjectMaelstrom/ProjectMaelstrom/Program.cs"], root
            ),
        )

    def test_hook_docs_match_default_mode(self):
        hook = (local_gate.ROOT / ".githooks" / "pre-commit").read_text(
            encoding="utf-8"
        )
        self.assertIn('mode="--affected"', hook)
        self.assertIn("--staged --auto --affected", local_gate.__doc__)

    def test_staged_snapshot_is_a_commit_built_from_the_index(self):
        calls = []

        def fake(line, **kwargs):
            calls.append(line)
            out = {
                "write-tree": "tree123\n",
                "rev-parse": "head456\n",
                "commit-tree": "snap789\n",
                "diff": "crates/a.rs\ntools/b.py\n",
            }[line[1]]
            return subprocess.CompletedProcess(line, 0, stdout=out, stderr="")

        commit, changed, tree = local_gate.staged_snapshot(runner=fake)
        self.assertEqual("tree123", tree)
        self.assertEqual("snap789", commit)
        self.assertEqual(["crates/a.rs", "tools/b.py"], changed)
        self.assertEqual(
            [
                "git",
                "commit-tree",
                "tree123",
                "-p",
                "head456",
                "-m",
                "local gate snapshot",
            ],
            calls[2],
        )

    def test_checks_never_inherit_gits_hook_variables(self):
        import os

        os.environ["GIT_INDEX_FILE"] = "C:/repo/.git/index.lock"
        try:
            self.assertNotIn("GIT_INDEX_FILE", local_gate.clean_env())
            runner = Recorder()
            local_gate.run_check(
                "encoding", Path("."), False, Path("C:/tmp"), runner=runner
            )
            self.assertNotIn("GIT_INDEX_FILE", runner.calls[0][1]["env"])
        finally:
            del os.environ["GIT_INDEX_FILE"]

    def test_python_check_compiles_every_tool_before_testing(self):
        lines, _ = local_gate.commands("python", False, Path("C:/tmp"))
        self.assertEqual(lines[0][1:], ["-m", "compileall", "-q", "tools"])
        self.assertIn("unittest", lines[1])

    def test_a_second_gate_run_waits_for_the_first(self):
        import tempfile
        import threading

        with tempfile.TemporaryDirectory() as folder:
            out = Path(folder)
            order = []
            inside = threading.Event()

            def first():
                with local_gate.gate_lock(out):
                    order.append("first-in")
                    inside.set()
                    time.sleep(0.6)
                    order.append("first-out")

            thread = threading.Thread(target=first)
            thread.start()
            inside.wait(5)
            with local_gate.gate_lock(out, poll_seconds=0.05):
                order.append("second-in")
            thread.join()
            self.assertEqual(["first-in", "first-out", "second-in"], order)

    def test_stamp_adds_a_trailer_only_for_the_tree_that_passed(self):
        import tempfile

        with tempfile.TemporaryDirectory() as folder:
            marker = Path(folder) / "local-gate-pass"
            message = Path(folder) / "MSG"
            calls = []

            def fake_git(*args, keep_index=False):
                calls.append(args)
                if args[0] == "write-tree":
                    self.assertTrue(keep_index)  # must read the commit's own index
                    return current_tree
                return ""

            original = (local_gate.git_output, local_gate.marker_path)
            local_gate.git_output, local_gate.marker_path = fake_git, lambda: marker
            try:
                marker.write_text(
                    json.dumps(dict(tree="abc", checks=["python"], full=True))
                )
                current_tree = "different"
                local_gate.stamp(message)
                self.assertFalse(any(c[0] == "interpret-trailers" for c in calls))
                self.assertTrue(marker.exists())
                current_tree = "abc"
                local_gate.stamp(message)
                trailer = [c for c in calls if c[0] == "interpret-trailers"][0]
                self.assertIn("Local-Gate: passed (python; full; tree abc)", trailer)
                self.assertFalse(marker.exists())
            finally:
                local_gate.git_output, local_gate.marker_path = original

    def test_audit_lists_commits_without_a_stamp(self):
        original = local_gate.git_output
        local_gate.git_output = lambda *args, keep_index=False: (
            "aaa1111\tAaron\tpassed (python; full; tree x)\tfeat: gated\n"
            "bbb2222\tAaron\t\tfix: skipped the hook"
        )
        try:
            missing = local_gate.audit("x..y")
        finally:
            local_gate.git_output = original
        self.assertEqual(["bbb2222"], [m["commit"] for m in missing])

    def test_default_audit_exempts_history_older_than_the_stamping_hook(self):
        original = local_gate.git_output
        calls = []

        def fake(*args, keep_index=False):
            calls.append(args)
            if args[:2] == ("log", "--diff-filter=A"):
                return "hook\n"
            if args[0] == "show":
                return "2026-11-27T11:33:00-05:00"
            return ""

        local_gate.git_output = fake
        try:
            with redirect_stdout(io.StringIO()):
                self.assertEqual(0, local_gate.main(["--audit"]))
        finally:
            local_gate.git_output = original
        listing = [c for c in calls if c[0] == "log" and "--no-merges" in c][0]
        self.assertIn("--since=2026-11-27T11:33:00-05:00", listing)
        self.assertEqual("hook..HEAD", listing[-1])

    def _tree(self, files):
        import tempfile

        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        root = Path(folder.name)
        for name, text in files.items():
            (root / name).parent.mkdir(parents=True, exist_ok=True)
            (root / name).write_text(text, encoding="utf-8")
        return root

    def test_rust_tests_the_changed_crate_and_its_dependents_only(self):
        root = self._tree(
            {
                "crates/core/Cargo.toml": '[package]\nname = "m-core"\n',
                "crates/w101/Cargo.toml": '[package]\nname = "m-w101"\n[dependencies]\nm-core = { path = "../core" }\n',
                "crates/plat/Cargo.toml": '[package]\nname = "m-plat"\n[dependencies]\nm-w101 = { path = "../w101" }\n',
                "crates/ide/Cargo.toml": '[package]\nname = "m-ide"\n',
            }
        )
        self.assertEqual(
            ["m-plat", "m-w101"],
            local_gate.affected_rust(["crates/w101/src/lib.rs"], root),
        )
        self.assertEqual(
            ["m-ide"], local_gate.affected_rust(["crates/ide/src/a.rs"], root)
        )
        # core feeds w101 and plat; with ide untouched that is still a subset, not everything
        self.assertEqual(
            ["m-core", "m-plat", "m-w101"],
            local_gate.affected_rust(["crates/core/src/x.rs"], root),
        )
        for workspace in ("Cargo.lock", "MaelstromNavigation/rust/x.rs"):
            self.assertEqual(
                local_gate.ALL_TESTS, local_gate.affected_rust([workspace], root)
            )

    def test_python_tests_the_changed_tool_and_its_importers_only(self):
        files = {f"tools/tests/test_other{i}.py": "import os\n" for i in range(6)}
        files.update(
            {
                "tools/thing.py": "x = 1\n",
                "tools/tests/test_thing.py": "import thing\n",
                "tools/tests/test_user.py": "from thing import x\n",
            }
        )
        root = self._tree(files)
        self.assertEqual(
            ["test_thing.py", "test_user.py"],
            local_gate.affected_python(["tools/thing.py"], root),
        )
        self.assertEqual([], local_gate.affected_python(["tools/untested.py"], root))
        self.assertEqual(
            local_gate.ALL_TESTS,
            local_gate.affected_python(["tools/fixtures/a.json"], root),
        )

    def test_dotnet_tests_classes_that_mention_a_changed_type(self):
        root = self._tree(
            {
                "ProjectMaelstrom/ProjectMaelstrom/Utilities/Planner.cs": "internal sealed record TurnPlan(int A);\ninternal static class Planner {}\n",
                "ProjectMaelstrom/ProjectMaelstrom.Tests/PlannerTests.cs": "public sealed class PlannerTests { TurnPlan p; }\n",
                "ProjectMaelstrom/ProjectMaelstrom.Tests/MatrixTests.cs": "public sealed class MatrixTests { Planner q; }\n",
                "ProjectMaelstrom/ProjectMaelstrom.Tests/OtherTests.cs": "public sealed class OtherTests { }\n",
            }
        )
        self.assertEqual(
            ["MatrixTests", "PlannerTests"],
            local_gate.affected_dotnet(
                ["ProjectMaelstrom/ProjectMaelstrom/Utilities/Planner.cs"], root
            ),
        )
        self.assertEqual(
            ["OtherTests"],
            local_gate.affected_dotnet(
                ["ProjectMaelstrom/ProjectMaelstrom.Tests/OtherTests.cs"], root
            ),
        )
        self.assertEqual(
            local_gate.ALL_TESTS,
            local_gate.affected_dotnet(
                ["ProjectMaelstrom/ProjectMaelstrom/Resources/a.json"], root
            ),
        )
        self.assertEqual(
            local_gate.ALL_TESTS,
            local_gate.affected_dotnet(
                ["ProjectMaelstrom/ProjectMaelstrom/Utilities/Gone.cs"], root
            ),
        )

    def test_only_shared_build_checks_take_a_lock(self):
        import tempfile

        with tempfile.TemporaryDirectory() as folder:
            out = Path(folder)
            runner = Recorder()
            local_gate.run_check("python", Path("."), False, out, runner=runner)
            local_gate.run_check("encoding", Path("."), False, out, runner=runner)
            self.assertEqual([], sorted(p.name for p in out.glob("*.lock")))
            local_gate.run_check("rust", Path("."), False, out, runner=runner)
            local_gate.run_check("dotnet", Path("."), False, out, runner=runner)
            self.assertEqual(
                ["dotnet.lock", "rust.lock"], sorted(p.name for p in out.glob("*.lock"))
            )

    def test_selected_tests_become_targeted_commands(self):
        out = Path("C:/tmp")
        rust, _ = local_gate.commands("rust", False, out, tests=["m-a", "m-b"])
        self.assertEqual(
            ["cargo", "test", "--offline", "--no-fail-fast", "-p", "m-a", "-p", "m-b"],
            rust[1],
        )
        dotnet, _ = local_gate.commands("dotnet", False, out, tests=["PlannerTests"])
        self.assertIn("FullyQualifiedName~.PlannerTests.", dotnet[-1])
        self.assertEqual("test", dotnet[-1][1])
        build_only, _ = local_gate.commands("dotnet", False, out, tests=[])
        self.assertEqual("build", build_only[-1][1])
        python, _ = local_gate.commands("python", False, out, tests=["test_a.py"])
        self.assertEqual(2, len(python))
        self.assertEqual("test_a.py", python[1][-1])
        everything, _ = local_gate.commands(
            "rust", False, out, tests=local_gate.ALL_TESTS
        )
        self.assertIn("--workspace", everything[1])

    def test_auto_needs_staged(self):
        with self.assertRaises(SystemExit):
            local_gate.main(["--auto"])
        with self.assertRaises(SystemExit):
            local_gate.main(["--head", "--staged"])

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
        self.assertEqual(lines[0][1:], ["-m", "compileall", "-q", "tools"])
        self.assertEqual(lines[1][:4], ["cargo", "build", "-p", "maelstrom-navigation"])
        self.assertIn("--offline", lines[1])
        self.assertEqual(lines[-1][:3], [sys.executable, "-m", "unittest"])
        self.assertEqual("target", env["CARGO_TARGET_DIR"])

    def test_rust_check_runs_tier0_glassbox_gate_before_cargo(self):
        lines, _ = local_gate.commands("rust", False, Path("C:/tmp"))
        self.assertEqual(
            [sys.executable, "tools/check_glassbox.py", "--strict", "--root", "."],
            lines[0],
        )
        self.assertEqual(
            ["rust", "encoding"], local_gate.area_checks(["native-policy.toml"])
        )

    def test_audit_exempts_only_pinned_historical_commits_and_catches_new_unstamped(
        self,
    ):
        exempt_sha = "b75d020af00671b636185d4451851685aaea4e7b"
        new_bad_sha = "1111111111111111111111111111111111111111"
        good_sha = "2222222222222222222222222222222222222222"

        def fake_git(*args, **kwargs):
            return "\n".join(
                [
                    f"{exempt_sha}\tAaron\t\tfix: historical commit",
                    f"{new_bad_sha}\tDev\t\tfeat: bypassed hook",
                    f"{good_sha}\tDev\tpassed (rust; affected)\tfeat: gated",
                ]
            )

        blocking = local_gate.audit("HEAD~3..HEAD", git_fn=fake_git)
        self.assertEqual(len(blocking), 1)
        self.assertEqual(blocking[0]["commit"], "11111111")

        strict_all = local_gate.audit(
            "HEAD~3..HEAD",
            include_historical_exemptions=True,
            git_fn=fake_git,
        )
        self.assertEqual(len(strict_all), 2)


if __name__ == "__main__":
    unittest.main()
