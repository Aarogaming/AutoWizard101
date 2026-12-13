# Passive combat teaching sample

Collected on November 19, 2026 (America/New_York) while the owner played Wizard101. The source build ran the existing selected-window sampler and optional combat UI observer on the same window, PID and process creation time. The client image pin begins `818dbe66`. Maelstrom sent zero game inputs and kept game focus and settings as found.

## What the samples show

| Pass | Window evidence | Backend evidence |
| --- | --- | --- |
| Initial | The 1 fps sampler saved zero frames. Six reads were rejected and the maximum observed frame age was about 1,032 ms. | 21 UI trees with no tree failures. Three trees showed a hand and returned three card candidates each. One further tree showed planning controls without a visible hand. The supervised stop returned exit 3 and confirmed hook restoration and cleanup. |
| Paired | The 3 fps limit produced 28 accepted stills at 2544×1372 in 14.2 seconds, then reached the PNG storage limit. Sampled frames show a cinematic or effect animation with the hand offscreen. Its exact game phase is unknown. | Completed with exit 0, 23 UI trees, no failures, and verified hook restoration and cleanup. All 23 trees reported the hand and planning controls hidden. The visible sample and backend overlapped, with approximate timing only. |
| Hand trigger | The sampler stayed off while waiting for a fresh visible-hand report. | Completed with exit 0, 32 trees, no failures, and verified hook restoration and cleanup. The hand was never visible in that bounded window. |

The first pass returned the internal card names **Furnace**, **Sharpened Blade** and **Wild Blade**. Gray candidates changed across the three hand observations. Checked candidates were false and selected-card identity stayed unknown. The first pass supplied no usable image, so the names and gray-state changes have no independent visual confirmation from this sample. The participant reader accepted zero candidates and recorded 16 participant type mismatches. Six card bindings also reported type mismatches, alongside the accepted candidates. No slot, selected card, pips, combatant health or duel result was independently established.

The front end and backend together show why a hidden hand cannot prove that combat ended or establish a duel phase. A future positive comparison should cover one visible hand and its transition out of selection, with an independent image for the shown names and status. Participant validation remains separate from hand validation. These observations confer no control authority.

## Reproduction and local evidence

The observer used the existing `--cli ui-tree-watch` command with the exact selected identity, both client/UI observation opt-ins and `--include-combat-context`. The three requested observation budgets were 26, 23 and 32 seconds. The sampler used `--sample-window-stills` with the verified handle, workspace `wizard101` and limits of 26 seconds at 1 fps, 24 seconds at 3 fps and a proposed 8 seconds at 3 fps for the unused trigger. No model, audio, input recorder or second client observer was started.

The private evidence is under `.local/combat-teacher-6b1d5f5b/`. Receipts are `combat-ui.json`, `paired/combat-ui.json` and `hand-trigger/combat-ui.json`. Their respective operation directories retain the results and JSONL samples. The saved frames and `combat-review-contact.jpg` remain local. The latest observer exited cleanly and the bounded sampling work ended.

## November 21 dungeon capture and participant diagnostics

The approved window-only capture ran while the owner played. The still sample
saved 34 frames over 23 seconds and showed an attack, victory, quest dialogue
and a return to movement. No selected card or potion use was verified. Two
subsequent one-minute video clips saved 3,462 and 2,708 decoded frames, with
zero encoder-queue rejections, and remain unsorted. Both ended at the planned
capture limit with exit code 0. The local
`.local/dungeon-capture-63f565188d094309b42e38004dc4b2fe/`
directory retains the videos, source timestamps and exact command and exit
sidecars. No backend observer, game input or focus change accompanied these
clips.

The older Mutation Chamber trace counted 33 participant type mismatches and
zero accepted combatants. Updated offline diagnostics distinguish the
`CombatantDataControl`, `CombatParticipant` and `PipCount` rejection stages
without broadening the accepted types. The full native suite passed 3,764
tests. The focused Python combat and UI-tree suites passed 16 and 83 tests.
No fresh combat participant layout, target mapping or autonomous spell cast
was verified.
