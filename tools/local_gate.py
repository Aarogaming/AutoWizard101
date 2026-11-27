"""Local gate: the checks CI runs, run here before a commit lands (offline, sequential, bounded).

CI (.github/workflows/ci.yml) only runs on pushes and pull requests to main, so work that stays on a
local branch is never checked there. This runs the same families of checks locally:

  rust      cargo check --workspace --all-targets   (--full: cargo test --workspace)
  dotnet    warnings-as-errors build of the test project (--full: dotnet test)
  python    python -m unittest discover -s tools/tests (--full: build maelstrom-navigation first)
  board     python tools/check_project_board.py --allow-missing-local --strict-claims
  claims    python tools/check_claim_evidence.py --strict
  response  python tools/check_response_format.py --strict
  encoding  python tools/check_text_encoding.py --quiet

The node and MaelstromToolkit CI jobs are not part of this offline Python/C#/Rust gate.
--head runs everything in a throwaway checkout of HEAD, so other agents' uncommitted files in the
shared checkout can neither break nor hide the result; that is the question "does what is committed
build?". --staged does the same for exactly what is staged (the commit about to be made), and --auto
runs only the checks whose areas the staged change touches. The pre-commit hook (.githooks/pre-commit)
runs `--staged --auto`; set MAELSTROM_GATE_FULL=1 to make it run the test suites too. C#/Rust build
outputs go outside the repository by default, except that --full builds the Rust FFI and navigation
bridges into target/ because the C#/Python loaders resolve them there, so a running Maelstrom that
locks bin/Release does not fail the gate. Exit code 0 only when every selected check passes. Nothing
here touches the game or installs anything.

Usage: python tools/local_gate.py [--head | --staged [--auto]] [--full] [--only rust,dotnet,python,board,claims,response,encoding]
                                  [--out <dir>] [--report <file.json>]
"""

import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CHECKS = ("rust", "dotnet", "python", "board", "claims", "response", "encoding")
TEST_PROJECT = "ProjectMaelstrom/ProjectMaelstrom.Tests/ProjectMaelstrom.Tests.csproj"


def commands(check, full, out_dir, restore=False):
    """The command lines (and extra environment) for one check."""
    if check == "rust":
        env = {
            "CARGO_BUILD_JOBS": "2",
            "CARGO_TARGET_DIR": str(out_dir / "cargo-target"),
        }
        verb = (
            ["test", "--workspace", "--offline", "--no-fail-fast"]
            if full
            else ["check", "--workspace", "--offline", "--all-targets"]
        )
        return [["cargo", *verb]], env
    if check == "dotnet":
        env = {"DOTNET_PROCESSOR_COUNT": "2"}
        common = [
            "-c",
            "Release",
            "--no-restore",
            "-m:1",
            "-p:UseSharedCompilation=false",
            "-warnaserror",
            f"-p:BaseOutputPath={out_dir / 'dotnet-bin'}{os.sep}",
        ]
        verb = "test" if full else "build"
        # A fresh checkout (--head) has no restore output yet: restore first (from the local cache).
        steps = [["dotnet", "restore", TEST_PROJECT]] if restore else []
        if full:
            # The FFI tests load target/release/maelstrom_ffi.dll, which the project copies only when it
            # exists. Build it once into the shared output folder (incremental across runs) and copy it
            # into the checkout, so they run instead of failing for want of the library.
            ffi_target = out_dir / "ffi-target"
            steps.append(
                ["cargo", "build", "-p", "maelstrom-ffi", "--release", "--offline"]
            )
            steps.append(
                [
                    sys.executable,
                    "-c",
                    "import shutil,pathlib,sys;d=pathlib.Path('target/release');d.mkdir(parents=True,exist_ok=True);"
                    "shutil.copy2(sys.argv[1],d/'maelstrom_ffi.dll')",
                    str(ffi_target / "release" / "maelstrom_ffi.dll"),
                ]
            )
            env["CARGO_BUILD_JOBS"] = "2"
            env["CARGO_TARGET_DIR"] = str(ffi_target)
        return [*steps, ["dotnet", verb, TEST_PROJECT, *common]], env
    if check == "python":
        # Compile every tool first: a syntax error in a script no test imports still fails the gate.
        steps = [[sys.executable, "-m", "compileall", "-q", "tools"]]
        env = {}
        if full:
            # tools/mn_ffi.py loads target/debug/maelstrom_navigation.dll; build it in --full
            # so the ctypes bridge tests run instead of skipping on a fresh checkout.
            steps.append(["cargo", "build", "-p", "maelstrom-navigation", "--offline"])
            env = {"CARGO_BUILD_JOBS": "2", "CARGO_TARGET_DIR": "target"}
        steps.append(
            [
                sys.executable,
                "-m",
                "unittest",
                "discover",
                "-s",
                "tools/tests",
                "-p",
                "test_*.py",
            ]
        )
        return steps, env
    if check == "board":
        return [
            [
                sys.executable,
                "tools/check_project_board.py",
                "--allow-missing-local",
                "--strict-claims",
            ]
        ], {}
    if check == "claims":
        return [[sys.executable, "tools/check_claim_evidence.py", "--strict"]], {}
    if check == "response":
        return [[sys.executable, "tools/check_response_format.py", "--strict"]], {}
    if check == "encoding":
        return [[sys.executable, "tools/check_text_encoding.py", "--quiet"]], {}
    raise ValueError(f"unknown check {check}")


def clean_env():
    """The environment without Git's per-command variables. A hook runs with GIT_INDEX_FILE and similar
    set; letting a build or a git command in the throwaway checkout inherit them could touch the real
    index."""
    return {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}


def area_checks(paths):
    """Checks a change to these repository paths needs (encoding always)."""
    checks = []
    if any(
        p.startswith("crates/")
        or p in ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml")
        for p in paths
    ):
        checks.append("rust")
    if any(
        p.startswith(("ProjectMaelstrom/", "MaelstromNavigation/", "games/"))
        or p.endswith((".cs", ".csproj", ".props", ".targets"))
        for p in paths
    ):
        checks.append("dotnet")
    if any(p.startswith("tools/") or p.endswith(".py") for p in paths):
        checks.append("python")
    checks.append("encoding")
    return checks


def staged_snapshot(runner=subprocess.run):
    """(commit, changed paths) for exactly what is staged: a dangling commit object built from the
    index (the hook's own index when run as a hook), with HEAD as its parent."""

    def git(*args):
        done = runner(
            ["git", *args],
            cwd=str(ROOT),
            capture_output=True,
            text=True,
            env=dict(os.environ),
        )
        if done.returncode != 0:
            raise RuntimeError(f"git {args[0]} failed: " + (done.stderr or "").strip())
        return (done.stdout or "").strip()

    tree = git("write-tree")
    parent = git("rev-parse", "HEAD")
    commit = git("commit-tree", tree, "-p", parent, "-m", "local gate snapshot")
    changed = [p for p in git("diff", "--cached", "--name-only").splitlines() if p]
    return commit, changed


def run_check(check, cwd, full, out_dir, runner=subprocess.run, restore=False):
    """Runs one check; returns a result record with the tail of its output."""
    lines, env = commands(check, full, out_dir, restore)
    started = time.monotonic()
    tail = ""
    ok = True
    for line in lines:
        try:
            done = runner(
                line,
                cwd=str(cwd),
                env={**clean_env(), **env},
                capture_output=True,
                text=True,
                encoding="utf-8",
                errors="replace",
            )
        except FileNotFoundError as error:
            return {
                "check": check,
                "ok": False,
                "seconds": 0.0,
                "tail": f"tool not found: {error}",
            }
        output = (done.stdout or "") + (done.stderr or "")
        lines_out = output.strip().splitlines()
        # Every failure/error line (deduplicated, at most 30) plus the last lines for context.
        flagged = list(
            dict.fromkeys(
                text.strip()
                for text in lines_out
                if " error " in text
                or text.lstrip().startswith(("FAIL:", "ERROR:", "error["))
            )
        )[:30]
        tail = "\n".join(flagged + lines_out[-6:])
        if done.returncode != 0:
            ok = False
            break
    return {
        "check": check,
        "ok": ok,
        "seconds": round(time.monotonic() - started, 1),
        "tail": tail,
    }


def head_checkout(runner=subprocess.run, ref="HEAD"):
    """A detached throwaway checkout of `ref` (outside the repository)."""
    path = Path(tempfile.mkdtemp(prefix="maelstrom-gate-")) / "head"
    done = runner(
        ["git", "worktree", "add", "--detach", str(path), ref],
        cwd=str(ROOT),
        capture_output=True,
        text=True,
        env=clean_env(),
    )
    if done.returncode != 0:
        raise RuntimeError(
            "could not create a HEAD checkout: " + (done.stderr or "").strip()
        )
    return path


def remove_checkout(path, runner=subprocess.run):
    runner(
        ["git", "worktree", "remove", "--force", str(path)],
        cwd=str(ROOT),
        capture_output=True,
        text=True,
        env=clean_env(),
    )
    shutil.rmtree(path.parent, ignore_errors=True)


def gate(selected, head, full, out_dir, runner=subprocess.run, ref="HEAD"):
    """Runs the selected checks in a throwaway checkout of `ref` (head=True) or in the shared checkout."""
    cwd = head_checkout(runner, ref) if head else ROOT
    try:
        return [
            run_check(check, cwd, full, out_dir, runner, restore=head)
            for check in selected
        ]
    finally:
        if head:
            remove_checkout(cwd, runner)


def main(argv=None):
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument(
        "--head", action="store_true", help="check a clean checkout of HEAD"
    )
    parser.add_argument(
        "--staged",
        action="store_true",
        help="check exactly what is staged (the commit about to be made)",
    )
    parser.add_argument(
        "--auto",
        action="store_true",
        help="with --staged: only the checks for the areas the staged change touches",
    )
    parser.add_argument(
        "--full", action="store_true", help="run test suites, not only builds"
    )
    parser.add_argument(
        "--only",
        default=",".join(CHECKS),
        help="comma-separated subset of " + ", ".join(CHECKS),
    )
    parser.add_argument(
        "--out", type=Path, default=Path(tempfile.gettempdir()) / "maelstrom-gate-out"
    )
    parser.add_argument("--report", type=Path)
    args = parser.parse_args(argv)
    selected = [name.strip() for name in args.only.split(",") if name.strip()]
    unknown = [name for name in selected if name not in CHECKS]
    if unknown:
        parser.error("unknown check(s): " + ", ".join(unknown))
    if args.auto and not args.staged:
        parser.error("--auto needs --staged")
    if args.head and args.staged:
        parser.error("use --head or --staged, not both")
    ref = "HEAD"
    if args.staged:
        ref, changed = staged_snapshot()
        if args.auto:
            wanted = area_checks(changed)
            selected = [name for name in selected if name in wanted]
        print(
            f"gate: staged snapshot of {len(changed)} file(s); checks: {', '.join(selected)}"
        )
    args.out.mkdir(parents=True, exist_ok=True)
    results = gate(selected, args.head or args.staged, args.full, args.out, ref=ref)
    for result in results:
        print(
            f"{'PASS' if result['ok'] else 'FAIL'}  {result['check']:<8} {result['seconds']:>6}s"
        )
        if not result["ok"]:
            print("      " + result["tail"].replace("\n", "\n      "))
    passed = all(result["ok"] for result in results)
    if args.report:
        args.report.write_text(
            json.dumps(
                {
                    "head": args.head,
                    "staged": args.staged,
                    "full": args.full,
                    "passed": passed,
                    "results": results,
                },
                indent=2,
            ),
            encoding="utf-8",
        )
    print("gate:", "passed" if passed else "FAILED")
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main())
