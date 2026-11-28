# Combat finisher estimate

The Claude-coauthored evaluator in `a52188c` introduced wards and expected
critical-hit damage. A follow-up review found the expected number was also
used to label or prioritize a finisher. In the existing regression, a hit
for 100 with a 50% chance to do 150 was labeled lethal against 110 health.

The Rust evaluator still reports its expected-damage estimate. It now uses
the modeled non-critical damage for the finisher label and priority, including
the inferred damage from wards, resistance, traps, blades and the existing
cap. The label describes damage if the spell lands. The offline evaluator
does not confirm spell accuracy, resolution timing, or a live battle outcome.

The revised test retains the 125 expected damage against 110 health and
requires a non-lethal result. Another test puts a blade in the hand and checks
ordinary turn priority at 110 health and finisher priority at 100.

All 254 Rust core tests passed. The touched code passed Rust formatting and
core Clippy with warnings treated as errors. Test receipt:
`.local/w101-combat-lethal-estimate-tests.txt`.
