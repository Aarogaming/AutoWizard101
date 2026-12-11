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
own subagents were removed first, leaving 322 of the owner's own messages. Each survivor below was
checked by a second lens and against the code at `ab66589a`.

### P7. Hold the last good value with a timer, between "fresh" and "unknown" (L3 found, L7 checked)

The owner asked five times, in different words, for Maelstrom to ride out short interruptions
instead of stopping: "the goal is persistence" (2026-11-22), recovery "even if I step in"
(11-26), "why a 2 minute delay?" (12-08), "idk why you're treating it so finicky now" (12-09).
On vitals specifically: "If it was full 3 seconds ago and the character hasn't noticeably taken
damage ... track it over time and use deduction" (12-03). Five days later the owner also asked
that a reading go stale when its reference is too old (12-08).

These two asks look like a contradiction, and they fit together as a Studio 5000 I/O module's
comm-loss setting. The module holds its last state until the connection timeout, then goes to its
fault value. The code has the second half only: `SensorFactValue` in `adapter_sensors.rs` is
`Ratio | Text | Matched | Unknown`, and a stale reference becomes `Unknown("stale-reference:…")`
at once. There is no held state, so one dropped frame of HP reads makes vitals unread, and
unread vitals forbid combat.

Proposed: a `Held { value, age_ms, contrary_evidence }` reading, valid for a per-fact hold window
(seconds for HP, longer for slow facts), that becomes `Unknown` when the window runs out or any
contrary evidence appears (a damage flash, a fresh read that disagrees). Rules may treat `Held`
as known for avoiding combat and continuing a route, never for starting combat. Test: a 1 s gap
in HP reads with no damage cues keeps the fact `Held`, so the route continues. A damage flash
during the gap, or a 6 s gap, gives `Unknown`.

### P8. Screen recognition needs memory of how it got there (L4 found, L10 checked)

The angriest message in the corpus (2026-11-26) is about a misread screen: "there's no way we're
so insensitive that a button theme is going to make us think a whole game was going on. it
retried doodle doug even after i closed the menu". The high-score screen broke runs twice more
the same week. `ternary_hdc.rs` `classify_screen` is memoryless: it matches the nearest prototype
above one cosine threshold. `engine_profiler.rs` records screen-to-screen transitions, but
classification does not consult them.

SFC is the analogy. A step becomes active only through a transition from the step before it, so
"in game" cannot follow "menu closed" without passing "play pressed". The L10 check found a
tension with `PROP-SCREEN-REENTRY-01`, which needs exactly that kind of jump when Maelstrom starts
mid-screen. The fix is asymmetric evidence. Entering a screen along a recorded transition needs
the normal threshold. Entering it any other way (re-entry, or a jump the graph has never seen)
needs a higher threshold and a second, independent cue (text, a UI-tree node). Test: replaying
the Doodle Doug close-menu frames never classifies "in game". Starting cold on the high-score
screen still re-enters once text and the prototype agree.

### P9. Chain links should blend, like a robot's zone points (L1 found, L2 checked)

Four times the owner objected to dead time between actions: fixed timers where "it should be
making event/perceived triggers" (11-23), "it would start as soon as it gained focus if you just
waited a second" (11-25), the 2-minute delay (12-08), and "so much delay, plus the Maelstrom
banner between individual actions. actions should be bundled together as a chain, they don't end,
they ever so slightly overlap" (12-10). Industrial robot languages already have this: a move ends
at a `fine` point (stop, then continue) or in a zone (the next move starts blending in while the
current one is within a radius of its target). Today every card in `card_stack.rs` ends at a
`fine` point. No card, deck or rung carries a blend or overlap field.

Proposed: each card's completion condition gets an optional zone. The next card may start when
the current one is inside its zone, for example "within 0.5 blocks" or "swing animation 80%
done", and the next card's preconditions already hold. The single input owner still serialises
the actual key events. Test: walk-then-swing with a zone starts the swing before the walk card
reports done, with no gap in held keys. The same chain with `fine` reproduces today's behaviour.

### P10. One lookahead service, asked for in four games (L3 found, L6 checked)

The same need came up in four games under four names. Combat: "6 cards, and a game plan with at
least 5 moves of foresight, within 30 seconds" (11-22). Doodle Doug: "you can calculate what route
the enemy will take" (11-26). Sorcery Stones: chains, "go from reacting in panic ... to being able
to predict" (11-27). Everything: the "prediction matrix" (12-11). The L6 check found no shared
code under any of the names. `gamer_cognition.rs` "lookahead" is aim lead in milliseconds,
`card_stack.rs` `max_depth` is stack nesting, and each minigame bridge reacts frame by frame.

Proposed: one game-neutral bounded search (state, legal moves, a transition model from the pack,
a scoring rung, a depth and a time budget) whose guesses are written to the prediction ledger
before the outcome arrives. Each game supplies only data: moves, a transition model, a score. This
is the "current and future" half the owner said was missing (12-11), and it gives the prediction
ledger a producer. Test: on recorded Sorcery Stones boards, depth-2 search finds a two-step chain
that greedy play misses, and both predictions are graded in the ledger.

### P11. Read the manual before learning by trial (L4 found, L8 checked)

"the instruction screen for each of them said as much already ...." and "did you try reading the
instructions?" (both 2026-11-26), "review online gameplay of it for reference of controls" and
"can you import demos from youtube videos?" (same day). Each W101 minigame opens on a help page,
and nothing in `crates/` or `games/` reads it. Proposed: minigame onboarding OCRs the help page
and records each control and rule as a `Provisional` pack fact with the frame as evidence, before
any trial input. Calibrate then confirms or rejects them. This keeps to the rule against invented
game facts, because the source is the game's own text. Test: the onboarding record for a minigame
lists its help-page controls as Provisional facts that cite the frame hash.

### P12. "Use the main loop" was said seven times; the fix is lower friction, not another reminder (L3 found, L9 checked)

2026-11-23 cards "rather than each task having to be its own mini-program"; 11-26 "you're making
new programs running individual routines, rather than using the actual Maelstrom system"; 11-27
"less of their own programs"; 12-09 "rather than just working around maelstrom"; 12-10 "you went
ad-hoc on me", "use the existing main loop for EVERYTHING", "you need to have the program do the
chasing". Agents kept writing scripts because, mid-session, a script was the quickest way to try
something live. The L9 check found the owner in the teacher role each time, wanting the system to
learn from the trial. A script teaches it nothing.

The Studio 5000 parallel is the test edit. You try a rung change inside the running controller,
then accept or cancel it. You don't write a second program. Maelstrom has pieces of this: the
`run-card` verb runs one card once, the Calibrate tier grades trials, and `verify-glassbox` blocks
new examples that drive input. Missing is "swap this rung or card fill-in into the running loop
for N ticks, keep receipts, then accept or cancel". With that, the main loop is also the easiest
place to try things. Recorded as guidance `RG-MAINLOOP-01` and proposal `PROP-TEST-EDIT-01`.

## Register queue

Moved to [Repository Guidance and Suggestions](../REPOSITORY_GUIDANCE_AND_SUGGESTIONS.md):
P2 as `PROP-LEASE-SUCCESSION-01`, P3 as `PROP-DEFERRED-INVESTIGATION-01`, and P1 as `RG-NAMING-01`
(pending the owner's call).
Run 2: P7 as `PROP-HELD-READING-01`, P8 as `PROP-SCREEN-PRIOR-01`, P9 as `PROP-CHAIN-BLEND-01`,
P10 as `PROP-LOOKAHEAD-01`, P11 as `PROP-READ-THE-MANUAL-01`, P12 as `PROP-TEST-EDIT-01` and `RG-MAINLOOP-01`.

## Next runs

Remaining cells: L1–L10 over each corpus in full (run 1 used keyword sampling for L1 and L5),
with the Gemini corpora last because most of their lines are loop prompts.
