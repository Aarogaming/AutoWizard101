# Marionette backend (2026-12-06)

The owner asked for a "Marionette"-style backend: one service covering everything Maelstrom does to a game process that is not in the foreground. `ADR_MAELSTROM_INDEPENDENT` says not to recreate Marionette by name; the owner has since asked for it explicitly, so it is built as a thin facade, not a second host.

## What it is
- `crates/maelstrom-platform/src/marionette.rs` holds the 16-verb matrix (`VERBS`). Each verb names the registered capability that serves it for Wizard101 and for Minecraft, or states why it does not apply. `--marionette-matrix` prints the matrix with live registry status. No new lease, recorder or pipe exists; callers keep using the deck pipe, MCP host and runner commands.
- `crates/maelstrom-core/src/logical_contract.rs` (`core.contract.logical-blackboard`) provides the shared `LogicalKey`, `TargetDescriptor`, `LogicalValue`, `Observation`, `Command` and epoch-fenced `LogicalBlackboard` uniting Maelstrom (`Surface`) and Marionette (`Process`) planes while forbidding memory-write/freeze verbs.
- `crates/maelstrom-core/src/memory_plane.rs` (`core.memory.profile-bindings`) evaluates soft-coded JSON pointer-chain profiles (`games/w101/memory-bindings.json`) read-only over `MemoryReader` with SHA-256 build-pin, user-space pointer, bounds and torn-read equality fences.
- `crates/maelstrom-platform/src/attachment_lifecycle.rs` (`platform.lifecycle.host-attach`) enforces a single host-owned attach/detach epoch controller that detaches both Surface and Process planes and wipes the blackboard on target crash, exit, PID recycle or binary drift.

## Tiers
- `observe`: zero OS input (attach, probe, capture, OCR, UI controls, memory read, save decode, build drift, plan).
- `play`: only `input-lease`, the single input owner. Bounded, scoped and authorized per `AGENTS.md`.

## Boundaries
Client-side only, no server contact, no packet work, no game-file writes, no process memory writes. Generic verbs are served by the same capability for both games; the per-game part is pack data (identity rule, HUD calibration, menu graph, read-only memory bindings).

## Closed gaps (pinned at 0 open gaps in `marionette::tests::the_gap_list_only_shrinks`)
- `ui-controls` (both games): served by `platform.desktop.inspect-controls` (`crates/maelstrom-platform/src/desktop_uia.rs`).
- `minecraft/build-drift`: served by `minecraft.client.build-drift` (`crates/maelstrom-platform/src/bedrock_build.rs`, reading `AppxManifest.xml` `<Identity>` + PE64 code sections / `VS_FIXEDFILEINFO` + SHA-256).
- `minecraft/world-facts`: served by `minecraft.save.world-facts` (`crates/maelstrom-platform/src/minecraft_save.rs`, decoding Bedrock LE and Java BE/gzip `level.dat`, `options.txt`, `stats`, and `advancements`).

## Verification
`cargo test -p maelstrom-platform --lib marionette` (default and `--features w101-builtin`) checks that every named capability resolves with 0 open gaps. Offline unit tests cover mock/synthetic fixtures only; live attach behavior is not claimed by these offline checks.

## W101 decision-to-input readiness (2026-12-11, offline)
`cargo xtask verify-packs` now prints, for each pack, which rung-program inputs have no live source and how many card coils its `card_bindings` serve with a manifest function (`crates/maelstrom-core/src/card_router.rs`, `rung_library::unfed_inputs`). For W101:
- **Card bindings: 1 of 16 coils.** `card.fishing.spend` → `CastOrCatch`. The other 15 are `unbound` with a reason: potions, spell-card casting, fleeing, chest, garden, bazaar and pet-minigame inputs have no manifest function yet, and the two `proceed` coils are gates on routines that own their inputs. `DismissModal` is bound to key 27 (Escape), which is also the hard-stop key, so no exit card is bound to it.
- **Inputs with no live source:** `/ui/arena/action_points`, `/ui/hud/resources/energy` and `/currency` (amounts), `/ui/minigame` succeeded/failed. Health and mana have sensors. So even the fishing card cannot fire live until an energy-amount sensor exists.
- **Process plane:** three Candidate memory bindings (pose, yaw, zone) pinned to build `12fe6958`, which is not reviewed; memory telemetry stays off until it is.
- **Host:** `RustJobDeckHost` projects skeleton tags each tick but does not yet scan the pack's programs through `PackCardRouter`; that wiring belongs in `deck_pipe_server.rs`, which has another worker's uncommitted changes. The soak harness's closed-loop DST is the router's caller today.
So Maelstrom has the plumbing to decide and route for W101; what W101 still needs is pack data: input functions for the unbound coils, and sensors for the unfed inputs. Each must be calibrated and live-qualified before it is used.
