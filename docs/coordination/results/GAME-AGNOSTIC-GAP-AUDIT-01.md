# GAME-AGNOSTIC-GAP-AUDIT-01 — Maelstrom core vs Wizard101 adapter: gaps and required tooling

2026-11-23. Owner-directed: "Audit Maelstrom and the contents of the autowizard101 repo.
What are our gaps, where do we need more tooling, utilities, etc. for Maelstrom to be able
to build out what it would need to if we wanted to recreate what we're doing in Wizard101
with another game. We're trying to keep Wizard101 as an adapter to Maelstrom, not define
Maelstrom to BE Wizard101."

Method: read-only census of the checkout (file counts, name searches, module headers,
schema/validator code) cross-checked against `docs/ROADMAP.md`,
`docs/GAME_PLAYER_GAP_ANALYSIS.md` (2026-11-07/08), `docs/GAME_PACK_WORKSHOP.md`,
`docs/GAME_WORKSPACES.md`, `docs/GAME_KNOWLEDGE_DATABASE.md`,
`docs/architecture/ONTOLOGY_NORMALIZATION.md` and `REPOSITORY_CENSUS.md`. No code was
changed; no tests were run for this audit (counts below are file/grep censuses, not test
results).

**What this evidence does not prove:** this is a static structure audit. It does not prove
any subsystem works at runtime, that a second game can be played, or that the proposed
seams are sufficient — only where the coupling and missing contracts are today. File
counts are censuses of the working tree (which contains other agents' uncommitted work).

## 1. Verdict

The **safety/execution spine is genuinely game-neutral** (scheduler, input lease, recovery,
routine graphs, capture, job-card shapes, knowledge schema). The **knowledge and perception
layers are not**: Wizard101 domain logic is compiled into the "core" C# utilities, the
"core" Rust crate, the CLI worker paths and the workspace catalog. The game-pack contract
exists but is **draft/replay-only — no loader treats a pack as executable**, so all live
W101 automation bypasses the pack and runs through hand-written `W101*` classes. A second
game (Dodge) was exercised through its **own parallel specialized runtime**, not through
the shared contract. "W101 as adapter" is therefore an architectural intent, not a
structural fact yet. The missing pieces are: an adapter seam, an executable pack contract
+ binder, generic target-identity/perception-calibration tooling, a core/domain crate
split, and a second-game proof through the same contract.

## 2. What is already game-neutral (verified)

| Layer | Evidence |
| --- | --- |
| Input ownership/recovery | `GameInputLease.cs`, `GameInputRecovery.cs`: **0** W101/Wizard references |
| Routine graphs/replay | `RoutineGraph.cs`: **0** references; `RoutineReplay`, `TeachingRecording`, `LongTeachingSession` |
| Generic input actuator | `DesktopInputActuator.cs`: **0** references |
| Scheduler | `OperationScheduler.cs`: 2 references (minor; single serialized queue, admission, receipts, journal) |
| Job-card shapes | `StandardJobCards.cs`: **0** W101/Wizard references (quest/travel/resource card abstractions are generic) |
| Capture | `BoundedWindowCapture`, `ManualCaptureHost/Controller/Timeline`, Windows Graphics Capture — window-generic, no game knowledge |
| Knowledge schema | `research/game_knowledge_schema.sql` + `tools/tests/test_game_knowledge_schema.py`: games/domains/entities/claims/qualifications, game-general by design |
| Ontology | six primitives + Facts ≠ Authority ≠ Actions invariant (`ONTOLOGY_NORMALIZATION.md`) |
| Generic perception primitives | `AudioRecognizer.cs`, `CaptureOcrFeed.cs`, `LocalVision.cs`, `VisualStateRecognizer.cs` (experimental fixed-grid exemplar matcher) |
| Pack authoring/eval | `tools/game_packs.py` (schema 1+2 validator), `tools/game_pack_workshop.py` (writes schema 2), `tools/evaluate_game_pack.py` (hash-bound replay evidence, zero dispatches) |
| Test games | Dodge the Creeps (Godot, SHA-256 pinned) + Reflex (HTML) exist as second/third targets (`EXISTING_TEST_GAMES.md`) |

## 3. Where W101 is still the definition (coupling census)

Counts are working-tree censuses, 2026-11-23:

- **C# core utilities:** 101 of 363 `.cs` files in `ProjectMaelstrom/ProjectMaelstrom/Utilities/`
  are `W101`-prefixed (**28%**). Includes facts store/mapper/cycle/background-reader,
  combat runtime/turn/input, character operation, navigation/dialogue/module/path/potions
  input, UI-tree operation, feedback visit.
- **C# tests:** 88 of 298 test files `W101`-prefixed (**30%**).
- **Python tools:** 23 of 129 `tools/*.py` are `w101`/`wizard101`-prefixed (**18%**),
  including the perception readers (`w101_ui_tree.py`, `w101_combat_reader.py`,
  `w101_duel_reader.py`, `w101_zone_route.py`).
- **Rust "core" crate:** **14 of 21** `.rs` files in `crates/maelstrom-core/src/` reference
  wizard/w101. Verified W101-domain modules compiled into core:
  - `quest_domain.rs` — "Concrete GOAP domain for **Wizard City starter questlines**"
    (hardcodes "The Lore of Magic", "Enrollment", "A Good Impression").
  - `fishing_domain.rs` — "the complete **Wizard101 fishing lifecycle**".
  - `minigame_domain.rs` — "**Pet Pavilion** mini-games, **Fairegrounds** recovery,
    **Silver Chest** puzzle locks".
  - `combat_turn_evaluator.rs` — W101 pip arithmetic, blade/trap card selection.
  - `deck_encoder.rs` — the `W101D:` zlib/base64 deck format, ported from Deimos-Wizard101.
  - `combat_geometry.rs`, `quest_interpreter.rs`, `audio_cue.rs` also carry W101 references.
  Generic engines (`goap`, `behavior_tree`, `steering`, `costmap`, `kinematics`,
  `spatial_index`, `predictive_rollout`, `ontology`, `capability_token`, `mission`) live in
  the **same crate** with no domain/core boundary.
- **CLI worker paths hardcoded:** `MaelstromCli.cs:470,611,660,662,664` launch
  `Path.Combine(options.Workspace!, "tools", "w101_ui_tree.py")` — the perception worker is
  a fixed W101 path, not a pack-selected adapter.
- **Workspace catalog hardcodes game #2:** `GameWorkspaceCatalog.cs` has `DodgeGameId`,
  `IsDodgeWindow(...)`, `RequireDodgePack(...)` — Dodge routing is compiled into core, not
  loaded from an adapter. The "game identity" record is
  `GameWorkspaceProfile(string Name, string ProcessName, int Version = 1)` — **no pack,
  perception, input or knowledge association**.
- **Target identity is per-game:** SHA-256 image allowlists live inside
  `W101UiTreeOperation.cs`, `WizwalkerOperation.cs`, `tools/w101_ui_tree.py`,
  `tools/w101_combat_reader.py`. There is no generic identity/geometry provider.
- **Game-specific perception compiled in:** `PetDanceEntryVision`, `PetDanceLevelSelectionVision`,
  `PetDanceMenuOcr`, `PetDancePanelVision`, `PetDancePlayButtonVision` (+ more) are
  hand-written W101 vision classes beside the generic primitives.
- **A second parallel controller exists:** `DodgeLiveRun`, `DodgeLivePack`, `DodgeInputPulse`,
  `DodgeGameContext`, `DodgeLearnedPolicy`, `DodgeExplorationPolicy`, `DodgeExperimentRunner`,
  `DodgeDirectionalAvoidance` — a specialized Dodge runtime stack, exactly what
  `ROADMAP.md` milestone 4 warns against ("do not create separate controllers").
- **No adapter/provider interface found:** name searches for `IGameAdapter`, `IGamePack`,
  `GameAdapter`, `IGameProfile`, `interface IGame` return nothing in the C# tree. The only
  seam is the workspace profile + hardcoded routing above.

## 4. The central gap: packs are not executable

`GAME_PACK_WORKSHOP.md` states plainly: **"No package loader treats a pack as executable."**
Schema 2 packs carry a named-action registry (ID, title, uppercase key, 1–1000 ms hold) and
labeled-state rules; `evaluate_game_pack.py` replays them offline with hash-bound evidence
and **zero dispatches / zero verified outcomes**. The only live pack path is the bounded
Dodge test (arrow/WASD only, ≤200 ms hold, ≤8 s, ≤10 presses, focus/identity/geometry/
freshness gates). Meanwhile every live W101 operation is a compiled `W101*` class wired
directly into the scheduler/CLI/deck. **The pack contract and the live runtime are two
disconnected worlds.** Until a pack can bind to scheduler operations under qualification
gates, "W101 is just a pack/adapter" cannot be true — W101 knowledge stays compiled in.

## 5. Missing tooling / utilities (prioritized gap register)

| # | Gap | What exists today | What is needed | Roadmap status |
| --- | --- | --- | --- | --- |
| G1 | **Adapter seam** (game-provider interfaces) | none found; `GameWorkspaceProfile(Name,ProcessName)` + hardcoded catalog | `IGameAdapter`-style provider set: identity, perception, actions, knowledge, recovery hints; W101 + Dodge implementations behind it; workspace profile references a pack/adapter id | **not explicitly planned** |
| G2 | **Executable pack contract + loader** | schema 1/2 draft, replay-only; bounded Dodge live test | versioned manifest covering pointer/click/drag/scroll/holds/combos/gamepad, preconditions, expected outcomes, recovery, detector/model versions, fixtures, provenance, compatibility; loader binds pack → scheduler operations under qualification gates; migrations + rollback | `CORE-PACK-CONTRACTS-02` planned (acceptance: fixtures pass across adapter versions, incompatible updates rejected, rollback tested) |
| G3 | **Pack→operation binder/compiler** | hand-written `W101*` operations; Dodge bounded test prototype | data-driven binding from pack rules/actions to bounded operations without per-game C#; parameterized actions, not enumerated game actions | part of G2; `CORE-AUTHORING-02` (configure/validate/rehearse without editing JSON) |
| G4 | **Generic target-identity & geometry service** | per-game SHA-256 allowlists inside W101 operations/readers; Dodge title/process match in catalog | one identity provider (image hash, window/process, resolution/DPI normalization, geometry freshness) consumed by all adapters | **not explicitly planned** |
| G5 | **Perception calibration + fixture tooling** | generic exemplar matcher (experimental), Dodge detector calibrated to one 480×720 game, hand-written PetDance vision | per-game ROI/template/OCR/model registration; versioned datasets with negative/unknown cases; per-class precision/recall + latency harness on held-out games; reviewed labeling pipeline | Nov-7 gap #5 still open; `CORE-OBSERVATION-02` covers refresh, not calibration |
| G6 | **Reaction-latency harness** | capture fps diagnostics, `DELIVERY_COURSE.md` audit trail, prepared wall-time diagnostics (unqualified) | controlled-target measurement of capture→perception→decision→input→observed-response, p50/p95/p99 + worst gaps; newest-frame fast path, no unbounded backlog | Nov-7 gap #4 still open |
| G7 | **Knowledge DB runtime service + UI** | SQLite schema + integrity tests + first W101 offline importer | native database service, knowledge UI, per-game importers, export/context import; runtime candidates stay disabled references until qualified | `CORE-KNOWLEDGE-02` planned (read-only export + context import); service/UI "still pending" per `GAME_KNOWLEDGE_DATABASE.md` |
| G8 | **Rust core/domain split** | 14/21 core-crate files W101-referencing; quest/fishing/minigame/combat/deck domains in `maelstrom-core` | `maelstrom-core` (generic engines) vs `maelstrom-w101` (domain) — or domain modules behind pack-driven data/feature flags; generic engines must not import W101 constants | **not explicitly planned** |
| G9 | **Second-game proof through the same contract** | Dodge private WSL loop + bounded Windows test + parallel Dodge runtime; Reflex HTML target | run the **same** pack contract + adapter seam on game #2 end-to-end (record→label→draft→replay→bounded live→outcome evidence); retire the parallel Dodge controller into the shared one | `ROADMAP` milestone 4 ("additional games through the same contracts; do not create separate controllers") |
| G10 | **Unified observation→proposal→dispatch→outcome interface** | native/macro/external-worker paths + private WSL lab are separate adapters | one owned interface for target identity, geometry, focus, freshness, held-key release, cancellation, takeover across all paths | Nov-7 gap #3 still open |
| G11 | **One navigable authoring flow + packaging** | Workshop is a separate helper; desktop package copies an explicit script set; learning scripts/WSL env not bundled | game library → attach/observe → record → review/label → draft pack → test on separate session → inspect results, in-app; packaging includes the full flow | Nov-7 gap #1; `CORE-AUTHORING-02`, `CORE-RELEASE-03` planned |
| G12 | **Capability/fact catalog parity** | audit inventory ≠ runtime registry; UI/CLI/MCP catalogs diverge historically | canonical runtime capability + typed fact catalog; same IDs/options/availability across UI/CLI/MCP; each unavailable fact names its producer | `CORE-CAPABILITY-02` planned |

## 6. Already-planned vs not-planned

- **Planned in ROADMAP backlog:** G2/G3 (`CORE-PACK-CONTRACTS-02`, `CORE-AUTHORING-02`),
  G7 (`CORE-KNOWLEDGE-02`), G11 (`CORE-RELEASE-03`), G12 (`CORE-CAPABILITY-02`),
  observation refresh (`CORE-OBSERVATION-02`), second games (milestone 4).
- **Not explicitly planned anywhere found:** G1 (adapter seam interfaces), G4 (generic
  identity/geometry service), G8 (Rust core/domain split), G6 as a qualified harness
  (diagnostics exist but are unqualified), G9 as a *same-contract* proof (Dodge currently
  has its own controller), G10 (unified dispatch interface).
- The Nov-7 `GAME_PLAYER_GAP_ANALYSIS.md` gaps #1–#6 remain substantially open; this audit
  adds the adapter-seam/crate-split/identity-service lens that document does not cover.

## 7. Recommended sequence (smallest safe steps, wrap-first)

1. **Define the adapter seam (G1) without behavior change.** Introduce provider interfaces
   (identity, perception, actions, knowledge) and move the existing W101 implementation
   behind them; parity tests prove nothing changed. This is the precondition for calling
   W101 "an adapter".
2. **Split the Rust crate (G8).** Move `quest_domain`, `fishing_domain`, `minigame_domain`,
   `combat_turn_evaluator`, `combat_geometry`, `deck_encoder`, `quest_interpreter` into a
   W101 domain crate/module; keep generic engines in `maelstrom-core` with no W101 imports.
   Pure refactor, cargo tests prove parity.
3. **Make packs executable on the smallest game first (G2/G3/G9).** Extend the bounded
   Dodge live test into the first pack→operation binding under qualification gates. Proving
   the contract on game #2 *before* migrating W101 avoids rewriting the large W101 surface
   against an unproven contract.
4. **Generic identity/geometry service (G4).** Extract the SHA-256 allowlist + window/
   process/geometry checks into one provider consumed by W101 and Dodge adapters.
5. **Perception calibration + fixture tooling (G5)** and **latency harness (G6)** — needed
   before any new game's perception can be qualified rather than hand-calibrated.
6. **Knowledge DB service + UI (G7)** — schema is ready; wire the runtime service and
   per-game importers.
7. **Migrate W101 operations to pack-driven bindings incrementally (G2/G3)** under the
   wrap-first doctrine: each `W101*` operation gains a pack binding + parity test before the
   compiled path is retired. Retire the parallel Dodge controller into the shared one (G9).
8. **Unified dispatch interface (G10) + authoring flow/packaging (G11) + catalog parity
   (G12)** as the product-level consolidation.

Each step is a bounded claim with tests; none requires live gameplay or new production
dependencies. Steps 1–2 are pure refactors and can proceed offline immediately.

## 8. Evidence index (read-only commands run for this audit)

- File censuses: `ls ProjectMaelstrom/ProjectMaelstrom/Utilities/*.cs | wc -l` → 363;
  `ls .../Utilities/ | grep -c "^W101"` → 101. Tests: 298 total, 88 `W101`. Tools: 129
  `.py`, 23 `w101`/`wizard101`. Rust: `ls crates/maelstrom-core/src/*.rs | wc -l` → 21;
  `grep -rli "wizard\|w101" crates/maelstrom-core/src --include="*.rs" | wc -l` → 14.
- Coupling greps: `grep -c "W101\|Wizard"` on `OperationScheduler.cs` (2),
  `GameInputLease.cs` (0), `RoutineGraph.cs` (0), `DesktopInputActuator.cs` (0),
  `StandardJobCards.cs` (0).
- Module headers read: `crates/maelstrom-core/src/{fishing_domain,quest_domain,minigame_domain,combat_turn_evaluator,deck_encoder}.rs`.
- Hardcoded paths: `MaelstromCli.cs:470,611,660,662,664`; `GameWorkspaceCatalog.cs`
  (`DodgeGameId`, `IsDodgeWindow`, `RequireDodgePack`); `GameWorkspaceStore.cs:6`
  (`GameWorkspaceProfile(Name, ProcessName, Version)`).
- Schema: `tools/game_packs.py:17,161–186` (schema 1+2 accepted, actions require 2);
  `tools/game_pack_workshop.py:352` (writes schema 2).
- Adapter-interface search: `grep -rln "interface IGame\|IGameAdapter\|IGamePack\|GameAdapter\|IGameProfile"`
  over the C# tree → no matches.
- Docs cross-checked: `ROADMAP.md` (backlog table + milestone 4), `GAME_PLAYER_GAP_ANALYSIS.md`
  (gaps #1–#6), `GAME_PACK_WORKSHOP.md` ("No package loader treats a pack as executable"),
  `GAME_KNOWLEDGE_DATABASE.md` (service/UI pending), `GAME_WORKSPACES.md`,
  `EXISTING_TEST_GAMES.md`, `ONTOLOGY_NORMALIZATION.md`, `REPOSITORY_CENSUS.md`.
