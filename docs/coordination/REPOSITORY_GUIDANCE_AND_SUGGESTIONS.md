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
| `PROP-EXECUTIVE-OVERRIDE-01` | `--force-card`: one named card replaces the executive's choice until cleared, like a Studio 5000 I/O force. Visible, logged, and the hard stop still wins | Closest is `run-card` (`handle_run_card_trial`, `deck_pipe_server.rs`), which runs once | none | The force survives a host restart and shows on the receipt. The hard stop wins over the force. Clearing it restores normal arbitration on the next tick |
| `PROP-GUIDED-TAKEOVER-01` | A takeover becomes a labelled demonstration and resumes from the observed state. A card may ask the player for help ("take me to your farm") and bind the route to the profile | `dispatch_supervisor.rs` auto-resume; nothing records demonstrations | extends `PROP-DIGITAL-TWIN-01` | A replayed takeover carries the interrupted card ID. Resume picks the node that matches the screen after the takeover |
| `PROP-SCREEN-REENTRY-01` | Recognize the current screen, map it to a routine-graph node, resume there | `MenuGraphSpec` (`engine_profiler.rs`), `ui_transaction.rs` | none | Starting from each shared minigame wrapper screen reaches the routine's end state without restarting from the top |
| `PROP-SUMMON-SELFCHECK-01` | On attach, one checklist: hash, build diff, memory layout, UI tree, wizard identity, seed the Calibrate tally. Play stays disarmed until it passes | `build_diff.rs`, `client_preflight.rs`, `calibration_restore.rs`; no memory-layout check exists yet | extends `PROP-AUTONOMOUS-COMMISSIONING-01` | A known build passes. A changed build lists new items as hypotheses. An unreadable build stays in Observe and names the failing step |
| `PROP-SECTOR-PROFILES-01` | The owner's W101 3×3 sector map (navigation 2,4,5,6,8; games 2,5,8; menus 2,5,8,9; vitals 7; quests 8; social 3) as pack data that drives reduced capture | Only in the archived C# fixture `capture_sector_parity_v1.json`; lost in the Rust port | none | The three archived window sizes reproduce the archived rectangles exactly |
| `PROP-RECORDING-LAYERS-01` | Merge recordings of one activity into a composite where every field names its source layer; never overwrite | `recording_env.rs`, `replay_index.rs`, `multiview_agreement.rs` | extends `PROP-RECORDING-ENV-01` | Merging fills a missing UI scale from the second recording, cites it, and leaves both originals byte-unchanged |
| `PROP-LEASE-SUCCESSION-01` | A controller change becomes a handoff instead of stop-and-restart: the incoming controller proves identity and fresh observation, then the outgoing one releases keys and passes card state (from devtools' qualified-leader handoff) | `revoke_lease_generation` (`deck_pipe_server.rs`) | none | A handoff mid-card ends with one lease holder, no held keys during the gap, and the card resuming at its recorded node |
| `PROP-DEFERRED-INVESTIGATION-01` | One record (what, where, why, evidence, earliest time, scope needed) emitted by new build-diff items, high-surprise predictions and OCR misreads. The scheduler drains it when that scope is available. This doubles as the live-test queue | `build_diff.rs`, `prediction_ledger.rs`, `reader_scorecard.rs`, `operation_scheduler.rs` | none | Each source creates one record. An offline-only drain runs the offline records and leaves the Calibrate one queued |
| `PROP-HELD-READING-01` | A `Held` sensor reading between fresh and `Unknown`: the last good value, valid for a per-fact hold window, dropped at once on contrary evidence. Rules may use it to keep avoiding combat and keep following a route, never to start combat (a Studio 5000 I/O module's hold-last-state, then fault value after the connection timeout) | `SensorFactValue` in `adapter_sensors.rs` has no held state; a stale reference becomes `Unknown` at once | none | A 1 s gap in HP reads with no damage cue stays `Held` and the route continues; a damage flash or a 6 s gap gives `Unknown` |
| `PROP-SCREEN-PRIOR-01` | Screen classification uses the recorded transition graph as a prior (SFC). Entering a screen along a known transition needs the normal threshold; any other entry needs a higher threshold plus a second independent cue | `classify_screen` (`ternary_hdc.rs`) is memoryless; `engine_profiler.rs` records transitions that classification never reads | extends `PROP-SCREEN-REENTRY-01` (here) | Replayed Doodle Doug close-menu frames never classify as in game; a cold start on the high-score screen still re-enters when text and prototype agree |
| `PROP-CHAIN-BLEND-01` | Cards may end in a zone instead of a stop point. The next card starts once the current one is inside its zone and the next card's preconditions hold, like a robot's zone versus `fine` points; the single input owner still orders the key events | No blend or overlap field in `card_stack.rs`, decks or rungs | none | Walk-then-swing with a zone starts the swing before the walk card reports done, with no gap in held keys; with `fine` it behaves as today |
| `PROP-LOOKAHEAD-01` | One game-neutral bounded search (state, legal moves, pack transition model, scoring rung, depth and time budget) whose guesses go to the prediction ledger before the outcome | Nothing shared: `gamer_cognition.rs` lookahead is aim lead, `card_stack.rs` `max_depth` is nesting, minigame bridges react per frame | extends `PROP-PREDICTION-LEDGER-01` (Codex) | On recorded Sorcery Stones boards, depth-2 finds a two-step chain greedy play misses, and both guesses are graded in the ledger |
| `PROP-READ-THE-MANUAL-01` | Minigame onboarding reads the help page first and records each control and rule as a `Provisional` pack fact citing the frame, before any trial input; Calibrate then confirms or rejects them | Nothing in `crates/` or `games/` reads the help pages | none | A minigame's onboarding record lists its help-page controls as Provisional facts with the frame hash |
| `PROP-TEST-EDIT-01` | A Studio 5000 style test edit: swap a rung or card fill-in into the running loop for N ticks, keep receipts, then accept or cancel. Makes the main loop the easiest place to try something live | `run-card` (`handle_run_card_trial`) runs one card once; the Calibrate tier grades trials; `verify-glassbox` blocks new input-driving examples | none | A test edit runs inside `run_bounded_tick` for its tick budget, its receipts carry the edit ID, and cancel restores the prior rung byte for byte |

## B. Guidance for how the repository works

| ID | Guidance | Source | Twin |
| --- | --- | --- | --- |
| `RG-NAMING-01` | Use analogies for design and in module headers. Name modules and types for what they do (`trait_inheritance`, not `epigenetic_traits`). New modules follow this; existing names stay until the owner rules, because renames touch registry IDs | Owner rule in the Aaroneous chats (2026-09-03); about 20 Maelstrom files use biological names | none |
| `RG-REPEAT-01` | When a question repeats a settled thread, answer with that proposal's next acceptance test, not a new architecture. Example: "manage context like an AI" (Aaroneous, September; this repository, December) resolves to `PROP-DECISION-CONTEXT-01` | Pattern harvest P4 | extends `PROP-DECISION-CONTEXT-01` (in an uncommitted register edit at `7ea904c0`) |
| `RG-WAIT-01` | Prefer waiting and re-verifying over aborting. A stop is a last resort, chosen for a reason the receipt names. The owner raised this more than any other complaint, in every agent's chats | Conversation harvest §1a | none |
| `RG-SETTLED-01` | Before proposing, check the "settled" list in the conversation harvest. Capability tokens, the claim-evidence gate, the master registry, differential `--update-hash`, the prediction ledger, the reader scorecard, delta vision and the lexicon already exist | Conversation harvest §3 | none |
| `RG-MAINLOOP-01` | When a live trial needs something the main loop lacks, add it to the loop (a rung, a card fill-in, a test edit), never a standalone driver. The owner said this seven times between 2026-11-23 and 12-10 | Pattern harvest P12 | none |

## C. Code that contradicts a written rule

| ID | Contradiction | Where | Fix sketch |
| --- | --- | --- | --- |
| `RG-RESUME-DOCTRINE-01` | `AGENTS.md`: in NORMAL mode, focus loss and mouse movement auto-resume after quiet and a countdown. The code set the explicit pause latch instead | **Fixed.** `focus_supervisor.rs` (`8012de56`): focus lost past the 750 ms grace and 400 ms of user activity now take implicit pauses. Tests cover resume after takeover, resume when focus returns, SAFE mode not resuming, and latching once the 60 s focus budget runs out. `deck_pipe_server.rs` tick gate: a low-level-hook takeover is now an implicit pause, and each unlatched tick calls `observe`. Dispatch there already resumed through `guarded_resume`, so the latch's real harm was status and the supervisor reporting `ExplicitlyPaused` after dispatch had resumed | Still latched, by design: the hard stop, the operator `pause` command, the transport `controller_pause`, lease-revoke takeover and the social-turn pause. The `controller_pause` half of the gate split sits in another agent's uncommitted edit of the same lines and lands with their commit |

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
