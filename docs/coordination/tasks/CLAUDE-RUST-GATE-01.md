# CLAUDE-RUST-GATE-01 — repository gate checks in Rust

Owner: Claude. Assigned directly by the repository owner on 2026-12-03 ("move everything you can
that's python or C# into a rust parallel, counterpart, equivalency"). The coordinator may register
this in `claims.json`; this brief does not edit that file.

## Lane

Repository maintenance gates only: GlassBox first, then the board, claim-evidence, response-format
and encoding checks, then `tools/local_gate.py` itself.

Not in this lane: runtime, capture, input, pet-dance, navigation, packaging or installer code, and
any file another agent has uncommitted changes in.

## Owned paths

- `crates/xtask/**`
- `tools/check_glassbox.py`, `tools/tests/test_check_glassbox.py` (retirement)
- the GlassBox lines of `tools/local_gate.py`, `tools/tests/test_local_gate.py`,
  `.github/workflows/ci.yml`, `AGENTS.md`, `native-policy.toml`
- the four document-gate steps of `.github/workflows/ci.yml` (not the FFI or scorecard steps)
- this brief

## Rule for each slice

Port, show the Rust check agrees with the Python one on the repository and on injected failures,
switch every live caller, then delete the Python entry point. Where the Rust check is deliberately
stricter, list the difference here.

## Slices

| Slice | Rust | Python |
| --- | --- | --- |
| GlassBox | `cargo xtask verify-glassbox` | retired (`6928847e`) |
| Text encoding | `cargo xtask verify-encoding [--quiet]` | called by `tools/local_gate.py` only |
| Response format | `cargo xtask verify-response [--strict]` | called by `tools/local_gate.py` only |
| Claim evidence | `cargo xtask verify-claims [--strict]` | called by `tools/local_gate.py` only |
| Project board | `cargo xtask verify-board [--allow-missing-local] [--strict-claims]` (replaces the partial xtask check) | called by `tools/local_gate.py` only |
| Local gate | `cargo xtask gate` (same options) | still what the hooks and the CI stamp audit run |

CI runs those four gates only through `cargo xtask check` in `rust-tests`, which fails on an empty
file list. The git hooks still run the Python ones.

Before the hooks can call the Rust gate: `cargo xtask` builds from the shared working tree, and
`xtask` depends on `maelstrom-core`, so another agent's half-finished edit there would block every
commit. The hook needs the gate built from a clean checkout, or a gate crate without that
dependency. The `commit-msg` stamp has the same constraint.

Gate differences from Python:

- The board, claim, response and encoding checks run inside the gate against the checkout, so a
  document-only commit compiles nothing once `xtask` is built.
- `--only` that leaves no check to run fails (Python passed it and wrote an empty pass marker).
- `--only` keeps the standard check order.
- Changed paths are read with `-z`; path dependencies declared for one target count.
- `RUSTUP_TOOLCHAIN`, which `cargo xtask` exports, is dropped from build steps so the checkout's
  `rust-toolchain.toml` decides.

Checks stricter than Python:

- Encoding: reads `git ls-files -z` (Python skipped quoted non-ASCII paths), refuses an empty or
  failed file list instead of walking the directory, and reports a file it cannot read.
- Claim evidence: a failed `git` command is an error (Python walked the directory, or silently
  skipped the uncommitted-path check); a claim that is not an object is reported instead of crashing.
- Board: a failed file list is an error, a dangling link cannot be used as a path, and `NaN` is not
  JSON.

## Dependency verdict

`toml 0.8` for `xtask` (tooling only; already in `Cargo.lock` through `maelstrom-ide`), used to read
`Cargo.toml` and `native-policy.toml`. alloc 2, ambient 0, abi 0, safety 0 (pure Rust parser,
caller supplies the text). Verdict: **Admit with conditions** — `xtask` only; no runtime crate may
take it from this admission. `docs/coordination/PROPOSED_CHANGES.md` carries other agents'
uncommitted entries, so the copy there lands with whoever commits that file.
