# Party recommendations belong to one planning observation

Raid frames 550 and 610 show the same wizard in round two, 1.014484 seconds apart. Pairing the saved hand from frame 610 with the otherwise intact evidence for frame 550 used to produce a recommendation for Satyr instance 5309800 on ally 19984723391169603. The reviewer had skipped its hand comparison whenever the duel included a round. Combat Review now reports the mismatch and waits for a matching observation.

On every party review with an attached hand, Rust checks the hand's wizard, duel, round, snapshot digest, observation time, spell instance IDs and enabled states against the paired frame and card bindings. Digest letters may be uppercase or lowercase. Reordering the roster or the hand preserves valid recommendations. Older numbered exports can still use the existing prompt, card, roster and health checks when the optional hand is absent. Without a numbered duel or a corroborated numbered hand, the round remains unknown. The native scheduler and request format are unchanged.

## Saved fights and stress cases

| Offline replay | Observed result |
| --- | --- |
| Eight unmodified Night Orb and raid frames with their available health-globe readings | All 12 reports matched the previous review in full, including nine waiting reasons. Night Orb retained Wild Blade on Luke. Raid frames 550 and 610 retained Satyr on the same ally. |
| Three archived observations, each in 18 conditions with and without an explicit duel round | All 108 scheduled reports matched the bundled Rust reviewer and disabled dispatch. Of the 108, 18 retained the same advice, 36 changed from advice to waiting, three recovered advice for equivalent hexadecimal digests, and 51 continued waiting. |
| Twoface Fire Dragon turn and three opening hands | The solo report retained SHA-256 `86ec0c65f8fc79039d6d37913d7ba28afa955625538fef08a0efbdf686f4c10d`. |
| Detolli journal entry and four staged combat flags | The Rust progression evaluator kept the combat step active through a mismatched raid hand and a matched hand. The paired reviews produced a wait and Satyr respectively. The quest still required one encounter after the staged exit. |

The stress cases deliberately mix observations or alter individual fields in copies of real inputs. Each case is a separate invocation of the read-only Review card. The quest exercise combines recordings from different encounters and staged combat flags. It verifies the decisions at that boundary. Live retry timing, actual casts and quest credit still need separate evidence.

## Reproduction

Archived inputs are in `F:/Modlists/AutoWizard101/.local/party-owner-coach-replay`. The local working evidence is in `.local/party-hand-continuity-20261128`. Run `python .local/party-hand-continuity-20261128/replay.py` to reproduce the stress matrix with the archived previous executable. The individual report paths and hashes are in `comparisons.json`, with the unmodified results in `originals-final.json` and the progression decisions in `quest-handoff.json`.

- `cargo test --locked --offline --release -j 1 -p maelstrom-fallback --bin maelstrom-combat-log -p maelstrom-w101 --test combat_coach_tests --test combat_turn_evaluator_tests` passed 73 tests.
- The native Release build completed with zero warnings or errors. The focused `W101PartyReviewCardTests`, `W101BattleCardReplayTests` and `W101SecondEncounterJournalTests` passed all 63 tests. See `verified.trx`.
- The party module passed rustfmt and the main reviewer added zero formatting differences. Package-scoped Clippy exited successfully with one existing warning in `routine_replay.rs`. Clippy including dependencies still fails on two unchanged equal-operand expressions in `castle_housing_and_plot_engine.rs` at lines 430 and 431.
