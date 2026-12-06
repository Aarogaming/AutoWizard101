# Group combat offline qualification

The complete-hand planner ran against one to four same-name enemies. The 96 single-hand cases vary roster order, shields and six planning situations. A separate 16-case fixture runs the production planner once per round until victory, defeat or a 12-round limit. The fixture supplies repeat draws, deterministic damage, one pip per round and ten damage per surviving enemy. All 16 finished in victory with the wizard alive, including the injured starts which must heal. The scripts model neither Sea Chicken AI nor its actual deck or damage.

Earlier iterations reproduced a blade-only Pass, a same-score target switch across the Rust bridge and 14 unsuccessful group fights. In the latter fixture the paid heal spent pips on minor damage between attacks. The final scoring accounts for overheal at high health. Critical and ordinary hits are individually capped before weighting. The bridge sends numeric school-pip arrays, preserves pedestal IDs and binds enchantments by observed hand slot. Ties in the bound plan use stable subjects. The native fallback can prepare an unstacked free blade while saving pips. A partial hand requests more evidence.

The offline lookup table was regenerated from the existing planner after finding 582 stale entries among 1,120. An exact boss lookup preserves same-name records by full zone, reports ambiguous matches and retains source metadata. Unknown cheat information stays unknown.

## Evidence

- Native Release tests, warnings as errors, combat/battle/Sea Chicken/deck evidence/telemetry/spell/boss filters: 541 passed, 0 skipped. Receipt: `.local/battle-prediction-e2e/group-matrix-final.trx`. Uses the existing test-build exclusion for the unrelated quest travel and Diego test files.
- `cargo test --workspace --offline --no-fail-fast`: 803 passed. Output: `.local/battle-prediction-e2e/cargo-workspace-final.log`.
- Python offline combat, duel-reader, exact boss lookup and deck-client suites: 134 passed. Regenerating the lookup table in memory matched the checked-in output across all 1,120 entries.
- `--replay-combat-log` through the native scheduler with the saved Fire Dragon turn, three Twoface openings and a follow-up observation: completed. Receipt under `.local/battle-prediction-e2e/group-saved-final/operations/`.

These are offline results. Qualifying the current live hand, round and roster remains a separate requirement for starting a fight.
