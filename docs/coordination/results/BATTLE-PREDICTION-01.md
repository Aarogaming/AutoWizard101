# Sea Chicken battle readiness and prediction replay

The live scheduler checked the Sea Chicken visit against Luke's current window. It returned `same-build-paired-planning-evidence-required` before taking focus or sending movement. The observed ship deck, quest and native Idle come from the read-only session `.local/battle-learn-20261127-024931/read.json`. The admission result is in `.local/battle-prediction-e2e/ship-preflight/visit-receipt.json`. No encounter or victory was recorded.

On client build `12fe6958`, 445 saved hand-visible observations yielded zero accepted cards, participants or matched duels. The older Twoface hands establish that the planner can consume qualified data. They cannot establish that the new reader recognizes Luke, an opponent, and a playable card simultaneously. The next qualifying sample needs those three subjects and the duel and round from the same observation. An image alone can locate a card but does not establish turn ownership.

## Running the reviewed paths

Build the Rust reviewer using `cargo build --offline --release -p maelstrom-fallback --bin maelstrom-combat-log` before building the native host. The native project copies the release reviewer when present. In an owned battle the host pins that binary, binds its output to the observed hand and time, and only accepts a ranked area attack that the native planner independently allows. A receipt records unavailable advice. Accepted input records a dispatch. Attribution requires a matching later observation of the actor, turn, card, target, time and outcome.

The native replay command is `--replay-combat-log WORKSPACE CAST_REPORT OPENINGS_REPORT FOLLOWUP_OBSERVATION_OR_DASH RUST_REVIEWER DATA_ROOT`. The saved Fire Dragon turn and three opening hands completed through the scheduler. The openings yielded 19 card evaluations in total. HP changes over a round remain observed intervals whenever other damage sources cannot be separated.

The ship entry is `--w101-sea-chicken-battle WORKSPACE HWND PID START_TICKS WIZARD_OWNER NEW_OUTPUT [--planning-evidence SNAPSHOT]`. Supply a native combat observation with the original paired worker result and timestamped trace beside it. The admission check runs before opening the control scope. Entry then requires independently observed deck pose, heading and enemy label. This approach and the post-battle return remain unqualified live.

## Verification

- Saved scheduler replay receipt: `.local/battle-prediction-e2e/replay/operations/ffee761a52a641d292d3c760a9ba4116/receipt.json`.
- Normal Rust prediction, native hand review and preview produced seven pixel-checked arrows in distinct archived encounters. Three ambiguous images withheld the arrow. A one-tick time mismatch also withheld it. See `.local/battle-prediction-e2e/overlay/receipt.json`.
- The native Release build passed with warnings treated as errors. The focused native battle suite uses the existing local test-build exclusion for the separately broken quest travel and Diego test files. See `.local/battle-prediction-e2e/prediction-final.trx`. This is a focused suite only.
