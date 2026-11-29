# Quest recovery belongs to the active wizard

Two wizards with the same display name could share a cached potion count. A journal observation without a character ID between the two could also carry the former wizard's active duel forward. Four offline regressions reproduced the problem across character ID, profile, session generation and client changes.

The data service now remembers the last identified wizard across sparse observations. A confirmed change invalidates cached health, mana, usable bottle count and inherited combat evidence. Those three resources become independently unknown until observed for the new owner. Late facts and older grounding samples cannot restore the former state. The W101 progression adapter forwards a wizard subject when its existing identity checks qualify one. Deck and gear ownership are handled separately.

The Rust quest planner can keep handling a current duel while recovery readings are pending. Outside combat, it waits for the new wizard's health and mana. When those are adequate, it can keep questing before stock is known. When recovery is needed, it waits to distinguish zero usable potions from an unread belt. The scheduler polls this decision without invoking a game action. Until vitals are observed, the destination card also reports that travel readiness is unconfirmed.

## Offline results

| Check | Outcome |
| --- | --- |
| Detolli journal paired with raid and Night Orb planning evidence | 176/176 expected decisions across 16 staged sequences. There were 88 waits, 48 battle decisions, 32 quest engagements, four proposed potion uses and four proposed refills. |
| Twoface hand through the ordinary operation scheduler | Three observations requested more evidence. The scheduler handed the visible planning hand to Battle and later proposed a refill at 1% health with 0.75 charge. Child actions were simulated. |
| Rust party coach through the scheduled Combat Review card | The raid proposed Fire wand instance 5309818 on its original enemy. Night Orb proposed Wild Blade on Luke. Both reports matched their archived results, including the proposed targets. |
| Single-wizard holdout from the preceding recovery work | All 224 previous result rows were identical. |

Only the journal, the planning hand and the original party health observations came from recordings. The second Luke, switches, delayed delivery and depleted resources were staged. These results cover the read-and-decide path. They do not establish a live character switch, a cast, a heal or a refill. A same-client wizard change for which no identity source supplies a distinguishing observation is still undetectable. Qualification of additional client builds remains separate.

## Reproduction

The regression suites are `W101ProgressionVitalsTests`, `W101WizardFactsTests` and the Rust `progression_supervisor` tests. The seven focused Rust tests and 69 focused native tests passed. Run `cargo test -p maelstrom-w101 --lib --offline progression_supervisor`, then build the release FFI before running `dotnet test ProjectMaelstrom/ProjectMaelstrom.Tests/ProjectMaelstrom.Tests.csproj -c Release --filter FullyQualifiedName~W101ProgressionVitalsTests`.

On the evidence machine, `pwsh -NoProfile -File .local/quest-owner-20261128/replay.ps1` reproduces the 176 decisions and `python .local/quest-owner-20261128/review_party.py` verifies the two full coach reports and their input hashes. Source files include the Detolli journal in operation `5ea977c833294b06806d261f0d07b11a` at line 8, `raid-1-read.json`, `orb-r1-1589-read.json` and the tracked `twoface-utility-hand.json` fixture. Test receipts and comparison results are under `.local/quest-owner-20261128/`.
