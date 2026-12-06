# Named dungeon entry and Battle handoff

The Twoface visit reads the entrance name and expected interior from
`games/w101/cards/twofaces-lair.json`. It checks the stable prompt immediately
before the single interaction. A loading transition or a released key keeps
the visit observing. A fresh pose in the named interior permits the existing
corridor approach. A visible battle ring alone leaves movement released.

Both the dungeon visit and the street encounter now call
`W101BattleRescue.Encounter.PrepareBattle` under the existing scheduler owner.
The resulting Battle operation must keep the same duel and wizard, including
across later hands and recovery reads.

## Saved Bastion observations

The checked-in fixture contains selected fields from six original UI receipts.
Each entry identifies its source under `.local/twofaces-visit-01` and the SHA-256
of the original file. The adjacent Mini Game Sigil is a separate recorded visit.

| Replay observation | Result |
| --- | --- |
| Twoface's Lair prompt | The Twoface card accepts the complete title. |
| Mini Game Sigil prompt | The Twoface card rejects it. Selecting the adjacent title in the matcher reverses the result. |
| Loading after entrance interaction | No admission to Battle. |
| Registry-owned pose in `Khrysalis/Interiors/KR_Z00_TwoFaced` | Interior confirmed. Battle waits. |
| Opening hand, duel `2466283745943483172` | Luke is the only player. This read has no pose, and the previous pose key differs from the digest of his combat owner ID. The two reads cannot establish the binding. |
| Paired interior and planning read from round 6 of that duel | The same observation contains the local actor, exact interior, complete solo roster, visible hand, and the requested combat owner `1688849862594384`. Battle acquires that encounter. |

The saved archive contained seven such paired observations from three duel IDs
on build `818dbe66`. The combined-read path binds only the current encounter.
It does not publish a permanent character-key alias. The Battle replay supplied
the recorded planning phase, owner, duel and round with no clickable geometry.
The real Battle operation accepted the encounter and recorded zero dispatches.
A spell cast, victory and return to Idle remain outside this test.

## Rust and verification

The farming loop accepts an exact prompt title and one scoped observation per
tick. The exterior, local wizard and arrival must match before an entry pulse.
A repeated title during the wait produces no second pulse. The interior and
owned duel must match before the normal combat step. Legacy unnamed dungeon
configurations wait for evidence. The standalone Rust runner currently provides
visual observations for street patrols. The native Twoface visit supplies the
verified live observations for this route.

The scoped Release run passed 90 checks, including the recorded handoff through
the scheduler. The full shared test project had unrelated compile errors in the
Diego and quest-travel test files. They were excluded only in the isolated test
output. Formatting and analyzer verification passed for the six changed C# files.
The shared checkout and the isolated Rust library suites each passed 323 tests. Rust formatting passed.
Clippy also reported pre-existing equal-operand subtraction in the housing
planner. The shared project board reported five unrelated overlapping claims.
The commit check also ran the full Rust and native suites and the board check
against a clean snapshot of these changes. All three passed.
The replay receipt is in `.local/named-dungeon-entry/replay.trx`.
