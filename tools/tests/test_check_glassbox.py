"""Unit tests for tools/check_glassbox.py (PROP-GLASSBOX-01)."""

from __future__ import annotations

import contextlib
import io
import json
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import check_glassbox  # noqa: E402


class CheckGlassboxTests(unittest.TestCase):
    def _make_workspace(self, crates: dict[str, dict[str, str]]) -> Path:
        td = tempfile.TemporaryDirectory()
        self.addCleanup(td.cleanup)
        root = Path(td.name)
        members = ", ".join(f'"{rel}"' for rel in sorted(crates))
        (root / "Cargo.toml").write_text(
            f'[workspace]\nmembers = [{members}]\nresolver = "2"\n',
            encoding="utf-8",
        )
        for rel, spec in crates.items():
            cdir = root / rel
            (cdir / "src").mkdir(parents=True, exist_ok=True)
            (cdir / "Cargo.toml").write_text(spec["cargo"], encoding="utf-8")
            for fname, body in spec.get("files", {}).items():
                target = cdir / fname
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_text(body, encoding="utf-8")
        return root

    def test_valid_workspace_profiles_and_dependencies_pass(self):
        root = self._make_workspace(
            {
                "crates/k": {
                    "cargo": '[package]\nname = "m-k"\n[package.metadata.maelstrom]\nprofile = "kernel"\n',
                    "files": {
                        "src/lib.rs": (
                            "/// hot_path\npub fn fast(a: u64, b: u64) -> u64 {\n"
                            "    // vec![1, 2] and x.lock() in comment are allowed\n"
                            "    a ^ b\n"
                            "}\n"
                            "#[cfg(test)]\nmod tests {\n"
                            '    #[test] fn t() { let _ = vec![1].first().unwrap(); todo!("in test") }\n'
                            "}\n"
                        )
                    },
                },
                "crates/c": {
                    "cargo": (
                        '[package]\nname = "m-c"\n[package.metadata.maelstrom]\nprofile = "control"\n'
                        '[dependencies]\nm-k = { path = "../k" }\n'
                    ),
                    "files": {
                        "src/lib.rs": "pub fn run() -> Option<u32> { Some(1) }\n",
                        "src/main.rs": "fn main() { let _ = std::time::Instant::now(); }\n",
                    },
                },
            }
        )
        base = root / "tools" / "glassbox_baseline.json"
        base.parent.mkdir(parents=True, exist_ok=True)
        with contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(
                0,
                check_glassbox.main(
                    ["--root", str(root), "--baseline", str(base), "--update-baseline"]
                ),
            )
        ok, measured, errs, notices = check_glassbox.check_workspace(
            root, base, strict=True
        )
        self.assertTrue(ok, errs)
        self.assertEqual([], notices)
        self.assertEqual(0, measured["m-c"].ambient_authority)

    def test_dependency_direction_exact_set_ratchet_catches_new_and_stale_edges(self):
        root = self._make_workspace(
            {
                "crates/k": {
                    "cargo": (
                        '[package]\nname = "m-k"\n[package.metadata.maelstrom]\nprofile = "kernel"\n'
                        '[dependencies]\nm-p = { path = "../p" }\n'
                    ),
                    "files": {"src/lib.rs": "pub fn k() {}\n"},
                },
                "crates/p": {
                    "cargo": '[package]\nname = "m-p"\n[package.metadata.maelstrom]\nprofile = "presentation"\n',
                    "files": {"src/lib.rs": "pub fn p() {}\n"},
                },
            }
        )
        base = root / "base.json"
        base.write_text(
            json.dumps(
                {
                    "schema_version": 2,
                    "dep_direction_violations": [],
                    "crates": {
                        "m-k": {
                            "profile": "kernel",
                            "unwrap_expect": 0,
                            "undocumented_unsafe": 0,
                            "ambient_authority": 0,
                        },
                        "m-p": {
                            "profile": "presentation",
                            "unwrap_expect": 0,
                            "undocumented_unsafe": 0,
                            "ambient_authority": 0,
                        },
                    },
                }
            ),
            encoding="utf-8",
        )
        ok, _, errs, _ = check_glassbox.check_workspace(root, base, strict=True)
        self.assertFalse(ok)
        self.assertTrue(any("dependency-direction violation" in e for e in errs), errs)

        # Remove the violating edge, but leave a stale baseline violation -> exact-set ratchet must fail!
        (root / "crates/k/Cargo.toml").write_text(
            '[package]\nname = "m-k"\n[package.metadata.maelstrom]\nprofile = "kernel"\n',
            encoding="utf-8",
        )
        base.write_text(
            json.dumps(
                {
                    "schema_version": 2,
                    "dep_direction_violations": ["m-k (kernel) -> m-p (presentation)"],
                    "crates": {
                        "m-k": {
                            "profile": "kernel",
                            "unwrap_expect": 0,
                            "undocumented_unsafe": 0,
                            "ambient_authority": 0,
                        },
                        "m-p": {
                            "profile": "presentation",
                            "unwrap_expect": 0,
                            "undocumented_unsafe": 0,
                            "ambient_authority": 0,
                        },
                    },
                }
            ),
            encoding="utf-8",
        )
        ok_stale, _, errs_stale, _ = check_glassbox.check_workspace(
            root, base, strict=True
        )
        self.assertFalse(ok_stale)
        self.assertTrue(
            any(
                "resolved dependency-direction baseline entry" in e for e in errs_stale
            ),
            errs_stale,
        )

    def test_todo_macro_and_hot_path_alloc_lock_clone_unwrap_fail_hard(self):
        root = self._make_workspace(
            {
                "crates/k": {
                    "cargo": '[package]\nname = "m-k"\n[package.metadata.maelstrom]\nprofile = "kernel"\n',
                    "files": {
                        "src/lib.rs": (
                            '/// hot_path\npub fn bad_alloc(x: i32) -> String {\n    format!("{x}")\n}\n'
                            "/// hot_path\npub fn bad_lock(m: &std::sync::Mutex<u32>) -> u32 {\n    *m.lock().unwrap()\n}\n"
                            "pub fn stubby() {\n    todo!()\n}\n"
                        )
                    },
                }
            }
        )
        base = root / "base.json"
        base.write_text(
            json.dumps(
                {
                    "schema_version": 2,
                    "dep_direction_violations": [],
                    "crates": {
                        "m-k": {
                            "profile": "kernel",
                            "unwrap_expect": 10,
                            "undocumented_unsafe": 0,
                            "ambient_authority": 0,
                        }
                    },
                }
            ),
            encoding="utf-8",
        )
        ok, _, errs, _ = check_glassbox.check_workspace(root, base, strict=True)
        self.assertFalse(ok)
        self.assertEqual(
            2,
            sum(1 for e in errs if "hot_path banned alloc/lock/unwrap" in e),
            errs,
        )
        self.assertTrue(any("stub forbidden" in e for e in errs), errs)

    def test_native_policy_enforces_exact_version_owners_and_kernel_ban(self):
        td = tempfile.TemporaryDirectory()
        self.addCleanup(td.cleanup)
        root = Path(td.name)
        meta = {
            "x86_64-pc-windows-msvc": {
                "workspace_members": ["m-plat 0.1.0", "m-core 0.1.0"],
                "packages": [
                    {
                        "id": "m-plat 0.1.0",
                        "name": "m-plat",
                        "version": "0.1.0",
                        "links": None,
                        "dependencies": [{"name": "foo-sys"}],
                    },
                    {
                        "id": "m-core 0.1.0",
                        "name": "m-core",
                        "version": "0.1.0",
                        "links": None,
                        "dependencies": [],
                    },
                    {
                        "id": "foo-sys 1.2.3",
                        "name": "foo-sys",
                        "version": "1.2.3",
                        "links": "foo",
                        "dependencies": [],
                    },
                ],
                "resolve": {
                    "nodes": [
                        {"id": "m-plat 0.1.0", "deps": [{"pkg": "foo-sys 1.2.3"}]},
                        {"id": "m-core 0.1.0", "deps": []},
                        {"id": "foo-sys 1.2.3", "deps": []},
                    ]
                },
            }
        }
        policy = root / "native-policy.toml"
        # 1. Valid policy passes
        policy.write_text(
            'targets = ["x86_64-pc-windows-msvc"]\n'
            "[[allowed]]\n"
            'name = "foo-sys"\nversion = "1.2.3"\n'
            'justification = "Valid native adapter"\n'
            'owning_adapter = ["m-plat"]\n',
            encoding="utf-8",
        )
        self.assertEqual([], check_glassbox.check_native_policy(root, policy, meta))

        # 2. Version drift fails
        policy.write_text(
            'targets = ["x86_64-pc-windows-msvc"]\n'
            "[[allowed]]\n"
            'name = "foo-sys"\nversion = "1.2.0"\n'
            'justification = "Stale version"\n'
            'owning_adapter = ["m-plat"]\n',
            encoding="utf-8",
        )
        errs_ver = check_glassbox.check_native_policy(root, policy, meta)
        self.assertTrue(any("undeclared package" in e for e in errs_ver), errs_ver)

        # 3. Pure kernel crate listed in owning_adapter fails
        policy.write_text(
            'targets = ["x86_64-pc-windows-msvc"]\n'
            "[[allowed]]\n"
            'name = "foo-sys"\nversion = "1.2.3"\n'
            'justification = "Bad kernel leak"\n'
            'owning_adapter = ["maelstrom-core"]\n',
            encoding="utf-8",
        )
        errs_kern = check_glassbox.check_native_policy(root, policy, meta)
        self.assertTrue(any("pure kernel crate" in e for e in errs_kern), errs_kern)

    def test_ratchets_catch_unwrap_unsafe_and_ambient_regressions_while_honoring_escape_hatches(
        self,
    ):
        root = self._make_workspace(
            {
                "crates/k": {
                    "cargo": '[package]\nname = "m-k"\n[package.metadata.maelstrom]\nprofile = "kernel"\n',
                    "files": {
                        "src/lib.rs": (
                            "pub fn ok_escapes(v: Option<i32>, p: *const u8) -> i32 {\n"
                            "    // INFALLIBLE: bounded const\n"
                            "    let a = v.unwrap();\n"
                            "    // SAFETY: caller upholds non-null pointer\n"
                            "    let _ = unsafe { *p };\n"
                            "    a\n"
                            "}\n"
                        )
                    },
                }
            }
        )
        base = root / "base.json"
        with contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(
                0,
                check_glassbox.main(
                    ["--root", str(root), "--baseline", str(base), "--update-baseline"]
                ),
            )
        ok, measured, errs, _ = check_glassbox.check_workspace(root, base, strict=True)
        self.assertTrue(ok, errs)
        self.assertEqual(0, measured["m-k"].unwrap_expect)
        self.assertEqual(0, measured["m-k"].undocumented_unsafe)

        (root / "crates/k/src/lib.rs").write_text(
            "pub fn regressed(v: Option<i32>, p: *const u8) -> i32 {\n"
            "    let a = v.unwrap();\n"
            "    let _ = unsafe { *p };\n"
            "    let _ = std::time::Instant::now();\n"
            "    a\n"
            "}\n",
            encoding="utf-8",
        )
        ok2, _, errs2, _ = check_glassbox.check_workspace(root, base, strict=True)
        self.assertFalse(ok2)
        self.assertEqual(3, len(errs2), errs2)
        with contextlib.redirect_stderr(io.StringIO()):
            self.assertEqual(
                1,
                check_glassbox.main(
                    ["--root", str(root), "--baseline", str(base), "--update-baseline"]
                ),
            )

    def test_real_repository_passes_strict_glassbox_gate(self):
        with contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(0, check_glassbox.main(["--strict"]))


if __name__ == "__main__":
    unittest.main()
