# PROP-W101-FETCH-QUEST-LOOP-01 — Rust-native fetch-quest turn-in/accept loop (proposed)

Status: **proposed** (`idea` → `audited` → `proposed`). Not an approval, claim for implementation, build order or live authorization. No source change, dependency add, build, install, capture, input, game-process access or allowlist change is granted here.

Date: 2026-12-02 · author: `local-agent` · workstream: `CORE-DELIVERY` · HEAD snapshot: `fd1c31b3`.

## 1. Repository audit

| Existing file | What it actually provides | Limit |
| --- | --- | --- |
| `crates/maelstrom-w101/src/quest_interpreter.rs` | `parse_from_text` recognizes Talk to / Explore / Go to / Defeat / Collect / Use / Dump / Rescue and emits `W101QuestFact` with archetype, target, zone, counts and caller-supplied `fallback_bearing_deg`. `DialogueStateMachine` has PromptVisible → PagingDialogue → QuestOffer / TurnInReward → Idle states and proposes Accept / AdvanceSpace / Complete. | `QuestAcceptPolicy` is documented as no-op; both variants propose Accept. `StuckBackoff.cooldown_ms` and the 25-page cap are data only. No timing code and no production caller. Audit recorded in `docs/architecture/CAPABILITY_COMPOSITION_GAP_MAP.md`. |
| `crates/maelstrom-w101/src/quest_domain.rs` | Spatial anchors, zone constants and portal/travel edges used for route synthesis. | Static topology; no live position grounding. |
| `crates/maelstrom-w101/src/quest_objective_executor.rs` | `ObjectiveStatus` and count/landmark tracking from a `W101QuestFact`. | No scheduler or host binding. |
| `crates/maelstrom-w101/src/navigation_conductor.rs` | Tier-1 topology routing plus Tier-2 Quest Helper compass servo; uses caller-supplied `quest_arrow_active`, `quest_arrow_heading_rad`, distance and screen angle. | Nothing in Rust reads the compass arrow; the heading is passed in. |
| `crates/maelstrom-w101/src/autonomous_game_engine.rs` | Offline test `test_autonomous_engine_quest_chain_synthesis_and_progression` loads a chain, advances dialogue, travels Ambrose → Bartleby → office and completes a turn-in. | Simulation only; `set_current_zone` is called directly rather than observed. |
| `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101QuestIntent.cs` | The verb + target + "in" + area grammar behind the owner's action/name/place/thing convention; emits `Action`, `Target`, `Area`, `Enemy`, `Item` and advisory `ExecutionKey`/`ExecutionNeeds`. | C# transitional surface; hints are explicitly not qualified routines. |
| `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101QuestGuidanceFacts.cs` | Real arrow detector: crops the lower-center HUD, HSV-thresholds yellow, finds a 7-point contour, publishes `quest.guide_arrow_screen_rad` and distance with freshness checks. | C#/Emgu.CV only; screen radians, not a world bearing. No Rust port. |
| `ProjectMaelstrom/ProjectMaelstrom/Utilities/MaelstromCli.cs` and `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101QuestConversationOperation.cs` | `interact-once` is one exact-prompt X pulse; `quest-conversation` advances up to 12 selected pages with changed-page checks and requires a new objective after closing; `navigation-visit` is bounded to 85 s and states no route arrival is inferred. | `quest-conversation` does no navigation and no Idle cleanup. Selection is caller-supplied. |
| `crates/maelstrom-core/src/operation_envelope.rs`, `crates/maelstrom-platform/src/deck_pipe_server.rs` | `TypedFunctionRequest`, idempotency and pre/postconditions; named-pipe command routing used by other cards. | A quest loop has no dedicated card or command yet. |
| `docs/W101_QUEST_REPERTOIRE.md`, `docs/coordination/results/W101-QUEST-INTERPRETER-CORE-02.md` | 41-action GOAP repertoire and a documented six-archetype interpreter. | The result document overstates current behavior (cadence and policy evaluation); current source is authoritative. The planner has no caller outside tests. |
| `docs/coordination/results/RUST-BUILT-UNQUALIFIED-INVENTORY-01.md`, `docs/coordination/drafts/PROP-W101-BUILD-REALIGN-01.md` | Live gates D1 (Observe host), D3 (scheduler/safety) and D4 (W101 client-side read path) are open; a new build requires the patch/build re-alignment chain first. | This proposal depends on those gates before any Play repetition. |

## 2. Intent

Build one Rust-native, owner-scoped loop for the common fetch-quest case:

**read tracked objective + arrow → parse action/name/place/thing → resolve anchor or arrow bearing → navigate → interact → page dialogue → accept or turn in → verify journal advance → repeat only while bounded and unambiguous.**

"Accept all available fetch quests" is deliberately narrowed. A recognized quest is still a *candidate* until its target identity, UI evidence and postcondition are verified. The loop stops on Unknown, combat, loading, focus loss, user takeover, ambiguous NPC/reward state or an exhausted budget. Mainline-versus-owner-accepted policy becomes a real gate rather than a no-op.

Facts != Authority != Actions remains intact: parsed text and a detected arrow are facts, never authority to dispatch. Only the existing single input lease/scheduler may actuate, and only under an owner-scoped `Play` permission.

## 3. Bounded slices

**F1 — unify the quest fact vocabulary (offline).** New plain-logic module in `crates/maelstrom-w101`: align `W101QuestFact` with the C# `Action/Target/Area/Enemy/Item/Count` fields, keep the six archetypes, add explicit reason codes for unrecognized lines, and give `QuestAcceptPolicy` real behavior driven by a caller-supplied, verified allowlist rather than an internal constant. Add timed `StuckBackoff` as pure state transitions (no ambient clock in library code). Evidence: recorded tracker/journal lines as fixtures, including compound defeat-and-collect and unknown verbs.

**F2 — Rust arrow candidate detector (offline).** Port the `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101QuestGuidanceFacts.cs` contour method into `maelstrom-reflex` as a bounded image-to-candidate fact producer: same crop region, HSV range, area fraction and 7-point polygon acceptance, with explicit uncertainty and rejection reasons. It publishes screen radians and optional OCR distance as **visual candidates**; converting screen angle to a world bearing remains a separate, calibrated step. Evidence: recorded frame fixtures, negative cases for a non-arrow yellow contour, an obscured arrow, wrong scale/DPI and a stale frame.

**F3 — fetch-loop planner/card (offline E2E).** New card/capability expressed through `OperationEnvelopeV1` / `TypedFunctionRequest` and routed over the named pipe and MCP: `navigate(target) → interact(prompt) → dialogue page → accept/turn-in → verify(journal advanced)`, with idempotency key, preconditions (pinned build, exact target identity, fresh objective + arrow), postconditions (new objective or completed quest), per-attempt and total budgets, and a loop guard keyed to quest title + objective text + target. Wire `quest_domain` anchors and `navigation_conductor` as pure planners; no live actuation. Evidence: recorded trace replay, duplicate-page and premature-reward negatives, no-target/unmapped-target rejection, and zero dispatch in Observe mode.

**F4 — Observe qualification (live, zero input).** Under a named owner scope, publish the journal objective, parsed intent, arrow candidate and interaction prompt into the data service; verify against independent UI-tree and fresh-frame witnesses; confirm stale/unknown handling. This is the D1/D4 gate for this loop.

**F5 — one bounded Play repetition (live, owner scope).** One fetch-quest turn-in and one accept with lease, visible countdown, focus/loading/mouse pause, user takeover, verified cleanup and before/after journal evidence. Success is the independently observed objective change, not a dispatched key. Stop immediately on ambiguity or reward uncertainty.

**F6 — repeat loop (only after F5).** Bounded number of quests, progress ledger in `crates/maelstrom-platform/src/replay_index.rs`/`crates/maelstrom-core/src/virtual_patch.rs` style, no repeated Space on a reward screen, no automatic snack feeding, restart or Crown Shop, and a hard stop when the same quest title/objective repeats without evidence of progress.

## 4. Dependencies

F1, F3 and F6 need no new dependency. F2 may use the `imageproc 0.27.0` candidate already recorded in `docs/coordination/PROPOSED_CHANGES.md` §F.1 under `PROP-SENSOR-DEFAULT-01` (`Admit with conditions`, `control` ring, never in a `/// hot_path` loop); otherwise reuse the existing pure-Rust matcher. No `Cargo.toml` edit is made by this proposal. Kernel crates stay `0/0/0/0`; all new logic goes in `maelstrom-w101` / `maelstrom-reflex` / `maelstrom-platform`.

## 5. Evidence gate

- Parser: exact field parity against `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101QuestIntent.cs` on recorded lines plus rejection of unknown verbs; no accepted fact from an empty or malformed line.
- Arrow: record-frame fixtures produce the same screen angle as the C# detector within a stated tolerance; negative fixtures reject; a stale timestamp yields Unknown, not a stale bearing.
- Loop: offline replay reaches the expected postcondition on positive traces and stops with a reason on duplicate page, premature reward, missing target, unmapped target, loading, focus loss and takeover. Exactly zero physical dispatches in Observe replay.
- Live: receipts name exact target identity, build hash, objective text before/after, arrow/distance provenance, lease and cleanup state, and independent witness agreement. A dispatch is never counted as a quest outcome.
- Gate commands: `python tools/check_project_board.py --allow-missing-local --strict-claims`, `python tools/check_claim_evidence.py --strict`, `python tools/check_response_format.py --strict`, `python tools/check_text_encoding.py --quiet`, `python tools/local_gate.py --staged --auto --affected`.

## 6. Duplication

Extends `PROP-ATTACH-01` (pinned identity), `PROP-FNREQ-01` / `PROP-ACTUATION-01` (typed requests under one lease), `PROP-MEM-AUTO-01` (Vision fallback after a patch), `PROP-AUTOFILL-RUST-01` (Candidate → reviewed → Verified pattern), `PROP-DURABLE-SCHED-01` and `PROP-PLC-01` (scheduling and watchdog), and `PROP-ONBOARD-ATTACH-01` (exact target binding). Depends on the gates in `docs/coordination/results/RUST-BUILT-UNQUALIFIED-INVENTORY-01.md` D1/D3/D4 and on `PROP-W101-BUILD-REALIGN-01` for fresh builds. No stable ID is superseded or renumbered; no duplicate quest interpreter or second input owner is created.

## 7. Boundaries and owner-scope gates

F1–F3 are offline and need only a normal implementation claim. F4–F6 are live and require an explicit owner scope per run: target identity, operation, duration, stop condition, input ownership and witness. No live actuation, install, game-file write, network manipulation, volume change, purchase, snack, restart or unattended background loop is authorized by this proposal. Promotion of a parsed objective or detected arrow to `Verified` requires the evidence gate; "accept all" never means "trust all."

## What this evidence does not prove

This is a proposal grounded in committed source and recorded offline evidence. It does not prove that the Rust port matches the C# detector on a real client, that arrows map to world headings, that a live quest turn-in works on any current build, or that repeated unattended questing is safe. No build, test, live session, capture, input or game action was run to prepare it.
