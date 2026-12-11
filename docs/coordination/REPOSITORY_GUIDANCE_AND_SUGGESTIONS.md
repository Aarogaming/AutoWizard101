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
| `PROP-SESSION-KEEPALIVE-01` | A `session_keepalive` rung-program template. TON on `sys.session.input_age_ms` against `/policy/session#max_idle_ms` fires OTE `card.hold_position` with a small native pulse, which AGENTS.md allows for background visits. TON on `/ui/screen#obs.screen.loading` against `/policy/session#max_loading_ms` latches `sys.session.stuck_loading` and raises the alarm. A client restart fires only with XIC `/policy/session#restart_authorized`, which an unattended run never sets, per AGENTS.md. The W101 pack supplies the numbers once they are measured. Until then the template mounts nothing | `ontology.rs:995` defines `AfkDisconnected`, but only a test calls it. No program, pack policy or card covers idle timeout or a stuck loading screen. `CompletionAction::HoldIdleOnGlass` parks the client between cards, so parking exists, but nothing keeps it alive | `PROP-PACKML-01` (Codex) `Suspending` | Offline replay: a 20-minute idle span fires one pulse per `max_idle_ms`. A loading span past `max_loading_ms` latches the alarm. With `restart_authorized` false, no restart card fires |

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

## C. Code that contradicts a written rule

| ID | Contradiction | Where | Fix sketch |
| --- | --- | --- | --- |
| `RG-RESUME-DOCTRINE-01` | `AGENTS.md`: in NORMAL mode, focus loss and mouse movement auto-resume after quiet and a countdown. The code set the explicit pause latch instead | **Fixed.** `focus_supervisor.rs` (`8012de56`): focus lost past the 750 ms grace and 400 ms of user activity now take implicit pauses. Tests cover resume after takeover, resume when focus returns, SAFE mode not resuming, and latching once the 60 s focus budget runs out. `deck_pipe_server.rs` tick gate: a low-level-hook takeover is now an implicit pause, and each unlatched tick calls `observe`. Dispatch there already resumed through `guarded_resume`, so the latch's real harm was status and the supervisor reporting `ExplicitlyPaused` after dispatch had resumed | Still latched, by design: the hard stop, the operator `pause` command, the transport `controller_pause`, lease-revoke takeover and the social-turn pause. The `controller_pause` half of the gate split sits in another agent's uncommitted edit of the same lines and lands with their commit |
| `RG-ONE-REALITY-C1` | W101 engines carried their own copies of pack policy numbers and decided with them, beside the rung programs that read the pack. **Mostly fixed:** `side_activity_conductor.rs` and `garden_circle_builder.rs` now read the pack through `GardeningPolicy`, `BazaarPolicy` and `pack_autopilot`, failing closed as those do, and a test pins each default to the pack file. The 0.85 side-activity trigger was a fifth copy and is fixed too. **Open:** `castle_housing_and_plot_engine.rs:356` waits for the agent with uncommitted edits in that file | `side_activity_conductor.rs:158,161` (energy reserve 10, gold reserve 5,000); `castle_housing_and_plot_engine.rs:356` and `garden_circle_builder.rs:272` (energy reserve 10). Of 17 Rust literals sharing a policy key's name, 4 are these copies, 5 are fail-closed fallbacks (correct), and 7 are `cooldown_ms` with a different meaning under the same name: a quest step delay in `quest_interpreter.rs` and a default goal budget in `intent_decomposer.rs:309` (vocabulary drift, not the silver-chest lockout) | `PROP-POLICY-SINGLE-SOURCE-01`. Give the two other `cooldown_ms` meanings their own names so one name means one thing |

## D. Owner decisions the rules do not yet reflect

| Topic | Owner words | Current rule |
| --- | --- | --- |
| Escape hard stop | "it should auto-clear" | Never auto-cleared; explicit reset approved 2026-12-02 |
| Auto sign-in | "sign in info in an ENV" | Agents never enter credentials; auth manipulation excluded |
| Focus snap-back | Asked in the Claude chat whether to pause instead of pulling the window forward within 750 ms; no answer recorded | Snap-back on by default (`focus_lock_enabled`) |
| Biological names in code | Aaroneous rule against them | Not stated for Maelstrom |
| Embedded `no_std` | Aaroneous wish for PLC and microcontroller firmware | `maelstrom-core` keeps a dormant `no_std` line; enabling it needs `libm` |

## Comparison log

| Date | Moved or merged | Notes |
| --- | --- | --- |
| 2026-12-11 | — | File created. All entries are `proposed`; none moved yet. Maintainers set: Claude here, Codex in `PROPOSED_CHANGES.md` |
| 2026-12-11 | — | Pattern run 2 added six proposals and `RG-MAINLOOP-01`. Against `PROPOSED_CHANGES.md`: `PROP-LOOKAHEAD-01` complements Codex's `PROP-PREDICTION-LEDGER-01` (the ledger grades guesses, the search produces them); no duplicates |
| 2026-12-11 | — | Run 2 rewritten after owner correction: the six proposals now decide in rung programs; module-level designs withdrawn. Added `RG-DECIDE-IN-RUNGS-01` |
| 2026-12-11 | — | Added `RG-SKELETON-FILLS-BLANKS-01`, `RG-ONE-REALITY-01`, the four-copy finding and `PROP-POLICY-SINGLE-SOURCE-01` |
| 2026-12-11 | Codex `PROPOSED_CHANGES.md` "Reconciliation with the committed December harvest" | Complementary pair. Codex took the eight older rows as proposed and sharpened each acceptance test: hold on a look-alike screen, cancellation between lease release and acquire, and a borrowed scale stays a hypothesis. Run 3 restated the same eight in rung form and cites those tests. Codex's `PROP-PACKML-01` `Suspending` state complements `PROP-SESSION-KEEPALIVE-01`: PackML names the external wait, and the keepalive rung bounds it |
