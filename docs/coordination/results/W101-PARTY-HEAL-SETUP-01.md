# When a party heal takes priority over setup

The offline Rust coach can defer a plain blade or trap for a wounded teammate. In the original Night Orb hand both wizards are healthy, so it recommends Wild Blade for Luke. With the same hand and teammate at 1 HP, it recommends Satyr instance `4880285` for that teammate. Its projected base healing is 860 HP on resolution. The changed health is synthetic.

## Decisions at the boundaries

These variations use a 5,000 HP maximum for the ally and change only the stated health and enemy pip readings. At or below 20% the coach gives immediate ally recovery priority over plain offensive setup. Above 20% and through 40%, the heal can compete with setup when observed enemy pressure reaches six. The normal score still decides that comparison. Pressure sums effective enemy pips, adjusted for observed blades and stun. It does not identify the target of the next attack.

| Ally HP | Enemy effective pips | Night Orb recommendation |
| --- | --- | --- |
| 1,000 / 5,000 | 0 | Satyr on the ally |
| 1,001 / 5,000 | 0 | Wild Blade on Luke |
| 2,000 / 5,000 | 5 | Wild Blade on Luke |
| 2,000 / 5,000 | 6 | Satyr on the ally |
| 2,001 / 5,000 | 6 | Wild Blade on Luke |
| 2,000 / 5,000 | Unknown | Wild Blade on Luke |

The original raid holdout still picks Satyr for the teammate at 3,749/4,887. A legal heal already selected for critically hurt Luke retains his target. When filling a voluntary pass with multiple eligible allies, critical HP takes priority over a bigger heal on an ally above 20%. A KO has no modeled rescue. The review still requires a matching visible participant identity and a castable healing card. Comparing a teammate rescue against an attack or a defensive cast remains open.

## Offline evidence

- All 51 comparisons against commit `412d6594` passed. Six synthetic Night Orb decisions changed. All three unmodified decisions and all 34 raid comparisons kept their original choices. Raid frames 550 and 610 show the same hand. Reversing the roster preserved the ally's target ID.
- Two earlier matrices of 36 and 48 cases each changed one decision, the Night Orb variation with a one-HP ally. These matrices share source observations. The source files, hashes, replay scripts and before/after reports are in `.local/party-heal-setup-20261128` and the previous pass report's evidence directory.
- The existing native scheduler ran `--replay-combat-log` on the saved Twoface Fire Dragon turn with the updated Rust executable. It returned the round-two cast and 19 cards across three opening hands. It proposed Wild Blade, Fireblade and Fireblade respectively. The receipt under `.local/party-heal-setup-20261128/twoface-scheduler/operations/6029ebd272fc4afeb1d2aa4dce0263e2` records zero dispatches. Party triage was exercised separately through `--review-party-hand`.
- All 72 focused Rust tests passed with `cargo test --locked --offline --release -j 1 -p maelstrom-w101 --test combat_coach_tests --test combat_turn_evaluator_tests -p maelstrom-fallback --bin maelstrom-combat-log`. Covered cases include pure blades and traps, protected attacks and wards, compound buffs, missing identities, stun, healing restrictions, multiple recipients and self-preservation.

Clippy reported the two existing self-subtractions in `castle_housing_and_plot_engine.rs` at lines 430 and 431. Its output is saved in `lint.txt` in the run directory.

No desktop, game input or live client was used. The saved-hand comparisons establish recommendations. They leave actual party cast outcomes unverified.
