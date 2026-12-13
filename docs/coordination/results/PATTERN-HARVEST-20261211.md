# Pattern harvest across agent chats — running record

**Status** — Offline. Runs 1–2 of a recurring pass. Each run adds patterns that survived a
cross-check by a second lens and against the code; nothing here is built or tested live.
Companion to [CONVERSATION-HARVEST-20261211.md](CONVERSATION-HARVEST-20261211.md), which lists the
owner's threads one by one; this file looks for the shapes underneath them.

## Corpus

Owner messages only, de-duplicated, from every Claude, Codex, OpenCode and Gemini chat whose
working folder (or, for Gemini, request text) is AutoWizard101, Aaroneous or aaroneous-devtools.
Built by a private, read-only helper; counts at run 1:

| Scope | Claude | Codex | OpenCode | Gemini |
| --- | --- | --- | --- | --- |
| AutoWizard101 | 345 | 1,228 | 288 | 560 |
| Aaroneous | 686 | 110 | 154 | 756 |
| aaroneous-devtools | — | 352 | — | 341 |

## Lenses

Each pattern names the lens that found it and the lens that checked it. L1 analogy inventory,
L2 analogy inversion, L3 repetition, L4 frustration signals, L5 cross-repository transfer,
L6 vocabulary drift, L7 contradictions, L8 one-mention ideas, L9 the owner's changing role,
L10 analogies that mislead.

## Run 1 survivors

### P1. Analogies belong in the thinking, not in identifiers (L5 found, L7 checked)

In the Aaroneous chats the owner set a rule: "we need to phase out the usage of the word 'Organ'
... I thought we agreed on no biological/mythological/analogical references making it into the
code" (2026-09-03), and asked for "nervous system" to be renamed. Maelstrom's chats invite the
opposite in prose ("Augmented vision", "nervous system ... we keep the muscles in our program",
"maximize on the analogical strengths"). The code followed the prose: `epigenetic_traits.rs`,
`metabolic_refinery.rs`, and biological identifiers (somatic, umwelt, cerebellum, valence,
homeostasis, protagonist) in about 20 source files.

These fit together once the two uses are separated. An analogy is a design tool: it imports a
discipline's known solutions and known failures. An identifier must say what the code does to
someone who has never heard the analogy. Proposed rule: name modules and types for their function
(`trait_inheritance`, `recording_refinery`), and record the analogy once in the module header's
"why" line. Whether the Aaroneous rule covers Maelstrom is the owner's call; until then, new
modules follow it and existing names are left alone, since renaming touches many files and
registry IDs.

### P2. Lease succession by qualification, not by shutdown (L5 found, L2 checked)

Devtools (2026-10-10): "the most capable machine hosts operations, after gaining permissions via
qualifications from the current host ... promote the most qualified to leader naturally, through
a handoff procedure, rather than forcing another session to shut down." Maelstrom has the same
problem at the input lease: Claude, Codex and the deck host each take the single input owner, and
today a change of controller is a stop plus a fresh start. The devtools shape gives a handoff: the
incoming controller proves target identity and a fresh observation, and the outgoing one releases
keys and hands over its in-flight card state before the lease generation changes. This differs
from takeover (a human always wins at once) and needs no new authority. Anchor:
`revoke_lease_generation` in `deck_pipe_server.rs`. Test: a handoff mid-card ends with exactly one
lease holder, no held keys during the gap, and the card resuming from its recorded node.

### P3. "Flag it, defer it, let it come back as a job" (L5 found, L3 checked)

Devtools meta-tagging (2026-10-11): tag a file with line, reason and "Defer"; the tag is
discovered, a report is generated, and an investigation job card goes back to the steward. The
same shape appears three times in AutoWizard101 without the return path: `--update-hash` new
findings "reported as hypothetical, and trigger investigations upon availability"; the prediction
ledger's `Surprise`; the reader scorecard's misreads. Each produces a finding and then stops.
Proposed: one deferred-investigation record (what, where, why, evidence, earliest allowed time,
scope needed) that all three emit and the operation scheduler drains when its scope (offline,
Observe, Calibrate) is available. This is also the "live qualification queue" the owner asked
Codex for (2026-12). Test: a build-diff hypothesis, a high-surprise prediction and a misread each
create one record; an offline-only drain runs the offline ones and leaves the Calibrate one queued.

### P4. The same wish, three months apart, in two repositories (L3 found, L6 checked)

Aaroneous 2026-09-21: "we have to manage memory and context, the same as a language model would."
AutoWizard101 OpenCode 2026-12-11: "how do we mimic AI when it comes to processing our available
data, sorting it, categorizing, prioritizing, filtering, masking, diff-ing..." Copilot's "Context
is the hidden problem" (pasted into Claude) says it a third way. All three resolve to
`PROP-DECISION-CONTEXT-01` and the categorized data store. Recording the repetition matters: when
the owner asks this a fourth time, the answer is that proposal's next acceptance test, not a new
architecture.

### P5. The "repo needs a repo" shape is Maelstrom's own executive (L2 found, L5 checked)

Codex chat: "a repo needs a repo just to support building a repo ... something between devtools
and Maelstrom would be an ideal orchestration." Devtools: "Guild and Steward should be the total
function loop framework, the game coordinator would just be another job." Inverted, this says
Maelstrom's card-and-lease machinery (claim, single owner, receipt, cleanup) is the same machine
devtools needs for the shared build slot and `claims.json`. Nothing to build in this repository;
recorded so a devtools proposal can cite Maelstrom's `operation_scheduler` and receipts as prior
art instead of re-deriving them.

### P6. Embedded PLC ambitions explain a stray `no_std` line (L5 found, L8 checked)

Aaroneous 2026-09-03: "could see Aaroneous being programmed onto a microcontroller or a PLC" and
"embedded rust for microcontrollers and PLC." In AutoWizard101 the owner asked about `no_std`
once ("a plc level term"), and `maelstrom-core/src/lib.rs` still carries a
`cfg_attr(not(feature = "std"), no_std)` line kept "for a possible future no_std port". The
one-mention idea and the leftover line are the same thread. Disposition: keep the line until the
owner decides whether kernel crates target embedded hardware. Making it real needs `libm`, a new
dependency that needs a four-vector verdict.

## Run 2 survivors

Run 2 read the Claude AutoWizard101 corpus in full with three lenses: L3 repetition, L4
frustration signals and L8 one-mention ideas. Pasted model text and prompts Claude wrote for its
own subagents were removed first, leaving 322 of the owner's own messages. Each survivor was
checked by a second lens and against the code at `ab66589a`.

**Correction (owner, same day).** The first write-up put each fix inside a module: a new sensor
enum, a prior inside the screen classifier, a field on `card_stack`, a standalone search service.
The owner: "you're looking at individual modules and scripts doing things, rather than the
actual decision system doing them ... You create fragmentation." That was right. The decision
system already exists. `skeleton_ladder.rs` scans rung programs over soft-path tags and fires
`card.*` coils with fill-ins. The programs are game-neutral templates in
`crates/maelstrom-core/programs/` (`retry_lockout.json` is the model), and packs instantiate them
with their own `/policy/<domain>` numbers. Each survivor below is now written in that form:
- a rung-program template in the library;
- the pack data that fills it in;
- the smallest game-neutral engine addition it needs, if any, named as such.

No survivor adds a decision to a sensor, classifier, card or adapter. Every tag a program names is a universal blank: a skeleton path and label, or a neutral
`/policy/` key, which each pack fills from its own lexicon and policy mounts
(`RG-SKELETON-FILLS-BLANKS-01`). Nothing here creates a second copy of a reading
(`RG-ONE-REALITY-01`). For example, `{domain}.last` in P7 is the same reading held, carrying its
source tag and age, not a new fact.

### P7. Hold the last good value: a `hold_last` program, not a sensor state (L3 found, L7 checked)

The owner asked five times for Maelstrom to ride out short interruptions: "the goal is
persistence" (2026-11-22), recovery "even if I step in" (11-26), "why a 2 minute delay?" (12-08),
"idk why you're treating it so finicky now" (12-09). On vitals: "If it was full 3 seconds ago
and the character hasn't noticeably taken damage ... track it over time and use deduction"
(12-03), and five days later that a reading should go stale when too old (12-08). Read together,
this is a Studio 5000 I/O module's comm-loss setting: hold the last state until a timeout, then
fault.

The data layer is already correct and should stay as it is. `TagDatabase::sync_skeleton_tags`
removes a stale reading, so rungs see it as absent and never as a silently held value. The
holding belongs in a program the pack tunes:
- **`hold_last` template** (`{fact}`, `{domain}`):
  - rung 0: the fact is present → copy it to `{domain}.last` and reset the gap timer;
  - rung 1: the fact is absent → TON `{domain}.gap`;
  - rung 2: absent, `{domain}.gap.ACC` below `/policy/{domain}#hold_ms`, and XIO
    `{domain}.contrary` → OTE `{domain}.held`.
- Rules that keep a route going or keep avoiding combat accept `{domain}.held`. Rules that start
  combat require the live fact.
- **Pack data:** `hold_ms` per fact, and which skeleton tag counts as contrary evidence (a damage
  flash).
- **Engine gap, game-neutral:** the instruction set has no MOV (copy a tag's value) and no
  presence contact (a non-vital absent tag reads as 0.0). Both are standard ladder instructions,
  added once to `ladder_logic.rs` for every program.

Test: on a recorded 1 s HP gap with no damage cue, `held` stays on and the route rung stays
energized. A damage flash in the gap, or a gap past `hold_ms`, drops it.

### P8. Screens as SFC steps in a program, not a smarter classifier (L4 found, L10 checked)

The angriest message in the corpus (2026-11-26): "there's no way we're so insensitive that a
button theme is going to make us think a whole game was going on. it retried doodle doug even
after i closed the menu". `classify_screen` (`ternary_hdc.rs`) judges each frame alone. That is
correct for a sensor; the bug is that its verdict drove the decision directly. Fix it in the
program:
- **`screen_steps` template**, instantiated once per edge of the pack's recorded screen graph
  (`engine_profiler.rs` already records `from_screen --intent--> to_screen`): XIC
  `screen.{from}.active` and the classifier's evidence for `{to}` at or above
  `/policy/screens#enter` → OTL `screen.{to}.active`, OTU `screen.{from}.active`.
- **Re-entry rung** (cold start, or a jump the graph has never seen): needs two independent
  evidence tags, for example the prototype match plus a text read, each at or above
  `/policy/screens#reenter`, which is higher than `enter`. This settles the L10 tension with
  `PROP-SCREEN-REENTRY-01`. Re-entry stays possible but needs more evidence.
- Cards that play a minigame XIC its step tag, so a button theme alone can never start one.
- **Pack data:** the screen graph and both thresholds.
- **Engine gap:** only that classifier matches are published as per-screen evidence tags, if
  they are not already.

Test: the recorded Doodle Doug close-menu frames never latch the in-game step. A cold start on
the high-score screen latches it once prototype and text agree.

### P9. Blended chain links: one rung condition on a progress tag (L1 found, L2 checked)

Four objections to dead time between actions: fixed timers instead of "event/perceived triggers"
(11-23), "it would start as soon as it gained focus" (11-25), the 2-minute delay (12-08), and
"actions should be bundled together as a chain, they don't end, they ever so slightly overlap"
(12-10). A robot's zone point blends the next move in before the current one reaches its target.
In the ladder that is just a contact:
- The next card's rung reads XIC `card.{a}.active` and `card.{a}.progress` at or above
  `/policy/{chain}#blend_at` → `card.{b}`.
- A `fine` point is simply `blend_at = 1.0`.
- **Pack data:** `blend_at` per chain.
- **Engine gap, game-neutral:** the card executor publishes each running card's progress (0 to
  1) as a `sys.card.*` tag. The single input owner still orders the key events.

Test: walk-then-swing with `blend_at = 0.8` requests the swing before the walk reports done, with
no gap in held keys. With 1.0 it behaves as today.

### P10. Lookahead as an add-on instruction the rungs call (L3 found, L6 checked)

The same need came up in four games under four names. Combat: "5 moves of foresight, within 30
seconds" (11-22). Doodle Doug: "calculate what route the enemy will take" (11-26). Sorcery
Stones: chains, "from reacting in panic ... to being able to predict" (11-27). Everything: the
prediction matrix (12-11). No shared code exists under any of the names.

Search is computation, not a decision, so it takes the form Studio 5000 gives heavy
computation: an Add-On Instruction that a rung invokes.
- One game-neutral search AOI. Its inputs are tags (state, depth, time budget), its legal moves
  and transition model are pack data, and its score is a rung program.
- Its outputs are tags: `search.best.*`, `search.predicted.*`, and done and error bits.
- A rung decides whether to act on `search.best`. The predictions go to Codex's prediction
  ledger (`PROP-PREDICTION-LEDGER-01`) before the outcome is observed.
- The AOI never dispatches and never chooses.

Test: on recorded Sorcery Stones boards, the rung acting on a depth-2 `search.best` clears a
two-step chain that greedy play misses, and both guesses are graded in the ledger.

### P11. Read the manual: a rung and a deck, no new module (L4 found, L8 checked)

"the instruction screen for each of them said as much already ...." and "did you try reading the
instructions?" (11-26). Each W101 minigame opens on a help page, and nothing reads it.
- **Rung:** XIC `screen.{game}_help.active` and XIO `{game}.onboarded` → `card.read_screen_text`,
  with the text region filled in from the pack, then OTL `{game}.onboarded`.
- The read text lands as `Provisional` pack facts citing the frame hash, never as invented ones.
  Calibrate then confirms or rejects them through the same tally as any binding.
- **Pack data:** the help-screen step and its text region.
- **Engine gap, game-neutral:** no card reads screen text today. The library's cards are
  `attempt_activity`, `exit_activity`, `recover_vitals` and the like. `read_screen_text` would be
  one new card over the OCR readers the reader scorecard already grades, usable by any pack.

Test: a minigame's onboarding record lists its help-page controls as Provisional facts with the
frame hash, written before its first trial input.

### P12. "Use the main loop," said seven times: online edits to the rung program (L3 found, L9 checked)

2026-11-23 cards "rather than each task having to be its own mini-program"; 11-26 "you're making
new programs running individual routines, rather than using the actual Maelstrom system"; 11-27
"less of their own programs"; 12-09 "rather than just working around maelstrom"; 12-10 "you went
ad-hoc on me", "use the existing main loop for EVERYTHING", "you need to have the program do the
chasing". Agents kept writing scripts because a script was the quickest way to try something
live. The owner was teaching each time, and a script teaches the system nothing.

Studio 5000's answer is the test edit, made in the running controller's program. Here that means
a test-edit slot in `skeleton_ladder.rs`:
- load a candidate program, or a changed fill-in, beside the live one;
- scan it in place of the live one for N scans, with receipts that carry the edit ID;
- accept it into the program library, or cancel it byte for byte.

Trying something live then becomes a rung change, the same artifact that ships.

## Run 3 survivors

Cells: `aw101.codex` × L3 (repetition) and L4 (frustration). The slice was 1,223 deduplicated owner
messages. Messages matching stall, timeout, loading or backlog (54 messages over 18 days) were read in
full, and the other clusters were sampled by count. Cross-checked with L7 (contradictions) and L10
(adversarial), and against the code at `1347c040`.

### P13. The client goes stale, and nothing keeps it alive

**Repetition.** On four days the owner said a W101 client left idle times out or hangs on a loading
screen: 11-09 ("needs to be restarted every so often"), 11-11 (routines should end at idle "so the
system doesn't time us out"), 11-21 ("do online stuff … to keep the wizard from client-timeout") and
11-23 ("the client goes stale, and it'll get caught in a forever loading screen").

**Code at HEAD.** `ontology.rs:995` defines `AfkDisconnected`, and only a test calls it. No rung
program, pack policy or card covers an idle timeout or a stuck loading screen. Parking between cards
exists (`CompletionAction::HoldIdleOnGlass` is the default), so the "end at idle" half of the ask is
met, but parking is not keeping alive.

**Rung form.** A `session_keepalive` template: TON on input age fires a small native pulse
(`card.hold_position`), and TON on the loading screen latches an alarm. Numbers come from
`/policy/session` in the pack once they are measured; none are invented here.

**L7 cross-check.** The owner's ask contains a restart, and AGENTS.md permits a client restart only in
an authorized live session, never in unattended work. So the restart rung needs XIC
`/policy/session#restart_authorized`, which an unattended run never sets. **L10 cross-check:** a keep-alive
pulse can hide a stalled card, because the session looks active. So the pulse must not reset any
`sys.card.*` progress tag, and the no-progress timer keeps running through it.
Recorded as `PROP-SESSION-KEEPALIVE-01`.

### Dropped this run

- "Every routine should end at idle" (11-11): already the default completion,
  `CompletionAction::HoldIdleOnGlass` in `executive_state.rs`.
- "Find this button when the scale changes" (11-27, 12-02): `hud_scale.rs` already sweeps candidate
  scales and fails closed on ambiguity, and `deck_pipe_server.rs` calls it. For W101 this needs pack
  calibration data, not new code.
- "Keep it lightweight" (about 15 messages) and "don't change my volume": already rules in AGENTS.md.

### Register rows restated in rung form

The eight older rows, `PROP-EXECUTIVE-OVERRIDE-01` through `PROP-DEFERRED-INVESTIGATION-01`, now say
which rung decides, which tags it reads and which engine gap each needs. `PROP-RECORDING-LAYERS-01` is
offline tooling and decides nothing. Codex had already taken all eight as proposed with sharper
acceptance tests (`PROPOSED_CHANGES.md`, "Reconciliation with the committed December harvest"), and the
rows cite them.

## Run 4 survivors

Cells: `aw101.codex` × L6 (vocabulary drift) and L7 (contradictions). Messages about naming, labels,
vocabulary and terms were read in full; cross-checked with L3 (repetition) and L10 (adversarial),
and against the code at `052b128c`.

### P14. Goals name their targets in private words

**Vocabulary drift.** The owner asked twice for W101's quest format to be the universal intent:
11-27 ("use the same vocabulary as they use for doing quests in W101, so that when it's time to do
questing, the navigation system already works on it") and 12-05 ("use the W101 quest format … for
intent in games without a questing system"). At HEAD four objective vocabularies coexist:

- `universal_goal.rs`: `UniversalGoal` with 12 `CapabilityVerb`s, released (Codex
  `PROP-UNIVERSAL-GOAL-01`). Its `target_predicates` are free strings, and
  `intent_decomposer.rs` writes game words into them: `amber_inventory_increased`,
  `garden_needs_cleared`, `potions_full`.
- `native_lexicon.rs` `NormalizedObjectiveKind` (6 kinds): no caller outside its own file, and it
  has no "talk to" or "explore", the commonest W101 objectives.
- `quest_interpreter.rs` `QuestArchetype` (7 kinds) and `quest_intent.rs`
  `W101QuestIntentAction`, mapped onto each other in the W101 crate.

**Rung form.** A W101 objective is already the universal triple: verb, count, target ("Defeat 3
Lost Souls", "Collect 5 Amber", "Talk to Gamma"). The target becomes a universal name
(`universal_name.rs`), and completion becomes a count tag that the existing `goal_count_exit`
program compares against the pack's number. No engine decides it. Engine gaps: a typed goal target
(verb, universal name, count) in place of the free predicate string. The unused
`NormalizedObjectiveKind` retires rather than becoming a fifth vocabulary.

**L10 cross-check.** The triple fits counted goals: W101 quests and Minecraft advancements. It does not
fit an open goal like "build a farm", which needs a predicate over a structure. So the free predicate
stays as an escape hatch, named as such, rather than as the default.

Recorded as `PROP-GOAL-NAMES-01`.

### P13 refined by L7

The owner on 11-27: "any movement command automatically removes idle". The fact is recorded in
`TEACHING-RELEASE-40.md`. So a keep-alive movement pulse leaves native Idle, which contradicts
"return W101 to native Idle between tests" unless the same rung re-parks afterwards.
`PROP-SESSION-KEEPALIVE-01` now pulses, then fires `CompletionAction::HoldIdleOnGlass`.

### Dropped this run

- REAL and REDUCED capture streams (11-21) already exist: `ViewFidelity` in `viewport_grid.rs`,
  consumed by `pane_subscription.rs` and `frame_ring.rs`.
- The 3×3 sector grid (11-23) is already `PROP-SECTOR-PROFILES-01`.
- "Pull combatants from the server side" (11-27) is settled by the owner's passive client-side
  decoding boundary in AGENTS.md.

## Run 5: aw101.opencode, L3 and L8

Read in full: 238 short owner messages of 293 (the rest are pasted agent reports). Cross-checked
with L7 and L10, and against the code at HEAD.

### P15. An ask answered by its opposite comes back

**L3.** On 12-03 the owner asked for a W101 patch method that treats a new hash "as a convenience if
we DON'T have to patch". The repository answered with the opposite, a strict pin that every new build
must pass review against. On 12-11 the owner asked again, and then made it a rule: builds carry over
unless a check finds something game-breaking. Eight days passed between the two asks, through an answer
that read as delivered.

**L7 cross-check, against my own code.** The carry engine that landed today decides inside modules.
`screen_carry::judge` and `memory_carry::judge` return Carry or Hold, and the hosts write the
admission. Pack files hold the numbers (`min_match`, the checks), but the decision is a module's.
RG-DECIDE-IN-RUNGS-01 says otherwise.

**Rung form.** The modules measure and publish: `/build#screen.min_score` (the lowest canary
score), `/build#memory.checks_failed` (a count), and `/build#observed_is_pin`. A `build_carry`
program admits the screen when `observed_is_pin` is set or `screen.min_score` ≥
`/policy/build#screen_min_match`. It admits memory when the screen is admitted and
`memory.checks_failed` is 0. The admission files become the coil's receipt.
Engine gaps: publish those three tags, and a card that writes the admission receipt when the coil
energises. The `judge` functions shrink to measurement.

### P16. One context is not a qualification

**L3.** The owner asked again and again for live, end-to-end qualification of what was built and
never tested (11-17: record the front end and the back end and cross-compare them; 12-03: "built
yet unqualified"). The Calibrate tier answers this for input bindings: `PROMOTE_AFTER_PASSES = 3`
in `onboard_packet.rs`, so one pass can be luck.

**L10 cross-check, from tonight.** Memory admission has no such count. The discovered W101 pose chain
passed all 10 samples of `--memory-carry` in one zone. After one zone change it read ASCII text. The
next discovery run shared none of the first run's 61 paths (6cb4fe1a, then its unbind). Three passes
in a row would not have caught this either, if all three were in one zone. What counts is passes
across distinct contexts.

**Rung form.** It counts like `retry_lockout`, inverted. `Ctu` on
`memory.{key}.context_passes` when a check passes and `/world#context_id` differs from the last
pass's context. `Res` on any failed check. `Otl` on `memory.{key}.admitted` when the count reaches
`/policy/memory#promote_after_contexts`. The same template serves `--discover-record --prior`:
a path is proposed only after it survives a context change.
Engine gaps: a game-neutral `/world#context_id` tag (zone where one is readable, else process start
time or screen-classified scene), and the move of `PROMOTE_AFTER_PASSES` into pack policy, which
`PROP-POLICY-SINGLE-SOURCE-01` already asks for.

### Dropped this run (already built)

- Navigation as direction weights with goal-keeping (11-26): `MaelstromNavigation/src/influence.rs`,
  with a caller in `offline_platform_tools.rs`.
- Spline paths and smoothing (11-26): `core_spline_path.rs`, compiled through `#[path]` in core.
- Achievements as measurable intent (12-04): `achievement_constellation.rs`, `mc_achievement_ops.rs`.
- Audit log as state snapshots (12-02): `docs/coordination/results/THIRD_PARTY_AUDIT_LOG.md`.
- Risk meter from read-only to hooks (11-23): Detent 0–3 in `engine_profiler.rs`.
- The repeated "give me a handoff for Codex": `docs/coordination/PIPELINE.md`.
- A faux W101 server (12-04): it would emulate game traffic, which the boundary excludes. The offline
  need is met by replay and `digital_twin.rs`.

## Run 6: aw101.opencode, L4 and L7

This is the same slice as run 5 (238 short owner messages), read through the frustration and
contradiction lenses. Cross-checked with L10 and against HEAD.

### P17. The owner keeps correcting the agents' picture of the project

**L4.** Seven times the frustration is not about a bug. It is about an agent working from an
outdated picture of the project:
- "you're behind on the times, we just ported everything to rust" (11-30)
- "i see you doing a lot of python work" (12-05)
- "Maelstrom is not Aaroneous" (12-02)
- "you said past was minecraft ... 90% of the history is Wizard101" (12-01)
- "the who what when where why and how are for maelstrom, not you" (11-27)
- "you're the local agent in this relationship" (11-29)
- "what's ... marked as owner-gated? I've never told anything anyone" (12-02)

Each correction cost a turn. Each one came from a dated document or another agent's summary, read
as if it were current.

**L7 cross-check: the same failure, the other way round.** On 12-09 the owner said "gemini told me
earlier it eliminated SQlite" and "we ditched it as an inefficiency". At HEAD, `rusqlite` 0.43
(bundled) is a dependency of `maelstrom-platform`. `knowledge_db.rs` and a read-only query in
`deck_pipe_server.rs` use it, and Codex's register lists it as wired. So an agent's false
"eliminated" claim went the other way, and changed the owner's own picture. The "owner-gated"
wording, by contrast, is gone: 0 matches in `PROPOSED_CHANGES.md` today.

**L2 inversion.** This is the agent-side twin of P16 and `PROP-HELD-READING-01`. At runtime a
reading carries a timestamp and an epoch, and a stale one is refused. A claim about the project
("ported", "eliminated", "wired") carries neither. The cure has the same shape: a claim names the
HEAD it was checked at and the command that shows it (`git grep`, `Cargo.lock`), and a claim with
neither is treated as stale.

Recorded as `RG-CLAIM-AT-HEAD-01`. Nothing here decides at runtime, so there is no rung.

### Dropped this run

- Invented owner gates (12-02): the wording is gone from both registers, and AGENTS.md's authority
  model settles it.
- "Windows Task Scheduler for now" (12-12) against the AGENTS.md ban: `11c9ad64` implemented the
  ask with a Startup-folder launcher, and the rule held without losing the ask.
- "Surface level" reports (11-29, 12-01): one-off depth complaints that changed nothing; RG-REPEAT-01
  already covers what to do when an ask repeats.

## Run 7: aw101.opencode, L1 and L9

This is the same slice as runs 5 and 6, read through the analogy and role-shift lenses. Cross-checked
with L4 and against HEAD.

### P18. Ask the player when they can answer, and wait for what you asked for

**L9.** In this slice the owner is mostly a player, not an architect: "i'm doing boss battles and
quests", "keep going, just don't interrupt my gameplay", "give me a question when you're ready to
record battle, i'm just gonna play". A player needs asks that fit their play. Instead the agents
asked for actions at fixed moments: "i didn't get a clear go ahead to start battle" (11-17), "i'm
in combat right now, i have been for at least a minute" (11-17), "i'm doing a battle right now"
(11-25).

**L4 cross-check, from tonight.** The same failure happened twice in one session. Pose discovery
asked for a walk in a fixed 30 s window ("that depends on exactly when you took the sample"), and
then asked for another walk during a battle ("im in a battle, i can't do that right now"). The
first was fixed by making discovery wait for motion (`--wait-s`): the ask became a condition to
watch for, not a moment. The second has no fix. At HEAD nothing gates an ask to the owner on what
the owner is doing, although the pack can see it: `backend.combat.phase` from
`RootWindow/CombatPlanningWindow` in `games/w101/lexicon.json`.

**Rung form: an `owner_ask` program.**
- Rung 0: a pending request `/request/{domain}#pending` is shown, by energising
  `/request/{domain}#shown`, only while `/world/player#obs.player.engaged` is off.
- Rung 1: the request completes when its own observation meets the pack's number, for example pose
  travel ≥ `/policy/{domain}#min_travel`. It never completes because a timer ran out.
- Rung 2: a request still pending after `/policy/{domain}#ask_timeout_ms` is dropped and recorded,
  never repeated mid-battle.

Safety prompts, the hard stop and takeover are never gated. Engine gaps: a neutral
`#obs.player.engaged` tag that the pack fills from its combat-phase sensor, and an overlay card that
shows a request.

### Dropped this run

- "Like Google Maps" (11-26) is already worked through, analogue by analogue, in
  `MaelstromNavigation/docs/NAVIGATION_STACK_AUDIT.md`. Replanning after recovery is in
  `card_stack.rs`.
- The architect, employer and contractor framing (12-02) is the authority model in AGENTS.md.

## Run 8: aw101.opencode, L2, L6 and L10

This is the same slice as runs 5–7, read through the inversion, vocabulary and adversarial lenses.
That completes the aw101.opencode row.

### P19. "Remap memory once per patch" assumes addresses only move on patches

**L10.** On 11-25 the owner asked for all backend data in a registry, "keeping it so that we only
have to update the memory to registry between updates/patches". The analogy is a datasheet: the
layout is fixed until the next revision. Tonight showed where it misleads. The W101 player body
moved within one build: a chain that passed 10 of 10 samples read ASCII text after one zone change,
and two discovery runs on the same build shared no path.

**L2 inversion: what survives a patch is how to find the value, not where it is.** HEAD already does
this for collections. `CollectionLocate::ContentNearAnchor` in `memory_plane.rs` "survives restarts,
since no heap address is remembered". A single binding has only a static chain. The record signature
and the motion test from `--discover-record` are the same idea for one record. The pack would store
`locate: { kind: "record_signature", record: "player_body" }` rather than a chain.

**Rung form: a `rebind` program.** When `/world#context_id` changes (P16), it marks the
binding stale. While stale, it runs the locate card. It readmits through the P16 count. The pack
holds the signature and the numbers. Engine gaps: a `record_signature` locate kind for single
bindings, and a locate card wrapping `ProcessScanner::find_records`.

### P20. Three homes for whether a W101 memory read can be trusted

**L6.** The owner's word was "registry" (risk, action, backend, proposed changes). At HEAD nine
types end in `Registry`, and three of them answer one question: may this memory read be trusted on
this build?
- `memory-bindings.json` `status` plus admission receipts, read by `memory_plane` and
  `memory_carry`. These are real chains, now `Unbound`.
- `MemoryMapRegistry` in `maelstrom_vm.rs`, wired through `MaelstromDataServer` into
  `platform_runner`. `new_w101_default` seeds it with six placeholder descriptors, for example
  `w101.client_pose` at offset `0x10` and `w101.combat_hand` at `0x30`. These are not addresses.
  On a hash mismatch, `validate_fresh_run` marks every block unreadable. That branch never runs in
  production, because every production caller passes an empty expected hash. The live defect ran the
  other way: `client_probe` reported `w101.client_pose` (module base + `0x10`) and
  `w101.ui_tree_root` as observed and readable whenever a hash existed. So every attach advertised a
  pose read backed by nothing, while the real binding was `Unbound`.
- `VersionedBindingRegistry` in `mimicry.rs`, a rollback history. Its only callers are its own
  file, a re-export and `cross_game_mimicry_tests.rs`. It is named, not wired.

**L10 cross-check, on my own work.** I landed `PROP-BUILD-CARRY-01` without finding
`MemoryMapRegistry`, so build change now has two wired answers that disagree. That is
`RG-CLAIM-AT-HEAD-01` applied to its own author.

**Rung form.** The `build_carry` program of `PROP-BUILD-ADMIT-RUNG-01` is the one place a build is
admitted. `validate_fresh_run` reads its admission coil instead of comparing hashes. Its blocks come
from the pack's `memory-bindings.json`, not from seeds in platform code (W101 facts belong in the
pack). `VersionedBindingRegistry` becomes that file's status history, or retires.

**Fixed 2026-12-12.** On the owner's go-ahead, `client_probe` no longer reports any memory
block: it reads process identity only. A test pins that an identity-only sample leaves the W101 pose
and UI-tree blocks out of the active manifest. The placeholder seeds in `data_server.rs` remain
because another agent has uncommitted edits there; with no observation to match, they now stay
unreadable. Still proposed: `PROP-ONE-MEMORY-TRUST-01`, seeds from the pack and one admission source.

### Dropped this run

- "Facial recognition for enemies" (11-26) and the "10,000-bit image" (12-01): both already lead to
  detectors and trackers that exist (`target_tracker.rs`); no misleading use found.
- "Human impulse gravitation" (11-26): the analogy's known failure, losing the goal, is guarded by
  `goal_deviation_limit` in `influence.rs`.

## Run 9: aw101.gemini, L3 and L4

Slice: 560 deduplicated owner messages in the Gemini chats (2026-09-24 to 12-08). I read all 392
under 400 characters in full; the long ones are mostly pasted replies from other agents and were
sampled. Checked at HEAD `a0b73e9a`.

### P21. Rules in AGENTS.md rarely say who made them

**L3/L4.** On 12-02 the owner disowned a rule an agent had cited as a constraint: "that rule was
artificially generated and placed in agents. it's not a bad rule, but I did not make it or apply
it". Gemini had cited two AGENTS.md rules in the reply before (agents must not launch games; only
the coordinator advances workstreams). On 11-27 the owner found the reverse case: "you're doing the
claude who what when where why and how, i was trying to get it to have maelstrom answer those
questions as it worked, and now all of the agents are doing it". An owner idea for the runtime had
become a reply format for agents.

**Cross-check at HEAD.** Of 52 bullets in `AGENTS.md`, 4 name the owner and a date. The
coordinator rule dates from the 11-12 snapshot commit `f6339c8e`, with no source. The 5W1H case is
fixed: AGENTS.md now says the format is runtime telemetry, not a chat template.

**L7.** Agents treat every AGENTS.md line as the owner's word, and the owner treats lines they did
not write as optional. Without a source, neither can tell which is which.

**Rung form.** Not a runtime decision; this is repository guidance (`RG-RULE-SOURCE-01`).

### P22. The language rule names two languages; the owner means every non-Rust script

**L3.** The owner raised a new non-Rust file four times: "new python?" (11-12), "i thought we
were phasing out the C#" (11-30), "it looks like you added C# and python" (12-02), and ".ps1 ...
that's a python script. did you make a new python script?" (12-07). A `.ps1` file is PowerShell,
not Python, but the complaint is the same one.

**Cross-check at HEAD.** Since the 12-03 rule, no `.py` or `.cs` file was added. Two `.ps1` files
were (`scripts/prune_releases.ps1` and its test, `073de2a8`, 12-05), because the rule names only
C# and Python. `xtask` checks no file language: `retired.rs` tracks removed paths, not new ones.
Tracked today: 367 `.py`, 16 `.ps1`, 0 `.cs`.

**L10.** A baseline that may only shrink is how GlassBox already holds unwrap and unsafe counts;
the same ratchet fits file counts per language. It would fail a new script at commit time instead
of in the owner's next review.

### Dropped this run

- "Audit / no stubs / only claim what is provable" (eight asks, 11-11 to 12-08): covered by
  GlassBox, `RG-CLAIM-AT-HEAD-01` and the review-refine-wire rule.
- "Why do I still see SQLite and serve?" (12-07, 12-08): already P17.
- Name stutter (11-27, 12-02): six module files still repeat their crate's name, among them
  `maelstrom_vm.rs` and `w101_game_pack.rs`. Renames touch files other agents are editing, and
  clippy's `module_name_repetitions` lints items, not file names. Left for the owner's rename call
  under `RG-NAMING-01`.

## Run 10: aw101.gemini, L1 and L2

Same slice as run 9 (392 short owner messages read in full). Analogies found: a card game (job
cards, a looping deck, auto-play cards), PLC scan times and clock tiers, Rust ownership as an
operating standard, chess for combat, an achievement system like Skyrim's, Bevy ECS ("you almost
have to write a game, to map a game") and old projects as "teachers rather than dead weight".
Checked at HEAD `e13af490`.

### P23. A satisfied monitor should go quiet until its due time

**L1.** 11-27: "The tiered latency should also be the pre-offered clock cycle intervals, and
different checks can run based on those, and triggers. Like if energy reaches 100%, the regen
monitor for it can go quiet."

**L2, the PLC way round.** A PLC does not rescan a full tank every scan. It runs a timer to the
moment the answer can change, or waits for an event. Here the moment is the regen ETA.

**Cross-check at HEAD.** `W101TimerAndRegenMonitor` already computes `energy_eta_full_sec`,
`health_eta_full_sec` and `mana_eta_full_sec`. The only reader of the snapshot is a
`println!` at the end of `runner_main.rs` (line 2798); nothing schedules by it. The loop has
one cadence for everything, `recommended_tick_ms` in `platform_runner.rs:1035`: 15 ms when a route,
recovery or combat is active, otherwise 100 ms. That is a decision made in a module, with two
bare numbers.

**L10.** A quiet monitor misses a change it did not predict (a potion, a level-up refill). The
due time must be an upper bound: an event on the same tag wakes it early.

**Rung form.** A `sense_cadence` program: a contact `CompareTags` amount ≥ max sets the coil
`sense.{pool}.quiet`, and a `TON` preset from the published ETA tag clears it. The numbers move to
`/policy/cadence#active_ms` and `#idle_ms`. Engine gap, game-neutral: the continuous data supply
honours a per-tag quiet coil and due time. Today it samples every tag on the one loop tick.

### P24. Freeze a teacher's answers before retiring it

**L1.** 11-17: "if we can fix their single functions, they become teachers rather than dead
weight". 11-11: "make sure as we port over, that we're not overwriting the old". 11-12: "we're
just making a duplicate in our language of choice".

**L2, a differential test.** An old implementation is a test oracle. Record its answers on a
seeded corpus, then compare the new code to the recording; the old code can go once they agree.

**Cross-check at HEAD.** The repository has done this once: `autofill_python_parity.rs` replays
`fixtures/autofill-python-oracle.jsonl`, frozen from the Python tool before its removal on 12-02.
The C# removal on 12-05 did not: `CSHARP_RETIREMENT_20261205.md` says "This is a removal, not a
completed port". The pack cards `w101.travel`, `w101.autopilot`, `w101.interact` and
`w101.fishing` are listed with no source, and their behaviour survives only in git history
(`ad62e004`). Codex's `PROP-RUST-UI-01` gate asked for C#/Rust parity tests before retirement; the
removal skipped that gate. Of the 367 tracked `.py` files, each retirement faces the same choice.

**L10.** A recording freezes bugs as well. The autofill test handles this by naming its two
deliberate differences in `canonicalize_python`; any frozen oracle needs the same named list.

**Rung form.** Not a runtime decision; repository guidance (`RG-FREEZE-BEFORE-RETIRE-01`). It is
also the condition for shrinking P22's baseline.

### Dropped this run

- Auto-play cards that return to the deck, and event-triggered cards (11-27): built. Rung
  programs fire cards through `card_coils` on observed tags, and `card_stack.rs` has triggers.
- Achievement system (12-07): `achievement_constellation.rs` and `mc_achievement_ops.rs` exist.
- Owner/borrower and provider/consumer from Rust (11-27): the input lease and the data service
  carry it. Chess for combat: `PROP-LOOKAHEAD-01` (P10).

## Run 11: aw101.gemini, L6 and L7

Same slice as runs 9 and 10. Checked at HEAD `c51ebc5a`.

### P25. "Deck" and "card" each name two things

**L6.** 11-25: "we have to clarify whether we're building the job card deck, or the wizard's
combat deck." The owner's framing (11-11) made the job routine a card game, so W101's own spell
deck and Maelstrom's job deck share both words.

**Cross-check at HEAD.** Both meanings ship. Job deck: `Deck`, `DeckCatalog`, `run_deck`
(`maelstrom-fallback/src/lib.rs`) and `DeckRehearsal`. Spell deck: `DeckDefinition`,
`DeckEncoder` (`deck_encoder.rs`), `DeckProfile`, `DeckCardEntry` (`deck_profile_manager.rs`) and
`CombatDeckBuilder`. A search for "deck" returns both, and "card" splits the same way.

**L2, across games.** The spell deck is a W101 case of an equipped action set. Minecraft's is the
hotbar (`/ui/hud/hotbar` in its lexicon). `RG-UNIVERSAL-NAMES-01` asks for a universal name for a
game thing, and none exists for this one: `names.json` and `universal_name.rs` have no loadout.

**Owner correction (2026-12-12).** The split above is wrong. "We apply cards as if we were
gamify-ing reality, more or less reverse constructing tasks, items, execution chains, ideas, data
sets, everything can be made into a card system if you follow the ontology and the internal
language system." A card is the universal unit, not a word for one subsystem. A W101 spell card
and a job card are both cards; a W101 deck and a Minecraft hotbar are both decks.

**Revised form.** Keep "card" and "deck" everywhere. Each card names what it projects:
its ontology primitive (`ontology.rs`: Entity, Affordance, Resource, Predicate and the rest) and
its lexicon path, so a search filters by kind instead of by a second word. At HEAD the ontology
has seven primitives and no card, and the card types (`card_stack.rs`, `DeckCardEntry`) do not
say which primitive they project. That link is the gap.

### P26. The kernel compiles game achievement trees

**L7.** 11-30: "I want as little as possible to actually stay in the game adapters, while using
maelstrom capabilities as the basis. adapters should be exclusively game-specific". 12-02:
"distill out everything that shouldn't be in maelstrom that's game specific". The rule cuts both
ways: game facts belong in packs, not in engine crates.

**Cross-check at HEAD.** `achievement_constellation.rs` in `maelstrom-core` (a `kernel` crate)
builds its tree in `build_canonical_nodes`, outside tests. That tree holds W101 tracks
(`w101.sight.shadow_ecs_sync.t1`, `w101.aegis.idle_cleanup.t2`, `w101.domain.commons_route.t2`,
24 sub-goals) and Minecraft tracks beside the neutral ones. No `games/*/` file holds achievements.
Elsewhere in the engine crates most W101 mentions are tests or feature-gated
(`w101-builtin` in `maelstrom-platform`), so this is the clearest case, not the only one:
`data_server.rs` seeds were P20.

**L10.** Keeping trees in code makes them type-checked. A pack file loses that unless the loader
validates ids against the capability registry, which the constellation already does for
gates.

**Rung form.** Core keeps the schema, the DFS and the gate check. Each pack ships its own
`achievements.json` track list, loaded through admission like its other data.

### Dropped this run

- 11-27 "make ui-tree, hooks, injections, server reads ... the default": contradicts the rules,
  but later owner decisions settled it (server reads excluded; W101 exception of 11-10).
- 11-27 "maximum data availability the default" against bounded resources: Codex's three-tier
  recording funnel in `PROPOSED_CHANGES.md` already reconciles the two.
- 11-27 input/output grouping of crates (data and vision in, navigation and actions out): the
  data service and the lease already split it; no drift found.

## Run 12: aw101.gemini, L8, L9 and L10 (row complete)

Same slice as runs 9 to 11. Checked at HEAD `e50fde48`.

### P27. Advise the player while they play, from the same rungs

**L9.** The owner as player asked for help without handing over the game. 11-28: "i'm questing
in polaris, so if you can help, that would be great". 11-25: "I'm trying to build the craftable
fire and life school cards right now ... can you help me set those up". Both came while the
owner held the input.

**Cross-check at HEAD.** The advice exists, offline. `combat_coach.rs` in `maelstrom-w101` has
`suggest_card` and `suggest_observed_card`, but their only callers are two offline binaries,
`maelstrom-replay` and `maelstrom-combat-log`. Nothing on the live loop calls them, and the
overlay draws the spell-deck book, not advice. Codex's `PROP-COPILOT-01` is parked and still
names the removed C# files (`OperationScheduler.cs`, `OverlayHudForm.cs`); it also shares
control, with Maelstrom acting while the user steers.

**L10.** Advice in the middle of a battle is the interruption P18 warned about. It belongs on
the overlay the player can glance at, not in a prompt.

**Rung form.** No new decision code. In `Observe`, a rung program's `card_coils` render as
advice ("next: cast X") instead of dispatching, so the advice is the decision the program would
make in `Play`. Engine gap, game-neutral: an advice sink for card coils under `Observe`, drawn by
the overlay and recorded like a dispatch receipt so it can be graded against what the player did
(the comparison `PROP-SHADOW-01` already makes).

### Dropped this run

- L8, ideas that seemed to die: the locked-item whitelist (11-27) is built
  (`inventory_lock_vision.rs`, `inventory_manager.rs`); the ladder logic on the back of a card
  (11-23) is drawn by `overlay_renderer.rs`; offline minigame replay (11-22) exists for the pet
  dance (`dance_parity.rs`).
- L10, Rust ownership as an operating standard (11-26): a borrow cannot be taken back, but the
  user can always take the lease. The code models that: leases carry a generation that a takeover
  revokes (`revoke_lease_generation` in `deck_pipe_server.rs`), so the analogy has not misled it.
- L10, "no point in raking your lawn in a hurricane" (11-29, tidy proposals after the
  brainstorm): the tidy happened; Codex folded the duplicates into C1–C3 on 12-01.

## Run 13: aw101.claude, L1 and L2

Slice: 360 owner messages in the Claude chats; the analogy-bearing ones read in full (the rest
were read for runs 2 and 2b). Checked at HEAD `176b26e3`.

### P28. A minigame is a known genre; bind it to the neutral program for that genre

**L1.** The owner described W101 minigames by the games they resemble. 11-26: "it plays like a
shooter verison of flappy bird. spam the up button at intervals to fly" and "skull riders will be
like Dodge The Creeps but with the ability to protect yourself by shooting them". 11-27: "it's just
like candy crush, right? ... many have made bots for it".

**L2, the other way round.** If a minigame is a genre, the solver belongs to the genre, and each
game's pack only fills in its screen, inputs and timings. That is the skeleton rule applied to
play mechanics.

**Cross-check at HEAD.** The pattern already works once. `programs/evade_lane.json` is a neutral
rung program, and `games/dodge` binds to it through its lexicon and build specs. W101 does not
use it: no W101 pack file names `evade_lane`, and its minigames live in bespoke code
(`pet_dance.rs` in `maelstrom-fallback`; `minigame_domain.rs`, which its own header calls an
unsourced draft that nothing outside its tests calls). There is no neutral program for an
interval-tap flyer or a match-3 board.

**L10.** A resemblance is not an identity: Skull Riders adds shooting, so it is `evade_lane` plus
a fire rung, not `evade_lane` alone. The binding should be tested per minigame in replay before
it is trusted.

**Rung form.** Each genre is a neutral program (`evade_lane`, plus new `interval_flap` and
`match_grid`). The W101 pack binds each minigame to one or more of them with fill-ins; nothing
W101-specific is coded. Engine gaps: the two new genre programs, and any instruction they need
that the ladder lacks (a grid-match search).

### Dropped this run

- "How does our Dealer handle recovery? You can't stop the game every time there's a hiccup"
  (11-23): `RG-WAIT-01` and `PROP-SESSION-KEEPALIVE-01` (P13).
- "an intent derived targetting system, like you'd see with FPS players" (12-10): the goal names
  and universal targets of P14 carry it.
- "minecraft just maps differently" (12-12): the skeleton's soft paths already let each pack
  mount its own map shape.

## Run 14: aw101.claude, L6 and L7

Same slice as run 13; messages naming, renaming or contrasting terms read in full. Checked at
HEAD `8a2322b3`. No survivors.

### Dropped this run

- Maelstrom and Marionette (12-08, 12-11): two names, one split, defined once in `PRODUCT.md`
  (Surface plane and Process plane) and used that way in code (`marionette_process`); no drift.
- "you called it expensive, but it's processing on local hardware, so it's only taking time"
  (11-21): one mention, about an agent's habit, with no code or rule that prices local work.
- "isn't Maelstrom supposed to be doing the working" (12-08): `RG-MAINLOOP-01`.
- "Dealer" for the job runner (11-23) beside "scheduler" and "deck host": the same component
  under a metaphor, used once; no second implementation behind it.

## Run 15: aw101.claude, L9 and L10

Same slice. Checked at HEAD `cafff2f9`.

### P29. The owner teaches by example; agents build the example

**L9, owner as teacher.** 11-24 (Gemini chat): "I was trying to give examples, please, try to
make something vague enough yet bounded, that we can give you creative freedom". The owner's
messages give one instance and mean the class: Flappy Bird for a genre (P28), the Bazaar for an
auction service, a potion below a health percentage for a recovery rule, a gas/ice/plasma state
for an attribute axis (12-13).

**L10, on agents.** The failure is literal transcription. At HEAD the Bazaar example became four
names in the W101 pack (`RG-UNIVERSAL-NAMES-C1`), and on 12-12 I turned the owner's "job card
deck or combat deck?" question into a proposal to split the word, which the owner corrected
the same day (`RG-CARD-ONTOLOGY-01`).

**Cross-check.** `RG-UNIVERSAL-NAMES-01` fixes names after the fact; nothing asks the agent to
name the class before building. Not a runtime decision.

### Dropped this run

- Studio 5000 ladder logic (L10): a PLC scans fresh inputs every cycle, a game reading can be
  stale. Covered by `PROP-HELD-READING-01` (P7), which refuses stale tags.
- Genetics and Hox for cards (12-13, L10): the known failure is biological names in code,
  covered by `RG-NAMING-01` and noted in `PROP-CARD-GENOME-01`.

## Run 16: aw101.codex, L1 and L2

Slice: 1,228 Codex owner messages; the 45 short ones carrying an analogy read in full. Checked
at HEAD `e791dce8`. No new survivors; one refinement.

**Refinement to P23.** 11-13: "similar to how an MoE activates ... It only actively reads what's
looking to be consumed for live play, for learning it looks at everything". This is the demand
side of P23: a tag no rung or subscriber consumes needs no live sampling, while a learning
session samples all. Added to `PROP-QUIET-MONITOR-01` as its second trigger.

### Dropped this run

- OBD2 freeze frame and PLC scan snapshot (11-12): built. `FlightRecorderBuffer` in
  `maelstrom_vm.rs` keeps a ring of frames, and `platform_runner.rs` dumps it on sensor
  disagreement, innovation outliers, unreadable vitals and the deadman watchdog.
- Rolling diff "show only what this image didn't show" (11-22): delta vision, settled.
- Loading screen as a pause (11-09), on-screen countdown (11-12), a fail-safe (11-11): AGENTS.md
  NORMAL mode and the pre-resume countdown.
- Cheat Engine, iCue and an IDE with games as workspaces (11-10), a video editor for routines
  (11-12): the Studio and workspace model carry these.

## Run 17: aw101.codex, L8

Slice: the short Codex owner messages that float an idea ("what if", "can we", "I wonder"), read
in full. Checked at HEAD `5e1b99a0`. No survivors.

### Dropped this run

- Read the quest locations and reuse the quest arrow (11-20): `quest_arrow_detector.rs` in
  `maelstrom-reflex`, registered.
- Toggle the map with N and retry before giving up (11-20): `RG-WAIT-01`, and map toggling is
  referenced in `loop_timing.rs` and `universal_name.rs`.
- A short mode that stops at a goal (11-21): `goal_count_exit.json`.
- School-aware snack suggestions (11-10): `pet_pavilion_orchestrator.rs`.
- Maelstrom emitting a fleet of per-game bots (11-04), and registering as an input device
  (11-09): single mentions, outside the one-input-owner boundary as stated.

**Saturation.** Runs 16 and 17 added no survivor, which meets the owner's stop rule, so the
recurring pass ends here. Not read: the aw101.codex L9 and L10 cells, and every Aaroneous and
devtools cell except the run-1 keyword sample. A later pass can start from those.

## Register queue

Moved to [Repository Guidance and Suggestions](../REPOSITORY_GUIDANCE_AND_SUGGESTIONS.md):
P2 as `PROP-LEASE-SUCCESSION-01`, P3 as `PROP-DEFERRED-INVESTIGATION-01`, and P1 as `RG-NAMING-01`
(pending the owner's call).
Run 2: P7 as `PROP-HELD-READING-01`, P8 as `PROP-SCREEN-PRIOR-01`, P9 as `PROP-CHAIN-BLEND-01`,
P10 as `PROP-LOOKAHEAD-01`, P11 as `PROP-READ-THE-MANUAL-01`, P12 as `PROP-TEST-EDIT-01` and `RG-MAINLOOP-01`.
Run 5: P15 as `PROP-BUILD-ADMIT-RUNG-01`, P16 as `PROP-CONTEXT-PROMOTION-01`.
Run 6: P17 as `RG-CLAIM-AT-HEAD-01`.
Run 7: P18 as `PROP-OWNER-ASK-01`.
Run 8: P19 as `PROP-LOCATE-NOT-CHAIN-01`, P20 as `PROP-ONE-MEMORY-TRUST-01`.
Run 9: P21 as `RG-RULE-SOURCE-01`, P22 as `RG-SCRIPT-RATCHET-01` and a section D row.
Run 10: P23 as `PROP-QUIET-MONITOR-01`, P24 as `RG-FREEZE-BEFORE-RETIRE-01`.
Run 11: P25 as `RG-CARD-ONTOLOGY-01`, P26 as `PROP-PACK-ACHIEVEMENTS-01`.
Run 12: P27 as `PROP-OBSERVE-ADVICE-01`.
Run 13: P28 as `PROP-GENRE-PROGRAMS-01`.
Run 15: P29 as `RG-EXAMPLE-IS-A-CLASS-01`.

## Next runs

Remaining cells: L1–L10 over each corpus in full (run 1 used keyword sampling for L1 and L5),
with the Gemini corpora last because most of their lines are loop prompts.
