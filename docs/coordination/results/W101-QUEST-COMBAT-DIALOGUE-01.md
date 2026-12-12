# Quest dialogue during a battle

The progression evaluator now gives an active duel to Battle when an ordinary dialogue panel is also visible. A named tutorial step can still guide its own combat tutorial. Once the encounter ends, a newly observed dialogue panel can advance before the journal changes. Advancing dialogue does not itself grant quest credit.

The conductor and the existing dialogue worker check the same target, transition epoch, timestamp and combat evidence. Each Space press needs a newer positive observation than the last accepted press. A visible planning hand, a new fight, a closed panel or a lost reading sends control back to the scheduler. Dungeon dialogue uses the same check.

## Offline evidence

The six saved journal rows are three repeated observations each of Detolli's defeat-and-collect objective and the Firebrand Orb rescue. The three saved planning hands are Night Orb frame 1589 and raid frames 550 and 610. Neither quest recording showed dialogue open in its four captured UI trees. The replay combined the observations and supplied the overlap, low health and exit as simulated conditions.

| Rehearsal | Before | After |
| --- | ---: | ---: |
| Planning hand alone chooses Battle | 18/18 | 18/18 |
| Hand with dialogue chooses Battle | 0/18 | 18/18 |
| Hand with dialogue and 12% health chooses Battle | 0/18 | 18/18 |
| Exit with dialogue chooses dialogue | 18/18 | 18/18 |

The native scheduler tests exercised the Rust evaluator and the ordinary dialogue dispatcher with a fake key recipient. They withheld input for a pre-exit frame and another target's dialogue. With one fresh prompt they sent one simulated Space and ignored its repeated frame. When another fight appeared before the first press they sent zero, returned to Battle, and then selected the next journal target. Battle completion in those two tests was supplied by the fixture.

The read-only Combat Review card independently replayed all three original hands. It recommended Wild Blade on Luke in Night Orb and Satyr on the same ally in both raid samples. Each receipt completed with game writes disabled. Live quest turn-in and casting remain unverified.

## Reproduction

- `cargo test --locked --offline --release -j 1 -p maelstrom-w101 --lib progression_supervisor` passed six cases, including the named tutorial exception.
- `dotnet test ProjectMaelstrom/ProjectMaelstrom.Tests/ProjectMaelstrom.Tests.csproj -c Release --no-restore -m:1 -p:UseSharedCompilation=false -warnaserror --filter "FullyQualifiedName~W101CombatDialogueHandoffTests|FullyQualifiedName~W101RescueObjectiveTests|FullyQualifiedName~W101BattleCycleJournalTests|FullyQualifiedName~W101DataServiceExecutionIntegrationTests|FullyQualifiedName~W101FullDispatcherDungeonReplayTests|FullyQualifiedName~W101DefeatCollectJournalTests"` passed 51 cases. The two scheduler cases and 15 dialogue cases are portable and use no external recordings.
- On the recording workstation, `python .local/quest-combat-dialogue-20261128/replay.py after` replays the matrix through the compiled Rust library. The same directory holds the library hashes, baseline and revised decisions, `verified-handoff.trx`, and the three Combat Review receipts. The comparison uses 72 decisions across three recorded hands.
- Scoped .NET whitespace and analyzer checks passed. The Rust file retained the two existing rustfmt differences in the adjacent counted-battle test. Crate-wide Clippy still fails on two equal-operand subtractions in `castle_housing_and_plot_engine.rs` at lines 430 and 431.
