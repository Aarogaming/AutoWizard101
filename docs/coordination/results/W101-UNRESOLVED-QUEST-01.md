# Firebrand Orb and unresolved quest interactions

Luke's archived journal reads **Rescue Firebrand Orb in Dragonsage Hall**. Three stable observations contain that text. Each shows dialogue closed and has no named interaction prompt. The recording identifies the target and area. It leaves the rescue mechanism unknown.

Previously, the progression card asked navigation to seek an NPC whose name was the entire objective, and substituted the current area for the destination. The Wizard101 adapter now publishes the Rescue verb, Firebrand Orb and Dragonsage Hall as separate facts. The Rust supervisor proposes `AwaitQuestEvidence`. The conductor polls through its existing scheduler and keeps the objective pending across missing journal reads. A fresh, supported objective for the same client can resume the quest. A separately observed battle can still select combat. If the observation budget expires, the receipt identifies the outstanding evidence.

## Offline verification

| Evidence | Result |
| --- | --- |
| Two saved journal streams, 44 observations | All three rescue decisions changed from NPC interaction to observation. The three Detolli decisions and 38 empty observations retained their earlier results. |
| Inert scheduler with a rescue, an empty frame, a different client, and an older journal | Zero child actions. The receipt ended with `awaiting-quest-interaction-evidence`. |
| Same sequence with a newer supported journal at the end | The scheduler sent exactly one mock step for the newly named NPC. |
| Rust combat precedence and a rescue naming a known map anchor | Active combat selected the Battle action. A known anchor alone did not produce a rescue route. |

The recorded positives are lines 8, 13 and 18 of `9e120bf9e6b548df935930323d39d638/ui-observations.jsonl` in the main checkout's `.local/luke-quest-team-84a066b2c9874ead9a56b979a423b60a/data/operations`. File SHA-256 is `f89e58506864818ba7b5e6b70cafa3e7df1137c8ea6ec4adc52d902012adf8bc`. Replay projections and Rust decisions from both builds are under `.local/firebrand-replay-20261128`. The progression comparison used neutral vitals. Routing, combat precedence and resumption were tested with fixtures. No game client or desktop was used.

Qualifying an executable rescue requires a recording that ties the named target to the interaction or fight that advances the journal. Switching to another tracked quest can resume planning but cannot establish that Firebrand Orb was rescued.
