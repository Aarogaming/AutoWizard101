# Wizard101 goal cards

## Repository updates

| Area | Observed in the checkout | Application to goal cards |
| --- | --- | --- |
| Goal planner | `ababeed0` added profile-based intent decomposition and card synthesis work. Current source extends `GoalIntent` to 18 named goals and Custom. | The native catalog and new Rust command share one card definition file. The planner calls `IntentDecomposer` directly. |
| Authored sequences | `ccc5f014` added the pack authoring guide, new and check flow. Native `verify-routine` already validates and replays authored graphs. | A goal receipt exposes candidate commands. Existing replay tools still verify the eventual authored routine and its outcomes. |
| Capability mapping | `503e1140` derives Native/MCP parity from the fact catalog. Legacy `StandardJobCards` maps intent-specific behaviors to existing actions for Battle, Dance, Quest, Farming and inventory. | Shared pieces are candidates for smaller qualified steps. A related name alone does not establish a binding for a planner reference. |
| Combat and perception | `374b8c4f` and `e3fb1256` added the combat advice arrow and its revised drawing. `be8ad197` and `8cc8459a` added recognition fixtures and precision/recall tooling. `71985424` corrected the evidence claims for those fixtures. | Combat and recognition are still qualified against each operation's recorded evidence. Goal cards do not advance the combat qualification state. |
| Patched-client audit | `3bd69de7` added startup checks and pack validation. `a88bcdad` records the patched-client Ghidra import and open hypotheses. | A proposed plan can be tested offline across builds. Client reads and game actions remain attached to their current build and evidence. |

The older Rust `intent` REPL command explicitly handles Amber and Spellements
with a default profile. The standalone `maelstrom-goal-plan` runner covers the
full manifest and requires a supplied profile. It opens no game process and
does not execute a command. Planner references such as `amber_cronus`,
`deckathalon_tc_only`, and `shared_bank_deposit` are proposals until a verified
native adapter is explicitly bound. Existing Dance, Battle, Quest and Farming
cards continue to use their existing responsibilities.

## Goal card collection

| Family | Cards |
| --- | --- |
| Gathering and crafting | Collect Amber, Collect Spellements, Collect a Reagent, Craft a Spell, Farm Gold |
| Workshop and progression | Train a Pet to Mega, Maintain a Garden, Farm a Gear Tier, Daily Assignments, Unlock School Spells, Advance a Quest Chain |
| Events and combat | Team Up Assist, Deckathalon, Beastmoon Hunt, Counter a Boss Cheat, Switch Archmastery |
| Inventory and authoring | Feed Gear to a Pet, Deposit in Shared Bank, Custom Goal |

On an existing deck, open **New**, choose an entry under **W101 Goals**, and
flip it to select a saved profile. For example, the Rust profile from a
synthetic Fire wizard can be represented as follows.

```json
{
  "level": 107,
  "school": "Fire",
  "crafting_rank": "Master",
  "has_tartarus_unlocked": true,
  "has_olympus_unlocked": true,
  "has_marleybone_unlocked": true,
  "has_red_barn_farm": false,
  "gold_key_count": 1
}
```

Fill any additional parameter shown on the back, save the card and deal it.
**Play one** uses the existing operation scheduler to persist the proposed
steps and the receipt. Portable builds with `-IncludeRustPreview` carry the
planner binary. Its standalone mode is:

```text
maelstrom-goal-plan <request.json> <new-plan.json>
```

The request object has `goalId`, `parameter` for a parameterized goal, and
`profile` containing the object above. The output returns ordered commands,
referenced card IDs, the offline qualification status, and zero dispatches.
The native scheduler also writes `goal-bindings.json`, which classifies each
exact ID against its current catalog. A listed adapter still needs its own
action and readiness checks.

## Artwork

An unillustrated card uses the purple spiral from the embedded `AppIcon.ico`,
the same artwork Windows uses for Maelstrom. Its dark blue background extends
to the edges of the illustration frame. Existing illustrated cards use
their shipped images. **Choose artwork** attaches a local PNG or JPEG to one
instance, and **Use default artwork** restores its original appearance. The
native deck, Workshop, Deckbook and selection hand all resolve the same
content-addressed image from `card-art`. The identifier stays with the card;
the library folder stays with the data root and travels separately when a deck
is exported. The loader checks the image's hash and returns to the default if
the copied asset is missing or altered.
The compact selection hand keeps the description and requirements on the face.

## Spellbook overlay

The native overlay opens one Deck Builder screen with compact dealt slots on
the left and full Maelstrom cards on the right. Collection clicks add a copy,
dealt clicks remove one, and the gear on either side opens the existing editor.
Each edit is a revision-checked update against the
running deck host. The **Hand** view keeps the three-card illustrated preview
for reading and editing cards. **Play deck**, **Pause after card**, and **Stop**
use that same host connection and its existing focus checks.

The reference layout review is deferred while live minigame work takes priority.
The owner supplied the Spell Deck screen as a workflow reference. The follow-up
should show each dealt copy as a compact square slot, provide direct collection
filters across the top, and show two columns of illustrated collection cards.
Keep the Maelstrom theme and the existing host and settings connections.

## Verification

- `cargo test --offline --locked -p maelstrom-fallback --bin maelstrom-goal-plan` passed two tests. One produces a nonempty plan for every template. The other rejects missing and invalid parameters. The release binary also built offline. Strict Clippy remains blocked by existing warnings in `maelstrom-core`. Targeted Clippy completed with an existing warning in `routine_replay.rs`.
- The warnings-as-errors native build and full suite passed 4,863 tests. The new checks cover catalog capacity, draft editing, and custom artwork persistence and fallback. Formatting, analyzer, project board and encoding checks passed.
- The isolated native CLI used `--deck-host` and `--deck-api` to read the catalog, populate a deck from the 19 templates, and call `start`. All 19 goal cards completed with one receipt each and zero game dispatches. The host had no game target and drained on the stop file. The synthetic profile produced 22 distinct unresolved routine references. The Custom example explicitly named `w101.pet.dance`, which was the sole exact catalog match in this run.
- Evidence is under `.local/w101-goal-cards-20261125/`, including `goal-deck-verification.json`, `w101-goal-cards-full.trx`, and `goal-artwork-preview.png`. The preview uses an existing Maelstrom illustration as an example custom asset. No game or installer was launched.
- The purple app icon follow-up passed 68 focused checks, including a raster test for the app icon's original colors. The rendered default and custom cards are in `official-emblem-goal-preview.png`. The test receipt is `official-emblem.trx`.
- The edge-to-edge artwork and binding review passed 70 focused checks. All 19 isolated operations completed and saved catalog audits covering 22 unresolved IDs with zero game inputs. See `goal-artwork-blend.trx`, `goal-artwork-blend-preview.png`, and `goal-deck-binding-verification.json` in the same evidence folder.
- The compact hand passed the same 70 focused checks and an 84-frame hover sweep across all three preview cards. See `goal-card-hand-clean.trx`, `goal-card-hand-clean.png`, and `goal-card-hand-clean-sweep/sweep.json`.
