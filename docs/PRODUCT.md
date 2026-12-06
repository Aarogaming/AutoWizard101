# Maelstrom product charter

Maelstrom is a standalone Windows Desktop-Use Game-Player, process-attachment workbench, and assistance overlay with a built-in Game Pack Workshop. This repository remains AutoWizard101; the pure-Rust workspace (`crates/*`: `maelstrom-core`, `maelstrom-platform` `RustJobDeckHost` + Marionette backend facade + native `rmcp` `MaelstromMcpServer`, `maelstrom-reflex`, `maelstrom-ide` Studio, `maelstrom-w101`, `maelstrom-fallback`, `xtask`, and `MaelstromNavigation`) is the sole active runtime and UI codebase. The legacy C# WinForms shell, C# `JobDeckHost`, C# installer, `crates/maelstrom-ffi`, and `integrations/node-red` were retired on 2026-12-05 / 2026-12-06 (see [CSHARP_RETIREMENT_20261205.md](CSHARP_RETIREMENT_20261205.md) and [LEGACY_SURFACE_RETIREMENT_PLAN.md](LEGACY_SURFACE_RETIREMENT_PLAN.md)); remaining scripts under `tools/` are offline fixtures and research utilities with zero new Python or C# code permitted.

## Intent consolidated from the project conversation

- Reuse the owner's fragmented repositories before writing replacements. Keep
  provenance and qualify actual source behavior rather than trusting feature names.
- Build the shared foundation first, then progress from simple games to difficult
  activities. Wizard101 is the initial test environment, not the limit of the system.
- Observe the actual screen and react to current state. Enemy order and timing are
  variable; demonstration playback is not an autonomous policy.
- Make ordinary use approachable through window selection, clear modes, a visible
  overlay and reliable pause/stop/manual takeover.
- Complete routines in the Wizard101 workspace default to a verified return to
  native Idle, including recoverable failures. Preserve cancellation, user
  takeover and cleanup lockouts; never force input to satisfy this default.
  Observation-only work leaves player state unchanged, nested primitives defer
  to their parent, and character selection explicitly has no native Idle.
- Include authoring: record, label, define, test, save, version and exchange packs.
  Build our own initial packs through the same tools users will use.
- Use rules and existing specialists first. Evaluate optional SLMs and specialist
  routing as evidence accumulates; no trained generic player or MoE exists today.
- Remain independent of Aaroneous, Merlin and Devtools services. Their reusable
  ideas/components are optional; the handoff cycle is finished.

## Product surfaces

Game independence is an architectural requirement: cards, scheduling, ownership,
fresh observations, budgets, verified outcomes and learning/evidence storage
belong to Maelstrom. Wizard101 supplies its first extensive game pack and skin;
future minigames, Minecraft, Combat Arms or offline games provide game-specific
adapters and knowledge. The theme must never turn the shared engine into a
quest-specific or W101-only controller. Naming a future game is not a claim of
current support or permission to enable its online automation.

The owner's November 11 refinement gives the W101 workspace a themed card
interface: a collection grouped into Questing, Pet Games, Minigames and other
activity decks, with a separate Routine Deck containing only selected cards.
Fronts show recognizable artwork, intent, requirements, limits and status;
cards flip to configuration. Generic Quest cards auto-fill from observed
objectives and select registered capabilities rather than hardcoded quest
scripts. Nested routines remain contracts over the same scheduler, not nested
unbounded controllers. Other games can use their own skin over the same engine.
See [the current card implementation](JOB_DECK.md) for its actual limits.

The agreed interaction direction is a dark, IDE-like application: choose a game
as the workspace (the useful process-selection metaphor from Cheat Engine), then
compose visible routine steps with the clarity of iCue's macro tools and a video
editor. General game interaction defaults to UI-only. The owner's 2026-11-10
W101 exception authorizes reviewed client-side functionality, including necessary
hooks, injection and process-memory reads/writes, as optional integrations.
Independent visual operation remains available. Network manipulation is excluded
and installed game files remain read-only. See
[the expanded client-side decision](W101_CLIENT_SIDE_EXCEPTION_20261110.md).
Each game, including Dodge the Creeps,
needs an explicit home for its connection, routines, packs, recordings and runs.

The target layout is a game/workspace sidebar, a central routine canvas, a
selected-step inspector, a live preview and a run/evidence panel. Routine clips
represent named operations with entry conditions, limits, actions, observed
outcomes and cleanup. Branches and waits react to events; time on a timeline does
not imply a fixed sequence of gameplay. Unknown/loading states are explicit.
The shared action registry and scheduler own execution; workspace screens route
to those services rather than implement separate players.

Current delivery: dedicated Dodge workspace routes, and a dark Pet Dance visit
setup with Play → Reward → Snack policy → Native Idle. A draggable timeline,
per-game asset index and integrated docking shell are **not implemented** yet.
First complete the minigame workflow before character switching, home farming,
battles, HP/MP management, navigation, quests and Bazaar restocking. Snack
preferences default to no consumption; an explicitly authorized live session may
enable bounded feeding with an exact item/quantity policy and verified outcome,
but unattended background work never feeds. Crown Shop purchases are excluded.
Native-resolution grid mapping is a requirement, not
yet a qualification claim; see [resolution plan](PET_DANCE_RESOLUTION_PLAN.md).

The game is the workspace: choose or launch a specific game, attach its pack and
observations, then Observe/Assist/Play. See [Game workspaces](GAME_WORKSPACES.md).
The default is an external game window with a managed connection and overlay.

| Surface | Purpose |
| --- | --- |
| Play | Select a target, pack and bounded task; Observe, Assist or Play. |
| Overlay | Explain current state, intended action, uncertainty and results; pause/stop. |
| Workshop | Build and test packs from demonstrations and definitions. |
| Library | Find packs, versions, profiles, templates and recordings. |
| Runs | Inspect attempts, evidence, interventions and actual outcomes. |
| Setup | Check target/display/input readiness and optional backend availability. |

These surfaces are planned product organization, not a claim that all screens exist.

## Initial curriculum

Foundation and offline fixtures come first. Then qualify Pet Dance for sequences,
Home Navigation for spatial movement, and Potion Motion for board/pointer actions.
These are candidate first packs; readiness and measured difficulty determine their
exact order. Diego supplies a later real-time challenge and useful early offline
fixtures. Continue to multi-screen routines, small standalone games and longer
questing/combat tasks. Larger tasks require verified smaller skills.

Home trials begin with a user-selected, unoccupied home and short movement between
landmarks. Initially exclude housing edits, item use and leaving the home. This is
controlled live testing, not an offline simulator or proof of zero side effects.

## Current versus planned

Existing in Rust (offline-verified; not yet live-qualified end-to-end in a game):
- **Two-plane attachment seam:** Maelstrom (`Surface` plane: WGC window capture, WinRT OCR, `desktop_uia` child controls, overlay, and single-owner `FailSafeInputActuator`) and Marionette (`Process` plane: `marionette.rs` 16-verb matrix with `0` open gaps, read-only `MemoryPlaneProfile` pointer-chain decoding, W101/Bedrock build-drift inspection, and Minecraft Bedrock/Java save decoding) share `MasterRegistry`, `LogicalKey` / `LogicalBlackboard`, and a single host-owned `HostAttachmentLifecycle` (`MARIONETTE_BACKEND_20261206.md`).
- **Host, MCP & Studio:** `maelstrom-runner` (`RustJobDeckHost` named-pipe server, shared per-user `UserInputLease`, dual `scheduler.lock` + `operations/scheduler.lock` durable scheduler, native `rmcp` MCP server with 85 privilege-gated tools) and `maelstrom-rust-preview` (`crates/maelstrom-ide` dockable `egui` Studio with Pack Workshop, Draft Pack Evaluator, Diego Observer, BuildSpec visualizer, Operations, Round Table, and Episode Timeline). All top-level `.cmd` launchers (`Launch Maelstrom MCP.cmd`, `Launch Game Pack Workshop.cmd`, `Launch Diego Observer.cmd`) invoke the Rust binaries directly.
- **Per-user Rust installer:** `rust_installer.rs` stages, SHA-256-verifies, and uninstalls per-user bundles while preserving `data/` and rejecting traversal/symlinks; Windows shortcuts/Start-menu registration and clean-machine live qualification remain open.
- **Live qualification status:** Disposable-window fault tests (`P-38`), headless Dodge movement, and narrow `Observe` legs have recorded receipts (`coordination/LIVE_QUALIFICATION_RECORD.md`), while complete autonomous gameplay routines in Rust remain unestablished and held behind `coordination/PIPELINE.md`.

Planned: live vertical-slice qualification (`P-1` W101 `Observe`, `P-34`–`P-36` Bedrock bounded steps), porting any remaining high-value C#-era JobDeck card workflows into pack-driven Rust/WASM routines, draining remaining offline Python fixture helpers in `tools/`, and optional advisory-only local models (`Phase O5`).

Success means a second game can be added principally through a pack, with shared
capture, input, overlay, recording and verification retained. A saved pack, a
successful key dispatch and a completed game are three different outcomes.

## Documentation authority

Use this charter for scope, ROADMAP.md for order, DESKTOP_GAME_PLAYER_PLAN.md for
architecture, GAME_PACK_WORKSHOP.md for authoring and MAELSTROM_STANDALONE_PROFILE.md
for the implemented baseline. Source reviews and reconstruction notes are evidence
appendices. Historical server/handoff material does not set product prerequisites.
