# CLAUDE-RUST-CHECKERS-02 — offline repository checkers in Rust

Owner: Claude. Assigned directly by the repository owner on 2026-12-03 ("continue porting the
remaining python and C# to rust"). The coordinator may register this in `claims.json`; this brief
does not edit that file.

## Lane

Offline, read-only repository checkers whose Python entry points have no caller besides their own
tests. Not in this lane: the game-pack engine and `runner_main.rs` (Gemini, P-28), the Studio
(`crates/maelstrom-ide`, Codex), runtime, capture, input, packaging or installer code, and any file
another agent has uncommitted changes in.

## Owned paths

- `crates/xtask/src/capability_checks.rs`, `crates/xtask/src/main.rs`,
  `crates/xtask/retired_paths.txt`
- `tools/check_capability_inventory.py`, `tools/tests/test_check_capability_inventory.py`
- `tools/check_fixture_integrity.py`, `tools/tests/test_fixture_integrity.py`
- `tools/check_desktop_package.py`, `tools/tests/test_check_desktop_package.py`
- `crates/xtask/src/integration_map_checks.rs`
- `tools/check_w101_integration_map.py`, `tools/tests/test_w101_integration_map.py`
- `docs/W101_CAPABILITY_INTEGRATION_MAP.md` (the instruction naming the checker only)
- `crates/maelstrom-platform/src/loop_timing.rs`, and its registration in `lib.rs` and
  `runner_main.rs`
- `tools/loop_timing_report.py`, `tools/tests/test_loop_timing_report.py`
- `crates/maelstrom-platform/src/fixture_integrity.rs`,
  `crates/maelstrom-platform/src/desktop_package_audit.rs` (comments and tests only)
- `docs/INDEX.md`, `docs/REPOSITORY_REUSE_REVIEW.md`
- this brief

Also owned: `crates/maelstrom-fallback/src/combat_receipt_audit.rs`,
`crates/maelstrom-fallback/src/bin/maelstrom-combat-audit.rs`, its line in that crate's `lib.rs`,
`tools/audit_combat_turn_receipts.py` and `tools/tests/test_audit_combat_turn_receipts.py`;
`crates/maelstrom-fallback/src/combat_decision_check.rs`,
`crates/maelstrom-fallback/src/bin/maelstrom-combat-decision.rs`,
`tools/verify_combat_decision.py` and `tools/tests/test_verify_combat_decision.py`;
`crates/maelstrom-fallback/src/turn_calibration.rs`,
`crates/maelstrom-fallback/src/bin/maelstrom-turn-calibration.rs`,
`tools/turn_calibration.py`, `tools/tests/test_turn_calibration.py` and
`docs/coordination/results/TURN-OBSERVATION-CALIBRATION-01.md` (the instruction naming the tool);
`crates/maelstrom-fallback/src/input_comparison.rs`, `src/sha256.rs`,
`src/bin/maelstrom-input-compare.rs`, `routine_replay.rs` (the hash moving out), `Cargo.toml`,
`tools/compare_game_inputs.py`, `tools/tests/test_compare_game_inputs.py` and
`docs/GAME_WORKSPACES.md` (the instruction naming the tool).

Packaging, with the owner's approval of 2026-12-04: `scripts/build_desktop.ps1` and
`desktop_package_audit.rs` stop listing `tools/check_project_board.py`. The package carries no
`docs/coordination/` board for it to check and nothing packaged calls it. The other copied tools stay:
the package does not ship `maelstrom-runner`, so their Rust versions are not available there.

## Rule for each slice

Port or confirm the Rust check, show it agrees with the Python one on the repository and on injected
failures, then delete the Python entry point and record it in `retired_paths.txt`.

`runner_main.rs` was touched once, while idle, to drop the two help lines naming retired files.

## Slices

| Slice | Rust | Compared on | Differences |
| --- | --- | --- | --- |
| Capability audit | `cargo xtask verify-capabilities`, in `cargo xtask check` | repository and nine injected defects: identical error lines | no argument for another inventory file |
| Fixture integrity | `maelstrom-runner --verify-fixture-manifest` | repository pack and seven failures: same exit codes and verdicts | JSON key order; wording of file and parse errors |
| Desktop package audit | `maelstrom-runner --check-desktop-package` | repository script and four broken ones: same exit codes and report apart from the script path | root comes from `--root` or the working folder |
| W101 integration map | `cargo xtask verify-integration-map`, in `cargo xtask check` | a mirror of the referenced files, unchanged and with 29 injected defects: identical output and exit codes | no `--plan` argument; Rust also refuses duplicate keys, files over 1 MiB and a `schema_version` of `true` or `1.0` |
| Loop timing report | `maelstrom-runner --loop-timing` | six synthetic play reports, an empty folder and the default folder: identical table output | JSON stage keys are sorted; a missing named folder is an error; reports over 32 MiB are skipped; a missing percentile shows `-`. No saved report on this PC carried timing yet |
| Combat turn receipt audit | `cargo run -p maelstrom-fallback --bin maelstrom-combat-audit -- <run folder>... --output <new.json>` | 29 saved receipts one at a time and one combined run: same reports, and the same exit codes | reasons are listed in sorted order; output uses LF and writes non-ASCII as itself |
| Combat decision join | `cargo run -p maelstrom-fallback --bin maelstrom-combat-decision -- --observation <json> --decision <json>` | 84 observation and decision pairs: same exit codes, and the same output once odd values in a detail string are written as JSON (`true`, `null`) instead of Python's `True`, `None` | not in those pairs, Rust is stricter: two cards claiming one slot, a non-number `controlIndex`, or names with no letters or digits fail; files over 1 MB are refused; `ß` is not expanded to `ss` |
| Turn observation coverage | `cargo run -p maelstrom-fallback --bin maelstrom-turn-calibration -- <encounter folder>` | 37 saved recordings under `.local`: identical output apart from line endings | not seen in those: errors exit 2; trace paths are listed in byte order; directory links are not followed; files over 512 MiB are refused |
| Input prediction comparison | `cargo run -p maelstrom-fallback --bin maelstrom-input-compare -- <input_log> <predictions>` | 52 saved recordings, with and without `--include-injected`: 98 runs with matching reports and 6 refused by both | timing means and coverage compared within 0.000001 ms; errors exit 2 with a shorter message; a non-list `Events` or `KeyAllowlist` is refused |
