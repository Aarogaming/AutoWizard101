"""Unit tests for tools/check_glassbox.py (PROP-GLASSBOX-01)."""

from __future__ import annotations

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
                            "    // vec![1, 2] in comment is allowed\n"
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

    def test_dependency_direction_violation_fails(self):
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
                    "schema_version": 1,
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
        self.assertTrue(any("dependency-direction" in e for e in errs), errs)

    def test_todo_macro_and_hot_path_heap_alloc_fail_hard(self):
        root = self._make_workspace(
            {
                "crates/k": {
                    "cargo": '[package]\nname = "m-k"\n[package.metadata.maelstrom]\nprofile = "kernel"\n',
                    "files": {
                        "src/lib.rs": (
                            '/// hot_path\npub fn bad_hot(x: i32) -> String {\n    format!("{x}")\n}\n'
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
                    "schema_version": 1,
                    "crates": {
                        "m-k": {
                            "profile": "kernel",
                            "unwrap_expect": 0,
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
        self.assertTrue(any("hot_path heap allocation" in e for e in errs), errs)
        self.assertTrue(any("stub forbidden" in e for e in errs), errs)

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

        # Introduce one unannotated unwrap, one undocumented unsafe, and one ambient clock read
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
        # Updating baseline without --allow-increase must refuse regression
        self.assertEqual(
            1,
            check_glassbox.main(
                ["--root", str(root), "--baseline", str(base), "--update-baseline"]
            ),
        )

    def test_real_repository_passes_strict_glassbox_gate(self):
        self.assertEqual(0, check_glassbox.main(["--strict"]))


if __name__ == "__main__":
    unittest.main()
