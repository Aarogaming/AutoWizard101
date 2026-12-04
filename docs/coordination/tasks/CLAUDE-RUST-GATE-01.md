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
- this brief

## Rule for each slice

Port, show the Rust check agrees with the Python one on the repository and on injected failures,
switch every live caller, then delete the Python entry point. Where the Rust check is deliberately
stricter, list the difference here.

## Dependency verdict

`toml 0.8` for `xtask` (tooling only; already in `Cargo.lock` through `maelstrom-ide`), used to read
`Cargo.toml` and `native-policy.toml`. alloc 2, ambient 0, abi 0, safety 0 (pure Rust parser,
caller supplies the text). Verdict: **Admit with conditions** — `xtask` only; no runtime crate may
take it from this admission. `docs/coordination/PROPOSED_CHANGES.md` carries other agents'
uncommitted entries, so the copy there lands with whoever commits that file.
