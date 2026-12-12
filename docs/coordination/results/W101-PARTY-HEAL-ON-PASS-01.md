# Party healing when the Rust coach would pass

In the recorded raid hand, Luke was at 5,034/5,034 HP and his teammate was at 3,749/4,887. The Rust coach previously found no play it preferred to passing. It now recommends Satyr instance `5309800` for ally `19984723391169603` on frames 550 and 610. If the base heal resolves, the teammate gains 860 HP and reaches 4,609. These are two views of the same hand. The recording establishes neither a heal nor its outcome.

## Decision rule

The existing party review verifies the hand, castability, duel, local wizard and health globe. Both the caster and the prospective recipient must also match visible participant controls by owner ID. The adapter supplies only instant, single-friendly healing effects. The Rust evaluator uses the same health, enemy pressure, pip-cost and overheal scoring that it uses for Luke. It considers the ally only when its preferred action is an ordinary pass and the heal scores higher. A forced pass, downed ally, unknown HP maximum or active prohibition on healing cannot produce this advice. The result identifies a spell instance and an ally by ID. It carries no input authority.

| Offline comparison | Result |
| --- | --- |
| Original Night Orb hand | Both wizards were full. Wild Blade on Luke remained the preferred play. |
| Raid, with 20 HP missing from Luke | Satyr on the injured teammate. |
| Raid, with 500 HP missing from Luke | Satyr on Luke. The coach already preferred this cast before it considered any ally. |
| Raid, with a one-HP teammate, or reversed participant ordering | Both frames preserved the teammate's target ID when filling a pass. |
| Missing or contradictory teammate identity, grayed Satyr, or all enemies defeated | No ally suggestion. |

The health and roster changes are synthetic edits to saved observations. Night Orb also exposes a limitation: when its teammate is reduced to 1 HP and Luke remains full, the coach still chooses Wild Blade. Comparing an ally rescue with an already selected cast is a separate policy decision. Checking a live ally target and reconciling a cast with its outcome remain open.

## Reproduction

Run `maelstrom-combat-log --review-party-hand <read> <binding> <globe>` against the three recorded triplets identified in [the forecast report](W101-PARTY-FRIENDLY-HEAL-01.md). The 36-case identity and availability replay changed eight decisions. The 48-case health replay changed ten decisions. The two sets share original inputs and use the same two encounters. Every change was from waiting to Satyr on the same teammate. All prior card selections and all 36 per-recipient base projections were preserved. Inputs, hashes and per-case results are under `.local/party-heal-on-pass-20261128`. The earlier comparison files are `.local/party-friendly-heal-20261128/after.json` and `.local/party-healing-rehearsal-20261128/after.json`.

The focused test command was `cargo test --locked --offline --release -j 1 -p maelstrom-w101 --test combat_turn_evaluator_tests --test combat_coach_tests -p maelstrom-fallback --bin maelstrom-combat-log`. The 71 tests cover the coach, evaluator and hand adapter, including a stunned caster, forbidden healing, two ally candidates, missing identity, and preservation of self-healing.
