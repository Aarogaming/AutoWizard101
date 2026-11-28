# Detolli's journal target in offline progression

Three observations of Luke's tracked objective read “Defeat Detolli the Destroyer and Collect Scorched Earth Charm in Forlorn Tayg.” Each has the same text and no displayed counter. Before the repair, all three asked navigation to seek a mob named “Detolli the Destroyer and Collect Scorched Earth Charm.” After the repair the same scheduler asks for Detolli the Destroyer in Forlorn Tayg. The journal retains the complete objective. The scheduler's one-encounter planning default supplies no evidence about whether the charm dropped.

The replay covered all 44 observations in the two archived streams. The three matching reads are lines 8, 13 and 18 of `5ea977c833294b06806d261f0d07b11a/ui-observations.jsonl`, SHA-256 `da5d522abe243e026b44f7733caff0c2a5fb6ecf50c761e7e1e252c84867f974`. The archive is `.local/luke-quest-team-84a066b2c9874ead9a56b979a423b60a/data/operations` in the main checkout. The other 41 decisions stayed the same. Of these, 38 lacked a stable objective and three tracked a separate Firebrand Orb rescue. The current fallback proposes NPC dialogue for that rescue. Its interaction type still needs evidence.

## Behavior under test

- The native journal adapter uses the parsed enemy on counted and uncounted compound goals. The combat intent and navigation leg use the same enemy name. An explicit zone identifier takes precedence over the human-readable area.
- The Rust supervisor, route lookup, deck lookup and objective executor use the same target accessor. The accessor accepts legacy combined target strings and the native reader's plain mob name. The alternate Rust text parser also recognizes the capitalized “Collect” in the recording.
- A won encounter alone adds zero item credit in the Rust objective executor. The native scheduler keeps an unchanged uncounted objective pending after combat, even if the journal temporarily disappears. A later recognized objective can guide the next action. Changing the tracked quest does not establish a drop.

## Verification

The offline comparison used the native recorded-fact reader and progression adapter, followed by the Rust progression evaluator with neutral fixture vitals. Local evidence in `.local/detolli-target-replay-20261128` includes `replay.ps1`, `verify.py`, `before.json`, `after.json`, both Rust decision logs and `detolli.trx`. The native test also passes a journal observation through the data hub, capability router, Rust decision and navigation-leg request. Separate regression cases exercise a counted objective in a tower, an explicit zone identifier, repeated and empty journal observations after battle, and a completed item count.

These are planning and recovery results. The recording establishes the objective text. It gives no verified Detolli encounter, opponent position, charm drop or quest completion. No live test ran.
