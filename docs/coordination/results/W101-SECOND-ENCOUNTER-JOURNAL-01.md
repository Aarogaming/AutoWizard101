# Quest credit across consecutive battles

A quest can change between two fights. The first readable copy of the new objective can arrive with the second fight's planning hand. Previously the conductor admitted that hand and retained the *first* fight's objective. Two offline regressions showed the consequence for Detolli's uncounted Scorched Earth Charm objective. An unchanged journal after victory caused a second engagement request. A missing journal ended the routine early.

The conductor now remembers a newer recognized objective when it hands a subsequent encounter to Battle. A planning observation older than the most recently tracked journal waits for a fresh reading. Missing text, a lower count or a changed total preserves the previous count while allowing an otherwise fresh hand through. The existing post-battle credit check then handles the repeat or missing journal and resumes on the next observed objective.

## Scheduler and recording checks

The portable scheduler test combines the recorded Twoface hand from `ProjectMaelstrom/ProjectMaelstrom.Tests/TestData/Combat/twoface-utility-hand.json` with archived Firebrand Orb and Detolli objective text. The two encounters, the first pre-hand animation, the victory receipts and the final Talk To objective are staged. The regular data hub, Rust progression evaluator and scheduler run against an inert target. Both post-victory variants waited through the animation, requested Battle once, waited for journal evidence and then requested navigation to Penny. Five of the nine regression cases failed before the repair. All nine passed afterward, with 61 focused native checks passing in total.

The local recording rehearsal read 623 complete combat-context trees in acquisition order from the eleven observation files in `F:/Modlists/AutoWizard101/.local/twoface-mentor-20261126-210633/session/backend/operations`. The harness supplied the saved visibility fields to the data hub and paired each frame with Detolli's saved journal. It stipulated an active second encounter because these trees do not identify its duel or phase. Each row was also delivered behind a newer journal to exercise out-of-order delivery.

| Recorded UI evidence | Frames | Current observations handed to Battle | Delayed observations handed to Battle |
| --- | ---: | ---: | ---: |
| Hand and planning panel visible | 177 | 177 | 0 |
| Planning panel visible, hand hidden | 2 | 2 | 0 |
| Neither panel visible | 444 | 0 | 0 |

An admitted planning panel permits Battle to start observing. Spell and target selection still require the Battle card's own evidence. The 623 frames are samples from one recording, not independent duels. The read-only Combat Review card separately reproduced the previous Night Orb recommendation (Wild Blade on self) and raid recommendation (Satyr on an ally) byte for byte. Neither rehearsal involved the desktop or a live cast.

## Reproduction

- `dotnet test ProjectMaelstrom/ProjectMaelstrom.Tests/ProjectMaelstrom.Tests.csproj -c Release --no-restore -m:1 -p:UseSharedCompilation=false -warnaserror --filter FullyQualifiedName~W101SecondEncounterJournalTests` runs the nine portable cases.
- Local comparison files, including the original five failures, are under `.local/second-encounter-journal-20261128/`. Run `python .local/second-encounter-journal-20261128/trace.py` and then `pwsh -NoProfile -File .local/second-encounter-journal-20261128/replay.ps1` to regenerate the 1,246 decisions. `trace.json` retains each source's SHA-256, line and observation time.
- The scoped .NET whitespace and analyzer checks passed. The recorded UI exercise used the two visibility flags directly from the source rows. General teaching-state import still omits them from `W101RecordedFacts.Read`.
