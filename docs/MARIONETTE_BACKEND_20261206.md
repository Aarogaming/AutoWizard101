# Marionette backend (2026-12-06)

The owner asked for a "Marionette"-style backend: one service covering everything Maelstrom does to a game process that is not in the foreground. `ADR_MAELSTROM_INDEPENDENT` says not to recreate Marionette by name; the owner has since asked for it explicitly, so it is built as a thin facade, not a second host.

## What it is
`crates/maelstrom-platform/src/marionette.rs` holds a verb matrix. Each verb names the registered capability that serves it for Wizard101 and for Minecraft, or says why it does not apply, or lists a gap. `--marionette-matrix` (dispatch in `runner_main.rs`, landing with the next runner commit) prints the matrix with live registry status. No new lease, recorder or pipe exists; callers keep using the deck pipe, MCP host and runner commands.

## Tiers
- `observe`: zero OS input (attach, probe, capture, OCR, memory read, decode, plan).
- `play`: only `input-lease`, the single input owner. Bounded, scoped and authorized per `AGENTS.md`.

## Boundaries
Client-side only, no server contact, no packet work, no game-file writes. Generic verbs are served by the same capability for both games; the per-game part is pack data (identity rule, HUD calibration, menu graph).

## Open gaps (a test pins this list; it may only shrink)
- `ui-controls` (both games): `desktop_uia` has no registered capability.
- `minecraft/build-drift`: no Bedrock build reader.
- `minecraft/world-facts`: save decoders (options, stats, advancements, level.dat) exist only in `xtask`; port to the platform crate behind a `minecraft.save.*` capability.

## Verification
`cargo test -p maelstrom-platform --lib marionette` (default and `--features w101-builtin`) checks that every named capability resolves. Live attach behavior is not covered by this change.
