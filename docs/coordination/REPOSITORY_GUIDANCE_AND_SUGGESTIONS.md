# Repository Guidance and Suggestions

A second register beside [PROPOSED_CHANGES.md](PROPOSED_CHANGES.md). Like that file, it is a
thinking ground, not a plan, a claim, an approval or a build order. Nothing here authorizes live
play, installation or a new dependency.

## Why two registers, and who keeps each

Owner direction, 2026-12-11: **Claude maintains this file; Codex maintains
`PROPOSED_CHANGES.md`.** Each is its maintainer's thoughtbox: a brainstorm, a statement of local
intent, and the proofs behind it. Only the maintainer edits a register. Another agent with
something to add writes it in its own register and cites the other one, so neither file blocks
on the other's uncommitted edits.

The two are compared over time. An idea both registers hold in the same form is recorded once
and cross-referenced from the other. Where the two keep doing different jobs, they stay as a pair
(one head per job, as in a twin-head design). Disagreements stay visible in both, each with its
own evidence, until a test settles them.

The working split so far: `PROPOSED_CHANGES.md` holds product proposals with their evidence
gates. This file holds what Claude's conversation and pattern reviews turn up:
- proposals still waiting for a register slot;
- guidance on how the repository and its agents work;
- places where code contradicts a written rule;
- owner decisions that the rules do not yet reflect.

## How to maintain this file

1. **Same IDs.** A proposal uses a `PROP-*` ID that is unique across both registers, so moving
   one to the other register is a cut and paste, not a rename. Guidance uses `RG-*`.
2. **Anchor and test.** Each entry names the committed file it extends, or says that no such file
   exists, and gives one observable acceptance test. An entry with neither is not added.
2a. **Decide in rungs.** A proposal states its decision as a rung program over skeleton tags, with
   pack `/policy/` numbers, per `RG-DECIDE-IN-RUNGS-01`. Any new module, card, instruction or tag it
   needs is listed as an engine gap, and must be game-neutral.
2b. **Universal blanks, one reality.** Rungs and cards name skeleton tags and neutral policy keys only, which
   packs fill per `RG-SKELETON-FILLS-BLANKS-01`. A scaled value names the raw reading it comes from, per
   `RG-ONE-REALITY-01`.
3. **Twin column.** Each entry says whether `PROPOSED_CHANGES.md` already covers it (`dup of`),
   partly covers it (`extends`) or does not (`none`). A `dup of` entry is removed at the next
   comparison and recorded in the comparison log.
4. **Sources.** Each entry cites the chat, document or code that raised it, so the next review can
   tell a new idea from a repeated one. The evidence lives in
   [CONVERSATION-HARVEST-20261211.md](results/CONVERSATION-HARVEST-20261211.md) and
   [PATTERN-HARVEST-20261211.md](results/PATTERN-HARVEST-20261211.md).
5. **State.** States are `idea`, `audited`, `proposed`, `moved` (now in the other register),
   `parked` and `rejected`. Only the coordinator moves an entry beyond `proposed`.

## A. Proposals waiting for the main register

| ID | What | Anchor at `7ea904c0` | Twin | Acceptance test |
| --- | --- | --- | --- | --- |
| `PROP-EXECUTIVE-OVERRIDE-01` | **Rung form (run 3).** A force rung at the top of the executive program, below only the hard-stop rung: XIC `/operator/force#active` OTE `card.{forced}`, and every lower card rung gets an XIO on the same tag. The force is an operator tag that persists across restart, like a Studio 5000 force table. The card runner never checks it. Engine gap: a persisted, operator-writable tag table, shown in the overlay | Closest is `run-card` (`handle_run_card_trial`, `deck_pipe_server.rs`), which runs once | none | The force survives a host restart and shows on the receipt. The hard stop wins over the force. Clearing it restores normal arbitration on the next tick |
| `PROP-GUIDED-TAKEOVER-01` | **Rung form (run 3).** Takeover is already an implicit pause, so the only new decision is when to ask for help: TON on `sys.card.{id}.no_progress` against `/policy/{domain}#help_after_ms` fires OTE `card.request_help`, a generic card that shows the prompt and decides nothing. The demonstration is data: the recorder stamps `sys.card.active` into the takeover segment. Resuming afterwards is `PROP-SCREEN-REENTRY-01`. Engine gaps: `sys.card.*` progress tags (run 2) and a `request_help` card | `dispatch_supervisor.rs` auto-resume; nothing records demonstrations | extends `PROP-DIGITAL-TWIN-01` | A replayed takeover carries the interrupted card ID. Resume picks the node that matches the screen after the takeover |
| `PROP-SCREEN-REENTRY-01` | **Rung form (run 3).** Each routine node's entry condition is a rung over skeleton screen tags (`/ui/screen#obs.screen.{node}`). On resume, the SFC activates the one step whose entry rung is true. If two or more are true, or none, it holds (Codex's sharpened test: hold on a look-alike). Engine gap: SFC step selection by entry condition, not only from the initial step | `MenuGraphSpec` (`engine_profiler.rs`), `ui_transaction.rs` | none | Starting from each shared minigame wrapper screen reaches the routine's end state without restarting from the top |
| `PROP-SUMMON-SELFCHECK-01` | **Rung form (run 3).** A permissive rung: XIC each `sys.selfcheck.{check}` tag the pack lists in `/policy/selfcheck#required` OTE `sys.permission.play_armed`. Build diff, identity and UI-tree modules publish their results as tags and arm nothing themselves. Which checks a game needs is pack data. Engine gap: the self-check results as published tags | `build_diff.rs`, `client_preflight.rs`, `calibration_restore.rs`; no memory-layout check exists yet | extends `PROP-AUTONOMOUS-COMMISSIONING-01` | A known build passes. A changed build lists new items as hypotheses. An unreadable build stays in Observe and names the failing step |
| `PROP-SECTOR-PROFILES-01` | **Rung form (run 3).** The sector map is pack data: one ROI set per activity profile in the W101 lexicon. The only decision is which profile applies, a rung XIC `sys.activity.{name}` OTE `sys.capture.profile.{name}`. Capture reads that tag and keeps no profile logic. Engine gap: capture follows a profile tag | Only in the archived C# fixture `capture_sector_parity_v1.json`; lost in the Rust port | none | The three archived window sizes reproduce the archived rectangles exactly |
| `PROP-RECORDING-LAYERS-01` | **Run 3: no decision.** This is offline data tooling. The merge decides nothing at runtime, and every merged field names its source layer, per `RG-ONE-REALITY-01`. A scale borrowed from another visit stays a hypothesis until matched (Codex's test) | `recording_env.rs`, `replay_index.rs`, `multiview_agreement.rs` | extends `PROP-RECORDING-ENV-01` | Merging fills a missing UI scale from the second recording, cites it, and leaves both originals byte-unchanged |
| `PROP-LEASE-SUCCESSION-01` | **Rung form (run 3).** The lease mechanics stay in the engine because they are a safety path. When to hand off is a rung: XIC `sys.lease.incoming.identity_ok` XIC `sys.lease.incoming.fresh_obs` XIC `sys.input.all_released` OTL `sys.lease.handoff_request`. Cancellation between release and acquire unlatches the request (Codex's test). Engine gap: incoming-controller checks as tags | `revoke_lease_generation` (`deck_pipe_server.rs`) | none | A handoff mid-card ends with one lease holder, no held keys during the gap, and the card resuming at its recorded node |
| `PROP-DEFERRED-INVESTIGATION-01` | **Rung form (run 3).** Sources publish into one investigation tag table (`sys.investigation.{id}.scope`). Draining is a rung: XIC a pending investigation XIC `/policy/scope#{scope}_available` OTE `card.run_investigation`. An offline-only session never satisfies the Calibrate scope, so that record stays queued. Engine gap: the investigation queue as a tag table | `build_diff.rs`, `prediction_ledger.rs`, `reader_scorecard.rs`, `operation_scheduler.rs` | none | Each source creates one record. An offline-only drain runs the offline records and leaves the Calibrate one queued |
| `PROP-HELD-READING-01` | `hold_last` rung-program template: copy the live fact to `{domain}.last`, time its absence with TON, and OTE `{domain}.held` while the gap is under `/policy/{domain}#hold_ms` and no contrary-evidence tag is on. Rules that continue a route accept `held`; rules that start combat need the live fact | `programs/` template; data layer unchanged (`sync_skeleton_tags` correctly drops stale reads). Engine gap: MOV and a presence contact in `ladder_logic.rs` | none | A recorded 1 s HP gap with no damage cue keeps `held` on and the route rung energized; a damage flash or a gap past `hold_ms` drops it |
| `PROP-SCREEN-PRIOR-01` | `screen_steps` program: one transition rung per recorded screen-graph edge latches `screen.{to}.active` from `screen.{from}.active` plus classifier evidence; re-entry needs two independent evidence tags over a higher `/policy/screens#reenter`. Activity cards XIC their step tag | `programs/` template over `engine_profiler.rs` transitions. `classify_screen` stays a sensor; engine gap only if its matches are not yet published as evidence tags | extends `PROP-SCREEN-REENTRY-01` (here) | Recorded Doodle Doug close-menu frames never latch the in-game step; a cold start on the high-score screen latches once prototype and text agree |
| `PROP-CHAIN-BLEND-01` | Blended chain links as one rung: XIC `card.{a}.active`, `card.{a}.progress` ≥ `/policy/{chain}#blend_at` → `card.{b}`; `blend_at = 1.0` is a stop point | Pack policy plus rungs. Engine gap: the card executor publishes running-card progress as `sys.card.*` tags | none | Walk-then-swing at 0.8 requests the swing before the walk reports done, with no gap in held keys; at 1.0 it behaves as today |
| `PROP-LOOKAHEAD-01` | One game-neutral search add-on instruction that a rung invokes. Tags in (state, depth, budget); pack data for moves and transition model; a rung program for score; tags out (`search.best.*`, `search.predicted.*`, done/error). A rung decides whether to act; guesses go to the prediction ledger first. The add-on never chooses or dispatches | New add-on instruction (computation only) | extends `PROP-PREDICTION-LEDGER-01` (Codex) | On recorded Sorcery Stones boards, the rung acting on a depth-2 `search.best` clears a two-step chain greedy play misses, and both guesses are graded |
| `PROP-READ-THE-MANUAL-01` | A rung: XIC `screen.{game}_help.active`, XIO `{game}.onboarded` → `card.read_screen_text` (region from the pack), then latch `onboarded`. Text lands as `Provisional` facts citing the frame; Calibrate confirms or rejects | Pack data plus a rung. Engine gap: one new game-neutral `read_screen_text` card over the OCR readers `reader_scorecard.rs` grades; no reading card exists today | none | A minigame's onboarding record lists its help-page controls as Provisional facts with the frame hash, written before its first trial input |
| `PROP-TEST-EDIT-01` | A test-edit slot in the rung program: a candidate program or fill-in runs in place of the live one for N scans, with receipts carrying the edit ID, then is accepted into the library or cancelled byte for byte. Trying something live becomes a rung change, the artifact that ships | `skeleton_ladder.rs`; today `run-card` (`handle_run_card_trial`) only runs one card once | none | A test edit scans inside `run_bounded_tick` for its budget, receipts carry its ID, and cancel restores the prior program byte for byte |
| `PROP-POLICY-SINGLE-SOURCE-01` | Every game number lives in exactly one pack file, mounted as a `/policy/` tag. Engines that hold a copy either read the mounted tag or retire in favour of the rung program that already decides it (`resource_reserve`, `retry_lockout`). A ratchet check, like the GlassBox baselines, counts Rust literals whose field name matches a mounted policy key. Documented fail-closed fallbacks (the `0`/`1` used when a pack fails to parse) are exempt; the count may only shrink | Four copies at `ab66589a` (see `RG-ONE-REALITY-01`); `policy_tables.rs` mounts and `rename` already exist | none | The check lists today's four copies and passes once they are gone; a new literal `min_gold_reserve: 5_000` in `maelstrom-w101` fails it |
| `PROP-SESSION-KEEPALIVE-01` | A `session_keepalive` rung-program template. TON on `sys.session.input_age_ms` against `/policy/session#max_idle_ms` fires OTE `card.hold_position` with a small native pulse, which AGENTS.md allows for background visits. Movement exits native Idle (owner, 11-27; `TEACHING-RELEASE-40.md`), so the same rung then fires `CompletionAction::HoldIdleOnGlass` to re-park. TON on `/ui/screen#obs.screen.loading` against `/policy/session#max_loading_ms` latches `sys.session.stuck_loading` and raises the alarm. A client restart fires only with XIC `/policy/session#restart_authorized`, which an unattended run never sets, per AGENTS.md. The W101 pack supplies the numbers once they are measured. Until then the template mounts nothing | `ontology.rs:995` defines `AfkDisconnected`, but only a test calls it. No program, pack policy or card covers idle timeout or a stuck loading screen. `CompletionAction::HoldIdleOnGlass` parks the client between cards, so parking exists, but nothing keeps it alive | `PROP-PACKML-01` (Codex) `Suspending` | Offline replay: a 20-minute idle span fires one pulse per `max_idle_ms`. A loading span past `max_loading_ms` latches the alarm. With `restart_authorized` false, no restart card fires |
| `PROP-GOAL-NAMES-01` | A goal target is the quest triple: verb, count and universal name (`Defeat 3 creature.lost_soul`, `Acquire 5 item.reagent.amber`). It replaces the free `target_predicates` strings in `UniversalGoal`, and completion is a count tag read by the existing `goal_count_exit` program. The unused `NormalizedObjectiveKind` retires. A free predicate stays only as a named escape hatch for open goals such as building something | `universal_goal.rs` `target_predicates: Vec<String>`; `intent_decomposer.rs:339,378,412,450` write game words; `NormalizedObjectiveKind` has no caller outside `native_lexicon.rs`; `universal_name.rs` (`052b128c`) | extends `PROP-UNIVERSAL-GOAL-01` (Codex) | A W101 quest "Defeat 3 X" and a Minecraft advancement lower to the same target shape. `goal_count_exit` ends both from their count tags. No engine compares a game word |

### PROP-BUILD-CARRY-01: a new build carries over unless a check breaks

**Landed (engine).** `maelstrom_core::screen_carry` + `maelstrom_platform::screen_carry_host`, CLI `maelstrom-runner --screen-carry`. W101 canaries are `hud.health` and `hud.mana` in `games/w101/screen-carry.json`, with `min_match` 0.5. Each reference is the mean signature over 17 in-world frames: 16 W101 recordings from older builds in `.local/` (2026-11-20 to 11-28) plus the 10cf5895 frame. Held-out test: a mean over 9 of those frames scored the 8 held-out frames at 0.69-0.80. It scored 25 frames of other screens and games at most 0.28 (Diego and Dance minigames 0.19-0.24, other games 0-0.11). The 10cf5895 frame scored 0.69 against the older builds. Across those builds the HUD has not moved, as the owner said. A carry writes `<data-dir>/build-admissions/<sha>.json` with scope `screen`. A hold writes nothing, and the next capture is judged again.

**Open, host hook (Codex, `onboard_attach/build_refresh.rs`, uncommitted there):** after `latest.bgra` is written, call `screen_carry_host::carry_frame(ws, Some(root), observed, path, w, h)`. Before declaring a changed build, treat `screen_carry_host::screen_admitted(root, observed)` like `observed == pinned` for Observe. Play keeps `verify_target_identity` on the manifest pin.

**Landed, memory carry.** `maelstrom_core::memory_carry` + `maelstrom_platform::memory_carry_host`, CLI `maelstrom-runner --memory-carry --slug w101 --hwnd <h> [--data-dir]`. It runs only on a build that is the pack pin or screen-admitted. It reads with `PROCESS_VM_READ` only and evaluates `memory-bindings.json` rebased to the observed build, over 10 samples. Each binding must pass its `memory-carry.json` checks: the pose is non-zero and continuous, the zone is a path and stable, and an unchecked binding never carries. When the shipped root fails, every 8-byte slot within `root_search_bytes` (W101: 256 KiB) is tried, and only a single carrying slot is admitted, as a root move. A carry writes `<data-dir>/build-admissions/<sha>.memory.json` with scope `memory_read`. `carried_profile` returns the shipped profile, or the rebased and root-moved one, or none.

**Live result, 2026-12-11, 10cf5895, PID 61668:** hold. `world.player.pose_xyz` refused with `non-canonical-user-addr:0xB920FE0266B920D6` at the shipped root `0x032A8F10`. The root search tried 65,536 slots in 6 s and none passed. Finding: that root and its tails came in bulk commit 56676159 (2026-12-06), and no result doc shows them measured on any build. Measured pose reads (trial 141) came through the player hook. So W101 has no proven static memory binding to carry yet; memory stays off, correctly.

**Landed, pose discovery tool; no stable path yet (2026-12-11):** `maelstrom-runner --discover-record --slug w101 --record player_body --hwnd <h> [--levels 4] [--prior <report.json>]` matches the pack's `record-signatures.json` (archived ActorBody layout) in the heap, waits until one record moves, traces it back to the executable, and with `--prior` reports which earlier paths still land on a matching record. The layout itself holds on 10cf5895: a body moved with the owner (8853 units in 10 s). The paths do not: run 1 found 61 (all through `0x0332Dxxx`) and the shortest carried live, but after a zone change none of the 61 reached a body and that chain read ASCII text. Run 2 (4 levels, 36 paths, during a battle) shared none with run 1. So the player body sits in containers the client rebuilds, not behind a fixed chain within 4 levels of 0x1000; the archived tooling hooked the player for this reason. The W101 bindings are back to `Unbound`, and memory carry holds with "no Candidate or Verified binding". Next, if wanted: follow the body's `+72` parent to a stable owner (e.g. a game-client singleton) and search from there, or accept the hook path under the client-side exception.

**Open, UI tree:** `w101_ui_tree_facts` accepts the caller's pin. Pass the observed build when it is screen-admitted, because node paths are build-stable. A missing or ambiguous node already yields no fact.

### PROP-BUILD-ADMIT-RUNG-01: the build-carry decision moves into a rung

Status: proposed (pattern P15). `screen_carry::judge` and `memory_carry::judge` decide Carry or Hold
in modules. Instead they publish `/build#screen.min_score`, `/build#memory.checks_failed` and
`/build#observed_is_pin`. A `build_carry` rung program compares them with
`/policy/build#screen_min_match` and admits; a card writes the admission receipt. Acceptance: the
same three live verdicts as today (10cf5895 screen carries, memory holds with no readable binding,
other games hold) come from the program, and the modules keep no threshold.

### PROP-CONTEXT-PROMOTION-01: memory bindings promote across contexts, not samples

Status: proposed (pattern P16). Count passes per binding only when `/world#context_id` has changed
since the last pass. Reset on any failure. Admit at `/policy/memory#promote_after_contexts`. Use the
same rule for `--discover-record --prior` before it proposes a path. Evidence: the W101 pose chain
passed 10 of 10 samples, then broke after one zone change (6cb4fe1a and its unbind). Acceptance: on
replayed reports, a chain that dies at a zone change is never admitted, and one that survives three
contexts is.

### PROP-OWNER-ASK-01: ask the player when they can answer, and wait for what you asked for

Status: proposed (pattern P18). Requests to the owner ("walk now", "start a battle") become an
`owner_ask` rung program. A request is shown only while `/world/player#obs.player.engaged` is off
(the W101 pack fills it from `backend.combat.phase`). It completes when its own observation meets the
pack's number, never because a timer ran out. It is dropped and recorded after
`/policy/{domain}#ask_timeout_ms`. Safety prompts, the hard stop and takeover are never gated.
Evidence: 3 owner complaints (11-17, 11-25) and 2 tonight (a fixed sampling window, and an ask during
a battle). Acceptance: on a replayed session with a battle, no request shows during combat, and a
walk request completes on measured travel.

### PROP-LOCATE-NOT-CHAIN-01: single memory bindings locate by signature, not by a stored chain

Status: proposed (pattern P19). Add a `record_signature` locate kind for single bindings, the
counterpart of `CollectionLocate::ContentNearAnchor`, backed by the pack's
`record-signatures.json` and `ProcessScanner::find_records`. A `rebind` rung program marks the
binding stale when `/world#context_id` changes, runs the locate card, and readmits through
`PROP-CONTEXT-PROMOTION-01`. Evidence: on 10cf5895 the W101 player body moved within one build
(6cb4fe1a, 780335d5). Acceptance: across a zone change and a restart, the pose is found again with
no chain in the pack.

### PROP-ONE-MEMORY-TRUST-01: one home for whether a memory read can be trusted

Status: proposed (pattern P20). Three homes answer it today: `memory-bindings.json` status with
admission receipts; `MemoryMapRegistry`, seeded by `MaelstromDataServer::new_w101_default` with six
placeholder W101 descriptors (its strict hash branch runs only in tests); and `VersionedBindingRegistry`,
which has no production caller. **Fixed 2026-12-12:** `client_probe` invented W101 block observations, so
every attach advertised a pose read. It now reports none, so those seeds stay unreadable. `validate_fresh_run` should read the `build_carry` admission coil
(`PROP-BUILD-ADMIT-RUNG-01`), its blocks should come from the pack's bindings, and the seeds should
leave platform code. Acceptance: one source decides; an admitted build keeps its readable blocks; no
W101 offset is left in `crates/maelstrom-platform`.

### PROP-QUIET-MONITOR-01: a satisfied monitor goes quiet until its due time

Status: proposed (pattern P23). The owner asked (11-27) for clock tiers and for a regen monitor to
go quiet when energy is full. At HEAD the W101 timer monitor computes ETA-to-full for energy,
health and mana, but only a closing `println!` reads it, and `recommended_tick_ms` picks one
cadence for the whole loop from two literals (15 and 100 ms). Proposal: a `sense_cadence` rung
program sets `sense.{pool}.quiet` when a pool is at its cap and clears it on a `TON` from the
ETA tag; the cadences move to `/policy/cadence`. Engine gap: the data supply honours a per-tag
quiet coil and due time. Acceptance: in replay, a full pool is not sampled until its due time
or an event on its tag, and an unexpected refill still wakes it. Second trigger (owner, 11-13, "like an MoE"): during live play a tag that no rung or subscriber consumes is not sampled; a learning session samples everything.

### PROP-PACK-ACHIEVEMENTS-01: achievement tracks come from packs, not the kernel

Status: proposed (pattern P26). `build_canonical_nodes` in `maelstrom-core/src/achievement_constellation.rs`
hard-codes W101 and Minecraft tracks (24 W101 sub-goals) in a `kernel` crate, against the owner's
11-30 and 12-02 direction that game-specific facts leave the engine. Proposal: core keeps the
schema, DFS and gate validation; each pack ships `achievements.json`, admitted like its other
data; the loader rejects ids missing from the capability registry. Acceptance: no `w101.` or
`minecraft.` id in `achievement_constellation.rs` outside tests, and the same tree loads from
the two pack files.

### PROP-OBSERVE-ADVICE-01: in Observe, card coils become advice for the player

Status: proposed (pattern P27). The owner asked for help while playing (11-25, 11-28). The W101
combat coach exists but runs only in the offline `maelstrom-replay` and `maelstrom-combat-log`
binaries. Proposal: under `Observe`, a rung program's card coils render on the overlay as
advice and are recorded like dispatch receipts, with zero input; `PROP-SHADOW-01`'s comparison
grades them against what the player did. Engine gap: an advice sink for card coils. No new
decision code. Acceptance: in replay under `Observe`, a program that would dispatch a card emits
one advice record and no input, and the record is matched to the player's next action.

### PROP-CARD-GENOME-01: one card template built from scalar primitives

Status: proposed (owner vision, 2026-12-12). Anything describable (an action, an item, an effect,
a task, a data set) is a card. A card is a combination of a few base primitives, each held as a
scalar, plus the context, intent and scenario it is expressed in. Cards stack into higher-intent
cards that are still cards, the way elements stack into chemistry and genes into an organism.
The owner's analogy: the genome is the base code, epigenetics is the expression, Hox genes set
how far it applies. Per `RG-NAMING-01` the analogy goes in docs and headers, and types are named
for what they do.

Template, one shape for every card:
- **Make-up:** a scalar vector over primitive axes. The axes are the ontology's seven
  (`ontology.rs`: Manifold, Entity, Affordance, Connector, Hazard/Field, Resource, Predicate) plus
  attribute axes a pack declares (element, force such as gravity or time, state such as gas, ice
  or plasma).
- **Expression:** effect as a function of make-up and context (where, when, against what).
- **Scope:** where the card may apply (which workspace, skeleton path, phase).
- **Cost, stats, description, set:** the TCG face. A set groups cards (creatures, jobs, spells).
- **Lineage:** which cards it was composed from, so any card traces to its primitives.

At HEAD there are three unrelated card shapes: `game_card::Card` (its header says "Game-owned
cards are immutable observations. Runtime job cards are separate authoring objects"),
`executive_state::JobCardSpec` and `card_router::CardBindingSpec`. None names its primitives.
First step: a shared make-up and lineage on all three, with the game/job split as a field, not
a type. Acceptance: a W101 spell, a Minecraft item and a job card load into the one template,
and a composed card lists the primitives it came from.

### PROP-GENRE-PROGRAMS-01: minigames bind to neutral genre programs

Status: proposed (pattern P28). The owner described W101 minigames as Flappy Bird, Dodge The
Creeps and Candy Crush (11-26, 11-27). `evade_lane.json` already serves `games/dodge`, but no W101
pack file binds to it, and W101 minigames live in bespoke code (`pet_dance.rs`, the uncalled
`minigame_domain.rs`). Proposal: add neutral `interval_flap` and `match_grid` programs; the W101
pack binds each minigame to genre programs with fill-ins. Acceptance: in replay, one W101
minigame runs from a pack binding to a neutral program, with no W101 code in the decision.

## B. Guidance for how the repository works

| ID | Guidance | Source | Twin |
| --- | --- | --- | --- |
| `RG-NAMING-01` | Use analogies for design and in module headers. Name modules and types for what they do (`trait_inheritance`, not `epigenetic_traits`). New modules follow this; existing names stay until the owner rules, because renames touch registry IDs | Owner rule in the Aaroneous chats (2026-09-03); about 20 Maelstrom files use biological names | none |
| `RG-REPEAT-01` | When a question repeats a settled thread, answer with that proposal's next acceptance test, not a new architecture. Example: "manage context like an AI" (Aaroneous, September; this repository, December) resolves to `PROP-DECISION-CONTEXT-01` | Pattern harvest P4 | extends `PROP-DECISION-CONTEXT-01` (in an uncommitted register edit at `7ea904c0`) |
| `RG-WAIT-01` | Prefer waiting and re-verifying over aborting. A stop is a last resort, chosen for a reason the receipt names. The owner raised this more than any other complaint, in every agent's chats | Conversation harvest §1a | none |
| `RG-SETTLED-01` | Before proposing, check the "settled" list in the conversation harvest. Capability tokens, the claim-evidence gate, the master registry, differential `--update-hash`, the prediction ledger, the reader scorecard, delta vision and the lexicon already exist | Conversation harvest §3 | none |
| `RG-MAINLOOP-01` | When a live trial needs something the main loop lacks, add it to the loop (a rung, a card fill-in, a test edit), never a standalone driver. The owner said this seven times between 2026-11-23 and 12-10 | Pattern harvest P12 | none |
| `RG-DECIDE-IN-RUNGS-01` | Every proposal names its decision as a rung-program template in `crates/maelstrom-core/programs/`, its numbers as pack `/policy/` data, and its observations as skeleton tags. Sensors publish, cards execute, adapters bind; none of them decide. New code is allowed only as a game-neutral engine instruction, card or published tag that the ladder cannot express, and the entry names it as such | Owner, 2026-12-11: "you're looking at individual modules and scripts doing things, rather than the actual decision system doing them ... You create fragmentation" | none |
| `RG-SKELETON-FILLS-BLANKS-01` | Rungs name only universal blanks: skeleton paths and labels (`/ui/hud/health#obs.vital.health_ratio`) and neutral policy keys (`/policy/{domain}#min_reserve`). Each pack fills them: `lexicon.json` mounts its game's readings on those paths, and its policy mounts `rename` its own keys (`min_energy_reserve` → `min_reserve`). Game names stay in the pack; the program and the card system never see them | Owner, 2026-12-11; built in `native_lexicon.rs`, `policy_tables.rs` and each pack's `lexicon.json` | none |
| `RG-ONE-REALITY-01` | One reality is the source of truth at every scale. A raw reading is stored once, and a ratio, percentage or normalized value is derived from it, naming its source, never kept as a second fact. When two sources see the same thing (a bar read and a memory read of HP), they feed one skeleton reading through `multiview_agreement`, not two tags. A number has one home. A copy elsewhere is a second reality that drifts | Owner, 2026-12-11: "You have to keep the same reality as the source of truth, even if you're scaling the reality up/down" | none |
| `RG-UNIVERSAL-NAMES-01` | Name a game thing by its universal name (`service.auction@building.auctionhouse`), never by its game name. The pack binds the name to its own record, and the game names ("Bazaar") resolve to it from that record. Policy domains, card names and ROI keys that spell a game name (`bazaar`, `card.bazaar.*`, `bazaarSellButton`) are the next things to move onto universal names | Owner, 2026-12-11; `universal_name.rs` and `games/w101/names.json` | none |
| `RG-CLAIM-AT-HEAD-01` | A claim about the project ("ported", "eliminated", "wired", "we use X") names the HEAD it was checked at and the command that shows it, such as `git grep` or `Cargo.lock`. Read a claim without them, a dated report, or another agent's summary as stale until it is checked. Example: on 12-09 the owner was told SQLite had been eliminated; at HEAD `rusqlite` 0.43 backs `knowledge_db.rs` and a read-only query in `deck_pipe_server.rs`. | Pattern P17: 7 owner corrections of an agent's outdated picture (11-27 to 12-05), plus the SQLite case | Runtime twin: a reading carries a timestamp and an epoch, and a stale one is refused (P16, `PROP-HELD-READING-01`) |
| `RG-RULE-SOURCE-01` | Each rule in `AGENTS.md` names its source: the owner and a date, or "agent-proposed" with the date the owner adopted it. An agent citing a rule as the owner's constraint checks that tag first. Untagged rules are read as working practice the owner may overrule, not as the owner's word | Pattern P21: on 12-02 the owner disowned a rule an agent cited ("I did not make it or apply it"); 4 of 52 AGENTS.md bullets name the owner at HEAD. AGENTS.md has another agent's uncommitted edits, so no tags yet | Runtime twin: a pack fact carries its source and status (`catalog_provenance.rs`) |
| `RG-SCRIPT-RATCHET-01` | Gate new non-Rust files the way GlassBox gates unwrap counts: a baseline of tracked `.py`, `.ps1` and `.cs` files that may only shrink, checked by `xtask`. Launcher `.cmd` files stay outside it | Pattern P22: the owner raised a new non-Rust file four times (11-12 to 12-07); two `.ps1` files landed on 12-05 because the rule names only C# and Python | none |
| `RG-FREEZE-BEFORE-RETIRE-01` | Before deleting old code that the Rust replacement copies, record its answers on a seeded corpus as a fixture and add a Rust test against it. Name each deliberate difference in the test. Only then delete. If a removal cannot do this, say so in its retirement note and list what was lost | Pattern P24: owner, 11-17 ("they become teachers rather than dead weight"). Done for the Python autofill tool (`autofill_python_parity.rs`); not for the C# removal on 12-05, which lost four pack cards | Runtime twin: a skill or binding is promoted only after repeated passes (`PROP-CONTEXT-PROMOTION-01`) |
| `RG-CARD-ONTOLOGY-01` | A card is the universal unit: tasks, items, execution chains, ideas and data sets can all be cards, built from the ontology and the internal language. Do not split "card" and "deck" by subsystem. A W101 spell card and a job card are both cards, and each names the ontology primitive and lexicon path it projects, so kinds are told apart by type, not by a second word | Owner, 2026-12-12 ("everything can be made into a card system if you follow the ontology and the internal language system"), correcting pattern P25. At HEAD the ontology has no card and card types do not name their primitive | extends `RG-UNIVERSAL-NAMES-01` |
| `RG-EXAMPLE-IS-A-CLASS-01` | When the owner gives an example (a game, a place, a threshold, an attribute), name the class it stands for and build that, with the example as its first instance and test case. If the class is unclear, state the guess in the proposal rather than building the instance | Pattern P29: owner, 11-24 ("I was trying to give examples ... vague enough yet bounded"); the Bazaar example became four names in the W101 pack; my 12-12 "loadout" split, corrected the same day | Runtime twin: a pack fills a universal blank (`RG-SKELETON-FILLS-BLANKS-01`) |

## C. Code that contradicts a written rule

| ID | Contradiction | Where | Fix sketch |
| --- | --- | --- | --- |
| `RG-RESUME-DOCTRINE-01` | `AGENTS.md`: in NORMAL mode, focus loss and mouse movement auto-resume after quiet and a countdown. The code set the explicit pause latch instead | **Fixed.** `focus_supervisor.rs` (`8012de56`): focus lost past the 750 ms grace and 400 ms of user activity now take implicit pauses. Tests cover resume after takeover, resume when focus returns, SAFE mode not resuming, and latching once the 60 s focus budget runs out. `deck_pipe_server.rs` tick gate: a low-level-hook takeover is now an implicit pause, and each unlatched tick calls `observe`. Dispatch there already resumed through `guarded_resume`, so the latch's real harm was status and the supervisor reporting `ExplicitlyPaused` after dispatch had resumed | Still latched, by design: the hard stop, the operator `pause` command, the transport `controller_pause`, lease-revoke takeover and the social-turn pause. The `controller_pause` half of the gate split sits in another agent's uncommitted edit of the same lines and lands with their commit |
| `RG-ONE-REALITY-C1` | W101 engines carried their own copies of pack policy numbers and decided with them, beside the rung programs that read the pack. **Mostly fixed:** `side_activity_conductor.rs` and `garden_circle_builder.rs` now read the pack through `GardeningPolicy`, `BazaarPolicy` and `pack_autopilot`, failing closed as those do, and a test pins each default to the pack file. The 0.85 side-activity trigger was a fifth copy and is fixed too. **Open:** `castle_housing_and_plot_engine.rs:356` waits for the agent with uncommitted edits in that file | `side_activity_conductor.rs:158,161` (energy reserve 10, gold reserve 5,000); `castle_housing_and_plot_engine.rs:356` and `garden_circle_builder.rs:272` (energy reserve 10). Of 17 Rust literals sharing a policy key's name, 4 are these copies, 5 are fail-closed fallbacks (correct), and 7 are `cooldown_ms` with a different meaning under the same name: a quest step delay in `quest_interpreter.rs` and a default goal budget in `intent_decomposer.rs:309` (vocabulary drift, not the silver-chest lockout) | `PROP-POLICY-SINGLE-SOURCE-01`. Give the two other `cooldown_ms` meanings their own names so one name means one thing |
| `RG-UNIVERSAL-NAMES-C1` | W101 names one place four ways: topology id `BAZAAR`, activity-catalog zone `OldeTown.Bazaar` (with its own alias map, `activity_catalog.json:697`), policy domain `bazaar` and ROI `bazaarSellButton`. The activity catalog's alias map repeats what the topology record already holds | `games/w101/activity_catalog.json`, `world_topology.json`, `lexicon.json` | Point the catalog at universal names and drop its alias map. `lexicon.json` has another agent's uncommitted edits, so this waits |

## D. Owner decisions the rules do not yet reflect

| Topic | Owner words | Current rule |
| --- | --- | --- |
| Escape hard stop | "it should auto-clear" | Never auto-cleared; explicit reset approved 2026-12-02 |
| Auto sign-in | "sign in info in an ENV" | Agents never enter credentials; auth manipulation excluded |
| Focus snap-back | Asked in the Claude chat whether to pause instead of pulling the window forward within 750 ms; no answer recorded | Snap-back on by default (`focus_lock_enabled`) |
| Biological names in code | Aaroneous rule against them | Not stated for Maelstrom |
| Embedded `no_std` | Aaroneous wish for PLC and microcontroller firmware | `maelstrom-core` keeps a dormant `no_std` line; enabling it needs `libm` |
| Non-Rust scripts | (12-07) ".ps1 ... did you make a new python script?" | AGENTS.md names only C# and Python; no gate checks file language (`RG-SCRIPT-RATCHET-01`) |
| Build strictness | (2026-12-11) "almost nothing changes between W101 builds"; "the UI-tree should be stable and re-usable between builds. the build strictness really only needs to apply when something game-breaking comes in, not every new launch"; wants a memory diff from the running client instead of a decompile, and Maelstrom to update itself on restart without an agent | Exact executable pin per pack (`game_build_fingerprint`), memory pin per `memory-bindings.json`, UI-tree facts take the caller's exact pin. First step landed: `screen_carry` (PROP-BUILD-CARRY-01) |

## Comparison log

| Date | Moved or merged | Notes |
| --- | --- | --- |
| 2026-12-11 | — | File created. All entries are `proposed`; none moved yet. Maintainers set: Claude here, Codex in `PROPOSED_CHANGES.md` |
| 2026-12-11 | — | Pattern run 2 added six proposals and `RG-MAINLOOP-01`. Against `PROPOSED_CHANGES.md`: `PROP-LOOKAHEAD-01` complements Codex's `PROP-PREDICTION-LEDGER-01` (the ledger grades guesses, the search produces them); no duplicates |
| 2026-12-11 | — | Run 2 rewritten after owner correction: the six proposals now decide in rung programs; module-level designs withdrawn. Added `RG-DECIDE-IN-RUNGS-01` |
| 2026-12-11 | — | Added `RG-SKELETON-FILLS-BLANKS-01`, `RG-ONE-REALITY-01`, the four-copy finding and `PROP-POLICY-SINGLE-SOURCE-01` |
| 2026-12-11 | Codex `PROPOSED_CHANGES.md` "Reconciliation with the committed December harvest" | Complementary pair. Codex took the eight older rows as proposed and sharpened each acceptance test: hold on a look-alike screen, cancellation between lease release and acquire, and a borrowed scale stays a hypothesis. Run 3 restated the same eight in rung form and cites those tests. Codex's `PROP-PACKML-01` `Suspending` state complements `PROP-SESSION-KEEPALIVE-01`: PackML names the external wait, and the keepalive rung bounds it |
| 2026-12-11 | Codex `PROP-UNIVERSAL-GOAL-01` (released) | Complementary pair. Codex built the verbs and the goal IR. `PROP-GOAL-NAMES-01` types the target with universal names, so the IR's last free-text field stops carrying game words. Not a duplicate |
| 2026-12-11 | — | Pattern run 5 (aw101.opencode L3+L8) added `PROP-BUILD-ADMIT-RUNG-01` and `PROP-CONTEXT-PROMOTION-01`. Against `PROPOSED_CHANGES.md`: the second complements Codex's Calibrate graduation (`CalibrationTally`, `PROMOTE_AFTER_PASSES`), which counts input-binding passes in a row; this one counts memory-binding passes across contexts. Both rest on `PROP-POLICY-SINGLE-SOURCE-01` for the number. No duplicates. |
| 2026-12-12 | — | Pattern run 6 (aw101.opencode L4+L7) added `RG-CLAIM-AT-HEAD-01`. Against `PROPOSED_CHANGES.md`: Codex lists `rusqlite` as wired (Group A, `ReplayIndexStore`), which matches HEAD and contradicts the 12-09 "eliminated" claim. No owner-gated wording remains there. No duplicates. |
| 2026-12-12 | — | Pattern run 7 (aw101.opencode L1+L9) added `PROP-OWNER-ASK-01`. No match in `PROPOSED_CHANGES.md`. Its nearest rule is AGENTS.md's NORMAL-mode auto-resume (pause on focus loss or mouse movement, resume after quiet): that keeps Maelstrom from acting while the owner plays, and this keeps it from asking. Complementary, not a duplicate. |
| 2026-12-12 | — | Pattern run 8 (aw101.opencode L2+L6+L10) added `PROP-LOCATE-NOT-CHAIN-01` and `PROP-ONE-MEMORY-TRUST-01`. Against `PROPOSED_CHANGES.md`: Codex calls `VersionedBindingRegistry` the canonical Rust rollback model (line 61), but at HEAD it has no production caller. This conflicts with the second proposal until one of us wires it or retires it. `PROP-BUILD-CARRY-01` (mine) missed `MemoryMapRegistry`; the second proposal closes that gap. |
| 2026-12-12 | — | Pattern run 9 (aw101.gemini L3+L4) added `RG-RULE-SOURCE-01` and `RG-SCRIPT-RATCHET-01`. No match in `PROPOSED_CHANGES.md`: its "provenance" entries (`PROP-EXTERNAL-PRIOR-TRUST-01`, the skeleton recorder) concern game facts, not rules. The first rule's runtime twin is that game-fact provenance. No duplicates. |
| 2026-12-12 | — | Pattern run 10 (aw101.gemini L1+L2) added `PROP-QUIET-MONITOR-01` and `RG-FREEZE-BEFORE-RETIRE-01`. Against `PROPOSED_CHANGES.md`: the second generalizes the evidence gate of Codex's `PROP-RUST-UI-01` (C#/Rust parity tests before retiring `ProjectMaelstrom.exe`), which the 12-05 removal skipped. Complementary pair. The first has no match there; the closest is the `BoundedJitterPoller` cadence guard, which bounds jitter and does not skip sampling. No duplicates. |
| 2026-12-12 | — | Pattern run 11 (aw101.gemini L6+L7) added `PROP-PACK-ACHIEVEMENTS-01` and `RG-LOADOUT-NAME-01` (replaced the same day by `RG-CARD-ONTOLOGY-01` on the owner's correction). Against `PROPOSED_CHANGES.md`: the first complements Codex's `PROP-MC-ACHIEVEMENT-OPERATIONS-01`, which builds Minecraft achievement operations; their track ids are what would move into `games/minecraft/achievements.json`. No match for the second. No duplicates. |
| 2026-12-12 | — | Pattern run 12 (aw101.gemini L8+L9+L10, row complete) added `PROP-OBSERVE-ADVICE-01`. Against `PROPOSED_CHANGES.md`: complements Codex's parked `PROP-COPILOT-01`, which shares control and still names removed C# files (`OperationScheduler.cs`, `OverlayHudForm.cs`); this one takes no input. It reuses `PROP-SHADOW-01`'s comparison to grade the advice. No duplicates. |
| 2026-12-12 | — | Pattern run 13 (aw101.claude L1+L2) added `PROP-GENRE-PROGRAMS-01`. No match in `PROPOSED_CHANGES.md`; it applies the owner's skeleton rule to minigames. No duplicates. |
| 2026-12-13 | — | Pattern run 15 (aw101.claude L9+L10) added `RG-EXAMPLE-IS-A-CLASS-01`. No match in `PROPOSED_CHANGES.md`. No duplicates. |
