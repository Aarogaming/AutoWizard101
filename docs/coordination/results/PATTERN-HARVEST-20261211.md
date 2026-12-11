# Pattern harvest across agent chats — running record

**Status** — Offline. Run 1 of a recurring pass. Each run adds patterns that survived a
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

## Register queue

Proposal-worthy items waiting for the register (another agent's register edit is uncommitted):
P2 as `PROP-LEASE-SUCCESSION-01`, P3 as `PROP-DEFERRED-INVESTIGATION-01`, and P1 as a naming rule
for the GlassBox standard pending the owner's call.

## Next runs

Remaining cells: L1–L10 over each corpus in full (run 1 used keyword sampling for L1 and L5),
with the Gemini corpora last because most of their lines are loop prompts.
