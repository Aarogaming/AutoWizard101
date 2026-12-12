# Reading the combat selection prompt

The saved fights had a visible hand while the client left some checked-card fields unknown. The turn planner could see the spells and still had no evidence that it was time to choose one. The hand reader now distinguishes the ordinary selection instruction, the enchant target instruction, and the combatant target instruction. It can recognize two words even when a hovering card obscures the mouse icons.

The screen observation carries its source time, wizard owner, duel and round. The maximum difference between the frame and the combat observation is 150 ms. A checked or selected card vetoes a new choice. Enchant, combatant-target and unreadable instructions do not authorize a new choice. The original backend values are preserved.

## Recorded outcomes

| Saved encounter | Paired observations | Ordinary select | Enchant target | Combatant target | Unknown | Rust proposals before and after | Rounds with proposals |
| --- | ---: | ---: | ---: | ---: | ---: | --- | --- |
| Thirteen-round duel, clip 002 | 172 | 73 | 5 | 12 | 82 | 0 to 69 | 1 through 13 |
| Independent holdout, clip 006 | 23 | 5 | 0 | 0 | 18 | 0 to 4 | 3 and 4 |

One observation in each encounter preceded the first encoded frame. The largest difference in a paired observation was 25.273 ms in clip 002 and 28.1783 ms in clip 006. Both replays emitted zero proposals during the enchant, target and unknown modes. Each proposal is advice evaluated against a recording. Neither replay sent any input.

Four full frames were then replayed through the native hand-binding entry point. Before the review fix, it rejected all four at the layout check. A separate recorded-review path now accepts the named capture layout when the paired screen positively shows ordinary selection and the structural checks pass. The live dispatch path retains its existing layout gate.

On holdout frame 2132, the review bound four visible instances and put the recommended instance 2536048 in the seventh slot from the right. Geometry remained unknown for clip 002 frames 8 and 30102 and holdout frame 3919. The two observations of 2536048 illustrate why a known spell instance alone cannot place the arrow in a later frame.

## Related operational repairs

- The Battle rescue request uses the scheduler's canonical process identity. Its foreground click path checks the current lease owner and the permitted action. A different controller, a discard, or an unverified release cannot borrow the rescue permission.
- A battle returning control to the quest scheduler triggers a fresh journal read. Progress belongs to the same client and transition. A repeated incomplete objective can lead to another encounter. A missing, stale or regressing reading holds the step. A finished count awaits the next objective. Clearing a dungeon room needs an observed room-clear or objective-complete fact.
- Entry into a quest encounter needs an available Battle handler and evidence that combat opened. A movement receipt alone cannot establish entry.

## Verification and remaining qualification

The replay inputs and results are in `.local/quest-battle-prompt-repair/coach-replay.json`, `holdout/coach-replay.json` and `full-frame/summary.json`. The seven labeled instruction cases include the three selection states, animation and occlusion. The committed fixture atlas is small enough to run the recognizer offline.

The native test receipt is `.local/quest-battle-prompt-repair/integration.trx`. The focused test project excluded the two unrelated Diego and quest-travel test sources whose dependencies were unavailable in this checkout. The Rust forecast and progression checks used `cargo test --offline -j 1 -p maelstrom-fallback --bin maelstrom-combat-log` and `cargo test --offline -j 1 -p maelstrom-w101 --lib progression_supervisor`.

Remaining live work includes confirming the exact recommended instance through hover, verifying a cast outcome, and recognizing defeat and a safe landing. The ordinary Battle card still withholds unqualified input. The separate Rust autonomous prototype still credits an exit as one defeat, and generic dungeon movement still has fixed offsets. These replays do not establish unattended quest completion.
