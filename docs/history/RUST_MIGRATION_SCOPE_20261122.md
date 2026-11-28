# How much of the tested system can become Rust: a scope

Owner question: how much of Maelstrom's live- and offline-tested logic can move into the
existing Rust crates. This is a planning document, not evidence of completed work -- it
cites prior audits and adds a fresh C#/Python survey on top of them. No code was changed
to produce this; no build or test run was executed (several other agents have files mid-edit
across the repo right now, and `RUST-PORT-AUDIT-30.md` set the precedent of source-inspection-only
scoping while other workload is active, for the same reason).

## Where things actually stand today

The most authoritative prior source is `docs/coordination/results/RUST-PORT-AUDIT-30.md`
(2026-11-12, with an inline 2026-11-19 update note) plus the `RUST-PARITY-31` through
`RUST-PATH-64` sequence that followed it and `RUST-LIVE-RELEASE-62.md`. Re-checked against
the current tree for this document:

- **5 Rust crates** (`maelstrom-core`, `maelstrom-platform`, `maelstrom-fallback`,
  `maelstrom-reflex`, `maelstrom-ide`), **357 `#[test]` declarations** across 65 `.rs` files
  (up from "about 233" on 2026-11-19 -- active, fast-moving area), **3 executables**
  (`maelstrom-bridge`, `maelstrom-replay`, `maelstrom-rust-preview`).
- **`maelstrom-bridge` is live-qualified for read-only telemetry.** `RUST-LIVE-RELEASE-62`
  (installed release, 2026-11-14): it reads health/mana/energy/gold/level/native-Idle from
  the real running client, confirmed hook restoration and cleanup, facts expire after 3
  seconds, disconnect clears state, zero game inputs sent. This is the one piece of "the
  Rust system" that is genuinely proven against the live client today -- for reading facts,
  not deciding or acting on them.
- **`maelstrom-platform` has real Win32 capture/input trait implementations** (`WinWindowTracker`,
  `WinScreenCapturer`, `WinInputActuator`, per the 2026-11-19 update) but, as of that update,
  **no production caller**. Rust can technically see the screen and could dispatch input, but
  nothing in the live path calls it. This -- not any logic port -- is the actual gate on any
  future cutover, and it is a one-time architectural step, not something that gets closer by
  porting more decision logic.
- **Some Rust modules are real ports of specific tested C# files**, explicitly attributed in
  their own doc comments: `combat_geometry.rs` ("ported from WizSDK, Deimos, and
  ProjectMaelstrom's `CombatGeometry.cs`"), `deck_encoder.rs` ("ported from Deimos-Wizard101
  and ProjectMaelstrom's `DeckEncoder.cs`"), `waypoint_feedback.rs` ("a staged pure port of
  native `WaypointFeedback.cs`... intentionally not exported while shared runtime integration
  is under review").
- **Some Rust modules are known-incomplete ports**, not finished replacements:
  `combat_turn_evaluator.rs` is missing ward-processing/shadow-pip mechanics that the C#
  `ModernCombatCalculator.cs` + decompiled client evidence both confirm exist (see this
  session's own `W101-DECOMPILE-FOREGROUND-AUDIT-01.md`); `pet_dance.rs` was flagged
  "behaviorally divergent from C# and unsafe as a substitute until parity repaired" (it has
  since gained fault-latching and 8 tests, per the 2026-11-19 update, but parity was not
  re-confirmed); `player_controller.rs`/`bazaar_bot.rs` are explicitly "demonstration skeleton
  only."
- **Some Rust modules are not ports of anything at all** -- self-admitted speculative drafts
  with no caller outside their own tests: `minigame_domain.rs` ("a draft transcription of an
  unsourced AI-generated specification"), `capability_token.rs` ("nothing outside this module
  and its tests uses any of these types"), `quest_interpreter.rs`, `ontology.rs`,
  `predictive_rollout.rs`. These should not be counted as part of a proven Rust surface when
  reasoning about "how much is already done."

**Net picture:** "the Rust system" today is a mix of (a) one genuinely live-proven read-only
telemetry path, (b) a handful of real, attributed logic ports (some complete, some
knowingly partial), and (c) several greenfield drafts that look like ports but aren't. Any
answer to "how much can become Rust" has to keep those three apart.

## What's tested, pure, and not yet in Rust at all

Surveyed `ProjectMaelstrom/ProjectMaelstrom/Utilities/*.cs` (~250 files) and `tools/*.py`
(~130 files), classifying each as pure logic (decision/scoring/classification over
already-captured facts, no live process/window/input/capture access) versus I/O-bound
(touches `GameInputLease`/`OperationScheduler`/process handles/capture/worker processes).

**Pet Dance's vision/audio matcher family** (~40 of 45 `PetDance*.cs` files --
`PetDanceArrowShapeMatcher`, `AudioDetector`, `PanelVision`, `PostGame`, `SoundObserver`,
`SoundSequence`, `VisualSequence`, `Study`, `MenuOcr`, `EntryVision`, `LevelSelectionVision`,
`PlayButtonVision`, `ResolutionMap`, `ResponseSelection`, `ResponseWindow`, `UiLayout`, and
more) is the single largest body of tested, portable logic in the repo with **no Rust
counterpart at all**. Every one of them is a deterministic template/audio/sequence matcher
over already-captured pixels or audio samples. This is a real opportunity, but 40+ files of
pixel/audio matchers is a multi-week project on its own -- pilot one file
(`PetDanceArrowShapeMatcher.cs` is the clearest acceptance-test candidate) before committing
to the rest.

**Standalone arcade-minigame board readers with no existing Rust competitor**: Sorcery
Stones (`SorceryStonesBoard/SwapEvidence/Vision.cs`), Choo-Choo Zoo (`ChooChooZooTrack.cs`),
Doodle Doug (`DoodleDougMaze.cs`), Skull Riders (`SkullRidersFlight.cs`), Hot Shots
(`HotShotsReplay.cs`). All pure, no I/O markers, each independently live-exercised per their
own `docs/coordination/results/*-01.md` reports from this project's recent work. These are
clean, self-contained ports -- no parity debt, because nothing in Rust claims to cover them
yet.

**Navigation** (`NavigationArrival/Atlas/ConnectorGeometry/FloorSheet/Map.cs`): pure logic,
partial overlap with `costmap.rs`/`spatial_index.rs`/`steering.rs` -- this is reconciliation
work (confirm the existing Rust modules actually cover what these C# files do) more than a
fresh port.

**Card/Deck/Job bookkeeping** (`CardPrototype/Qualification/ScanDemand.cs`,
`JobDeck/DeckRoutines/AliasRegister/CardSystem/FactCatalog.cs`, `StandardJobCards.cs`,
`GenericMacroDeck.cs`): pure logic/data, no Rust equivalent, but lower urgency -- it's
configuration and bookkeeping, not a perception or combat decision.

**On the Python side**, several tools are pure, offline, well-documented "grounding"
implementations with no live I/O at all: `pet_talent_calculator.py`, `wizsdk_combat_geometry.py`,
`bazaar_tc_sniper.py`, `automatus_topology.py`, `precompute_combat_matrix.py`,
`w101_shape_clearance.py`. Several of these **already duplicate a Rust module 1:1** rather
than being fresh targets: `combat_turn_planner.py` and `combat_turn_evaluator.rs` are two
independent implementations of the same combat-decision logic; `deck_encoder.py` and
`deck_encoder.rs` are two independent implementations of the same codec (and there's also a
C# `DeckEncoder.cs` -- a three-way duplicate). The move here isn't "port this Python too,"
it's "retire the Python/C# copies once the Rust version is verified to match or exceed them."

This session's own `tools/w101_nav_graph.py` and `tools/w101_card_catalog.py` (today's and
yesterday's work, both offline KIWAD-archive decoders, both explicitly flagged in their own
docs as not yet live-verified) add a **fifth** independent KIWAD-archive reader to a pile
that already has four: C#'s `WadArchiveReader.cs`, Rust's `wad_reader.rs` (itself "ported
from libkiwad, wizwad, and ProjectMaelstrom's `WadArchiveReader.cs`" per its own doc comment,
but flagged in `RUST-PORT-AUDIT-30` as missing bounds/checksum validation), and
`tools/w101_find_placements.py`'s own reader. If any of this gets ported further, it should
consolidate onto the existing `wad_reader.rs` foundation rather than adding a sixth copy.

## What has to stay in C#

The scheduler/lease/input layer is not a porting candidate -- it's the architectural anchor
the whole project is built around (`OperationScheduler.cs`, `GameInputLease.cs`,
`GameWindows.cs`, `WizwalkerWorker.cs`/`WizwalkerOperation.cs`, every `W101*Operation.cs`
shell, the capture/video/audio infrastructure, Dodge's and Pet Dance's live-harness/
orchestration files). AGENTS.md's single-scheduler/single-input-owner rule and the W101
client-side exception both anchor on this layer staying put until an explicit, reviewed
cutover decision -- that's a governance question, not a code-quality one, and porting
decision logic to Rust doesn't change it either way.

## Recommended sequencing

1. **Finish, don't restart, the two ports already in flight.** `ModernCombatCalculator.cs` →
   `combat_turn_evaluator.rs` (close the known ward/shadow-pip gap) and `W101ConjurationMatch.cs`
   → `conjuration.rs` (finish what's described as a partial extraction). Both have a clear
   "done" definition: match the existing tested C# behavior, not a fresh design.
2. **Label the speculative Rust drafts honestly.** `minigame_domain.rs`, `capability_token.rs`,
   `quest_interpreter.rs`, `ontology.rs`, `predictive_rollout.rs` should be documented as
   unproven/uncalled drafts, not folded into claims about what the Rust system already
   covers. Zero risk, prevents future overclaiming, and is itself exactly the kind of
   cleanup this project's own cron passes already do for docs.
3. **Pilot one Pet Dance matcher end-to-end** (`PetDanceArrowShapeMatcher.cs`) with a
   parity-fixture test against the C# original's actual recorded outputs, before committing
   to the other ~40 files in that family.
4. **Port the untouched arcade-minigame board readers** (Sorcery Stones, Choo-Choo Zoo,
   Doodle Doug, Skull Riders, Hot Shots) -- clean, pure, no existing Rust competitor to
   reconcile against.
5. **Consolidate KIWAD-archive reading onto `wad_reader.rs`** rather than adding further
   independent readers, and harden it (bounds/checksum validation was flagged missing)
   before building the nav-graph/card-catalog-style decoders on top of it in Rust.
6. **Separately, and only when 1-5 produce something worth acting on live:**
   `RUST-OWNED-BRIDGE` from `RUST-PORT-AUDIT-30`'s own ranked list -- give one already-finished
   pure Rust function a real call path from the existing C# owner, default-off until
   qualified. This is the only step that turns any of the above into something that affects
   actual gameplay, and it's gated on governance/review, not on how much logic has been
   ported by that point.

## What this document is not

Not a build or test result (none were run), not a claim that any specific port is "done,"
and not a decision to start any of the above -- it's the scope the owner asked for, to
choose from before anything is implemented.
