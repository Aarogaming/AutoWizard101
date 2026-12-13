# PROP-MC-ACHIEVEMENT-OPERATIONS-01 — Minecraft achievement workspace as extended operation envelopes (proposed)

Status: **proposed**. Not an approval, a claim for implementation, a mod install, a download, a build order or live authorization. No source change, dependency add, install, capture, input, game-file write or network action is granted here.

Date: 2026-12-04 · author: `local-agent` · workstream: `CORE-DELIVERY` · HEAD snapshot: `b7b0a5c0`.

## 1. Repository audit

| Existing file | What it provides | Gap |
|---|---|---|
| `games/minecraft/manifest.json` | 3d-action pack with `MoveForward`/`Interact` Verified, Candidate `Attack`/`Jump`/`Sprint`/`Sneak`/`OpenInventory`, vitals and prompt sensors, `keep_out_semantics` including `overwrite_save` | `game_build_fingerprint` is still `"auto"`; no achievement intent or reward fact is declared |
| `games/minecraft/intents.json` | Four intents: `mc.approach_farm`, `mc.trigger_dispenser`, `mc.eat_food`, `mc.check_vitals` | No multi-step, reward-terminated intent; no held-out achievement corpus |
| `games/minecraft/build-specs.json`, `games/minecraft/hud-calib.json`, `games/minecraft/calib.json` | Build phases, ROI and reader calibration files | Files exist but roadmap O1.1/O1.3 acceptance and real `.wasm` sidecars remain open; no achievement recipe binds them |
| `crates/maelstrom-core/src/operation_envelope.rs` | `OperationEnvelopeV1`, `TypedFunctionRequest`, `FunctionRequestRouter`, idempotency, preconditions/postconditions, budgets | No long-run envelope whose terminal condition is an independently observed reward |
| `crates/maelstrom-core/src/universal_goal.rs` | `UniversalGoal`, `BuildSpec`, `CapabilityVerb`, step budgets and hard constraints | No compiler from an achievement definition into a goal + envelope chain |
| `crates/maelstrom-core/src/durable_scheduler.rs` | `MisfirePolicy`, `SessionPacingEnvelope`, durable scheduling primitives | No achievement-session example that uses milestones, total budget and stop rules together |
| `crates/maelstrom-platform/src/soak_harness.rs`, `crates/maelstrom-platform/src/replay_index.rs`, `crates/maelstrom-core/src/replay_scorecard.rs` | Seeded fault simulation, replay receipts, scorecard grading | No achievement corpus/holdout; roadmap O2.1 still lists Minecraft mock world and `.mpck`/`LeafExecutor` closed loop as open |
| `crates/maelstrom-core/src/virtual_patch.rs` | Digest-bound `CandidatePatchSet` and `ReviewSelection` | Not used to promote tuned achievement parameters into a pack |
| `docs/rolling-gap-task-list.md` / `docs/ROADMAP.md` | Training/tuning gap inventory and staged live gates | The training coverage audit records that quest/navigation surfaces lack a dedicated corpus, tuner and holdout |

No vendored or reviewed Minecraft quest/add-on project exists in this checkout. Vanilla datapacks and command blocks are chosen because they keep all authored content in a disposable world folder, require no mod jar, and can be hashed like any other pack.

## 2. Intent

Use a Minecraft **achievement** as the measurable form of the same loop the owner described: `intent → execution → gratification/reward outcome`. An achievement is not "vague quest text": its advancement trigger and reward are declared, versioned and independently observable. It is therefore a good training target for **extended-run operation envelopes**.

The deliverable is a repeatable workspace that compiles an achievement recipe into a bounded chain of typed operations under the existing single scheduler/input owner. It is **not** a new scheduler, a second controller, a mod, a faux server or a W101 substitute. It trains operation shape: identity gate → observe → navigate → interact → verify reward → stop or advance to next milestone. W101 card combat, pips, spell identity, quest arrow and wizard topology remain outside this proposal.

Facts != Authority != Actions: an advancement toast or reward readout is a fact; a pack-provided intent is a candidate; only the existing lease/scheduler may actuate, and only under an owner-scoped `Play` permission.

## 3. Bounded slices

**A — Disposable achievement world corpus.** New tracked workspace under a proposed `workspaces/minecraft-achievements/` path: versioned world seeds, datapack/advancement JSON, command-block recipes, exact SHA-256 manifest, declared calibration/held-out splits, and a `README` describing reproduction. No mod install, no installed-file modification, no save overwrite. The pack's `keep_out_semantics` is authoritative.

**B — Achievement-to-envelope compiler (offline).** Pure Rust module in `maelstrom-platform` or `xtask`: read the achievement recipe and emit `UniversalGoal` + `OperationEnvelopeV1<TypedFunctionRequest>` steps with idempotency keys, preconditions (pinned build fingerprint, exact target identity, fresh frame/ROI), postconditions (named advancement fired and independently observed reward delta), and explicit budgets. No clock/env/IO in library code; constructor injection only.

**C — Extended-run session envelope.** Chain several achievements with durable milestones, `MisfirePolicy`, `SessionPacingEnvelope`, bounded total runtime/cooldown, and deterministic arbitration when two achievements compete. One lease, one owner, one visible countdown, explicit pause/stop and hard stop always win. Ambiguity, loading, focus loss, stale frame, takeover or unverified cleanup halts the chain.

**D — Corpus, tuner and holdout.** Versioned corpus of seeds × achievement recipes × reward observations; tuner proposes intent mappings and ROI/threshold candidates through `crates/maelstrom-core/src/virtual_patch.rs`; held-out worlds evaluate without tuning access; `replay_scorecard` grades the result. This closes the training-coverage gap identified in `docs/coordination/results/MAELSTROM-TRAINING-COVERAGE-AUDIT-01.md` for the navigation/quest-loop shape.

**E — Observe then one bounded Play run.** Pin the installed Minecraft executable fingerprint (replace `"auto"`), verify exact target identity, complete an Observe smoke with WGC/OCR and `evaluate-sensors`, then one owner-scoped bounded Play visit that completes one achievement and verifies reward plus cleanup. No unattended loop.

**F — Promotion binding.** Only after D/E pass may tuned candidates enter `games/minecraft/intents.json`, `games/minecraft/build-specs.json` or `games/minecraft/hud-calib.json` as reviewed hunks with their source hashes and holdout receipt. No automatic promotion.

## 4. Dependencies

No new dependency. Slice B–D use `serde_json`, `maelstrom-core` and `crates/xtask/src/main.rs`; no mod loader, plugin SDK, provider SDK, database or network client. If a later slice needs one, the 4-vector rubric in `docs/coordination/PROPOSED_CHANGES.md` §F.1 applies before any `Cargo.toml` edit.

## 5. Evidence gate

- Corpus: every world/seed/datapack entry has a hash, provenance, split and schema version; held-out entries are never read by the tuner.
- Compiler: synthetic recipes produce the expected envelope graph; unknown verbs, missing reward fact, unpinned build and out-of-budget steps fail closed with exact reason codes.
- Session: milestone replay proves idempotency, misfire handling, total-budget stop, takeover/hard-stop precedence and zero stuck keys. No second scheduler registration.
- Holdout: reward verification succeeds on held-out worlds and rejects duplicate toasts, stale reward readouts and a reward from a different achievement. `cargo xtask verify-board`, `cargo xtask verify-response --strict`, `cargo xtask gate --audit`, and `cargo xtask verify-glassbox` stay clean.
- Live: Observe receipt first; Play receipt names target identity, build hash, lease, countdown, before/after reward evidence and cleanup. A dispatched key is not an achievement outcome.

## 6. Duplication

Extends `PROP-DURABLE-SCHED-01`, `PROP-FNREQ-01`, `PROP-ACTUATION-01`, `PROP-AUTOFILL-RUST-01`, `PROP-REPLAY-IDX-01`, `PROP-INVARIANT-01` and the operation-shape parts of `PROP-W101-FETCH-QUEST-LOOP-01`; reuses the existing Minecraft pack, `.mpck`/WASM route and roadmap O1/O2 work. It does not create a second scheduler, a quest interpreter for W101, a mod dependency, a faux server or a new input owner. No stable ID is superseded or renumbered.

## 7. Boundaries and owner-scope gates

Vanilla datapack/command-block content stays in a disposable workspace; installed game files are not modified, no mod/plugin is installed, and `overwrite_save` remains forbidden. No download, external account action, network manipulation, Crown/purchase, volume change, unattended snack/restart or live loop is authorized. Slices A–D are offline. Slice E needs an explicit owner scope and coordinator build slot; the owner decides whether to adopt the workspace after review.

## What this evidence does not prove

This is a proposal grounded in committed pack/tool source and prior audits. It does not prove that achievements will improve navigation or actuation training, that a Minecraft reward generalizes to W101 quests or combat, that the tuner will find useful parameters, or that a live Play gate will pass. No build, test, install, capture, input or live action was run to prepare it.
