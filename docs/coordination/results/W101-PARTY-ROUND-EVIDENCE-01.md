# Recovering a party round from the saved planning hand

Combat Review can recover a missing round field in a saved duel export when the paired hand still identifies the planning window. Night Orb retained Wild Blade instance 4880430 for Luke. Both raid observations retained Satyr instance 5309800 for teammate 19984723391169603, including when the participant and hand-instance lists were reversed.

The Rust reader preserves the original optional duel field. For recovery it checks the hand and frame share the snapshot digest, wizard, encounter, positive round, observation time and spell instances with their enabled states. The existing checks then bind the prompt, source ticks, health globe and roster. A recovered recommendation records `basis.roundSource = "saved-hand-binding"` and `basis.observedDuelRound = null`. The native recorder derives the hand and prompt contexts from its paired observation. Those fields preserve the recorded number but provide no independent measurement of the absolute turn.

## Scheduled comparisons

The inputs were Night Orb frame 1589 and raid frames 550 and 610. The two raid frames represent the same hand. The original capture files were read-only. Each of the three source observations was replayed in 18 conditions through the existing `--replay-party-hand` card and compared with direct execution of the bundled Rust reviewer.

| Cases | Observed result |
| --- | --- |
| 3 unmodified observations | The full reports matched the previous reviewer. |
| 9 variations with the duel field absent or null, including reordered rows | The previous reviewer withheld advice. The updated card recovered the original spell instance, target and recorded round. |
| 42 variations with conflicting, invalid or insufficient evidence | Every case returned a waiting reason and no proposal. |

The negatives include explicit zero, a string-valued round, a conflicting positive round, absence of every round field, a missing hand, a different round on the prompt, changed card eligibility, duplicate instances, mixed frames, stale ticks, wrong actor and unreadable health. When every round field was removed, the older executable failed to deserialize the binding. The updated scheduler completed that review with an explicit unknown. All 54 scheduled reports matched the direct reviewer and disabled dispatch.

## Reproduction and checks

The local matrix, before/after reviewer hashes and paths to the individual receipts are in `.local/party-round-evidence-20261128/comparisons.json`. Run `python .local/party-round-evidence-20261128/check.py` to reproduce it using the saved prior executable, bundled new executable and archived evidence from `F:/Modlists/AutoWizard101/.local/party-owner-coach-replay`.

- `cargo test --locked --offline --release -j 1 -p maelstrom-fallback --bin maelstrom-combat-log -p maelstrom-w101 --test combat_coach_tests --test combat_turn_evaluator_tests` passed 73 tests. The native Release build completed with zero warnings or errors.
- `--replay-combat-log` reproduced the prior Twoface Fire Dragon and three opening-hand report byte for byte, SHA-256 `86ec0c65f8fc79039d6d37913d7ba28afa955625538fef08a0efbdf686f4c10d`.
- The party module passed rustfmt. The main reviewer added zero formatting differences relative to the prior revision. Clippy reported one pre-existing `chunks_exact(64)` warning in `crates/maelstrom-fallback/src/routine_replay.rs` at line 68. The warnings-as-errors invocation fails on that line.

**What this evidence does not prove.** All round omissions were synthetic changes to real recordings. Advice for a truly unnumbered hand, live casting, and actual ally recovery remain unqualified. The game client and desktop were unused.
