# CLAUDE-RUST-GATE-01 — repository gate checks in Rust

Owner: Claude. Assigned directly by the repository owner on 2026-12-03 ("move everything you can
that's python or C# into a rust parallel, counterpart, equivalency"). The coordinator may register
this in `claims.json`; this brief does not edit that file.

## Lane

Repository maintenance gates only: GlassBox first, then the board, claim-evidence, response-format,
encoding and bridge-export checks, and the local commit gate and its git hooks.

Not in this lane: runtime, capture, input, pet-dance, navigation, packaging or installer code, and
any file another agent has uncommitted changes in.

## Owned paths

- `crates/xtask/**`
- `.githooks/**`, `.gitattributes`
- the gate commands and gate steps in `.github/workflows/ci.yml` (not the scorecard step),
  `AGENTS.md`, `WORKER_MANUAL.md`, `README.md`, `MaelstromNavigation/README.md`, `docs/OPERATIONS_GUIDE.md`,
  `docs/PROJECT_ORGANIZATION.md`, `docs/ROADMAP.md`, `docs/coordination/EXTERNAL_AGENT_GUIDE.md`,
  `native-policy.toml`
- this brief

## Rule for each slice

Port, show the Rust check agrees with the Python one on the repository and on injected failures,
switch every live caller, then delete the Python entry point. Where the Rust check is deliberately
stricter, list the difference here.

## Slices

| Slice | Rust | Python |
| --- | --- | --- |
| GlassBox | `cargo xtask verify-glassbox` | retired (`6928847e`) |
| Text encoding | `cargo xtask verify-encoding [--quiet]` | retired |
| Response format | `cargo xtask verify-response [--strict]` | retired |
| Claim evidence | `cargo xtask verify-claims [--strict]` | retired |
| Local gate and hooks | `cargo xtask gate`, `.githooks/` | retired |
| Bridge export parity | `cargo xtask verify-ffi-abi`, gate check `abi` | retired |
| Project board | `cargo xtask verify-board [--allow-missing-local] [--strict-claims]` | no gate calls it; `tools/check_project_board.py` left the desktop package on 2026-12-04 and is not yet retired |

CI runs the four document gates only through `cargo xtask check` in `rust-tests`, which fails on an
empty file list. The same job runs the stamp audit on full history.

## How the hooks get the gate

`.githooks/build-gate` exports the committed `HEAD`, builds `xtask --no-default-features` from it and
reuses that binary until `crates/xtask`, the workspace manifest, the lockfile, the toolchain file or
`.cargo/config.toml` change at `HEAD`. Consequences:

- Uncommitted work, by anyone, can neither block a commit nor change the rules applied to it.
- A commit that changes the gate is checked by the gate before it; its tests run in the Rust area, as
  do those for a change under `.githooks/`.
- The `runtime-checks` feature (pack and scorecard checks) is off in that build, so no runtime crate
  is compiled for a commit that does not touch one.
- A first build needs the locked dependencies, from the cargo cache or the network.

## Records that name retired files

Closed claims and result reports are not rewritten. `crates/xtask/retired_paths.txt` pairs each
retired file with its replacement, and the board and claim gates accept that absence. An entry fails
the gate if the file is back or the replacement is missing. The Python board checker copied into the
desktop package does not read the list and would warn on those claims.

Gate differences from the retired Python:

- The board, claim, response and encoding checks run inside the gate against the checkout.
- Bridge export parity runs at commit time for a change to the bridge or `maelstrom-ffi`; the
  retired checker ran only in CI and the Python suite.
- `--only` that leaves no check to run fails (Python passed it and wrote an empty pass marker).
- `--only` keeps the standard check order.
- Changed paths are read with `-z`; path dependencies declared for one target count.
- `RUSTUP_TOOLCHAIN`, which `cargo xtask` exports, is dropped from build steps so the checkout's
  `rust-toolchain.toml` decides.
- The audit refuses a shallow clone, where the default range was empty and passed.

Checks stricter than the retired Python:

- Encoding: reads `git ls-files -z` (Python skipped quoted non-ASCII paths), refuses an empty or
  failed file list instead of walking the directory, and reports a file it cannot read.
- Claim evidence: a failed `git` command is an error (Python walked the directory, or silently
  skipped the uncommitted-path check); a claim that is not an object is reported instead of crashing.
- Bridge exports: only a `pub` function counts, and a bridge with no imports fails.
- Board: a failed file list is an error, a dangling link cannot be used as a path, and `NaN` is not
  JSON.

## Dependency verdict

`toml 0.8` for `xtask` (tooling only; already in `Cargo.lock` through `maelstrom-ide`), used to read
`Cargo.toml` and `native-policy.toml`. alloc 2, ambient 0, abi 0, safety 0 (pure Rust parser,
caller supplies the text). Verdict: **Admit with conditions** — `xtask` only; no runtime crate may
take it from this admission. `docs/coordination/PROPOSED_CHANGES.md` carries other agents'
uncommitted entries, so the copy there lands with whoever commits that file.
