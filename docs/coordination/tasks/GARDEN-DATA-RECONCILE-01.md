# GARDEN-DATA-RECONCILE-01 — one sourced gardening data table, then the first recorded plant

| Field | Value |
| --- | --- |
| Parent workstream | `W101-GARDENING` (status `integration_pending`; live `full_workflow_not_qualified`) |
| Task status | Proposed; unclaimed until coordinator acknowledgment |
| Owner | Unassigned |
| Mode | Lightweight offline; no live interaction |
| Depends on | none for part A; an owner-authorized manual capture for part B |

Read [the collaboration contract](../EXTERNAL_AGENT_GUIDE.md) and root AGENTS.md.
The user and coordinator's explicit instructions determine authorization. This
brief does not itself authorize new services, dependencies or game actions.

## What exists (checked 2026-11-28 against the files)

Four gardening implementations exist. They do not agree with each other, and only one matches
its claimed source.

| Component | What it is | State |
| --- | --- | --- |
| `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101GardeningCareVisit.cs` + `ProjectMaelstrom.Tests/W101GardeningCareVisitTests.cs` | One plant, one need, one cast over the shared `RoutineRunner`. Needs a fresh matching need, verified spell control, observed cost within a limit, enough energy and a clear cooldown. It completes only on a newer observation of the same need cleared. | **The real foundation.** Offline only, on synthetic observations. 18 gardening cases; [dry-run report](../results/W101-GARDEN-DRY-RUN-01.md) (42 scoped tests, 2026-11-20, commit `cbbf08c3`). No scheduler, no live input adapter. |
| `ProjectMaelstrom/ProjectMaelstrom/Utilities/GardeningCareEngine.cs` | Growth-time and spell-lookup table | **Unsourced numbers.** Claims "Ported directly from gardening-bot-main (config/plant_info.json)", but the numbers do not match that file (see below). Tested only by `NativeSuppliedIntegrationsTests.GardeningCareEngine_CalculatesGrowthMultipliersAndSpells`, which asserts its own values. |
| `tools/gardening_pipeline.py` | Growth profiles plus a "care cycle" macro builder | Its Couch Potatoes profile **matches** the legacy file. Evil Magma Peas has no source. The builder emits fixed `G` → `Space` ×N → `Escape` key nodes with no need, energy or outcome checks. That is the blind whole-garden script the workstream's acceptance criteria forbid. |
| `crates/maelstrom-w101/src/gardening_session_orchestrator.rs` (1,075 lines) + `side_activity_conductor.rs`, `castle_housing_and_plot_engine.rs` | Whole-garden planner: lifecycle, 5 needs, pest ranks, energy reserve, AoE clustering, harvest-first, Crown-prompt block | Proposal-only (`dismiss_key_code: 0x1B` is a field; no input code in the module). AoE radii (15/25 u), the "Rank 7 Pixie" pest model, spell costs and the "harvest costs 0 energy" premise have **no cited source or recording**. |

### Source of truth on disk (read-only)

The legacy teacher is `.local/ci-parity-clone/gardening-bot-main.zip`. This copy is not in the git
tree. Its root-level copy is gone from the working folder. The candidate is `gardening-visual`; the
SHA-256 `ff395a78…937a` is recorded in `docs/W101_LEGACY_QUALIFICATION.md`, but has not been re-checked
against this copy. Legacy qualification results: movement order passed, visibility/timeout passed,
**interrupted key release failed (a key stays held)**, and 23 images decode but recognition accuracy
was never measured.

- `config/plant_info.json` lists **Couch Potatoes only**:
  - seedling 13 h, young 29 h, mature 216 h;
  - like boosts: tropical_garden_gnome 0.25, pixie 0.20, sandwhich_station 0.20,
    red_barn_farm 0.15, litter 0.10, king_parsley 0.10.
  - `core/gardener.py calculate_transition_time` applies them compounding,
    `hours *= (1 - boost)` per like, and skips pixie unless the stage is mature. It applied every
    listed like unconditionally (it assumed all were placed). Corrected 2026-12-02: this brief first
    called the rule additive.
- `config/orderings.json` gives the Couch Potatoes care order as:
  - Downpour (GROWING_SPELLS);
  - Flute Ensemble (GROWING_SPELLS);
  - Gusty Winds (PEST_SPELLS).
  - It also has Plant All (UTILITY_SPELLS) and fixed 1920-px-era screen coordinates.
- `config/movements.json` holds timed W/A/D/S/Space holds for FIRST_GARDEN, SECOND_GARDEN and HARVEST_SPOT.
- `config/images.json` lists the indicator templates:
  - home, spellbook, has_needs, harvest, elder;
  - progress_to_young / mature / elder;
  - the spell-category tabs and the spell icons.

### Contradictions to resolve

| Fact | Legacy file | C# `GardeningCareEngine` | Python pipeline | Rust orchestrator |
| --- | --- | --- | --- | --- |
| Couch Potatoes timing | 13 / 29 / 216 h | "48 h mature / 96 h elder" | 13 / 29 / 216 h ✔ | not tabulated |
| Like effect | `hours *= (1 - boost)` per like, compounded; pixie mature-only | ×1.20 per like, compounded | additive `1 + sum` ✘ | Pixie modeled as a pest rank |
| Couch Potatoes needs | Downpour, Flute Ensemble, Gusty Winds | Water, Music | spells as legacy ✔ | 5 generic needs |
| Evil Magma Peas | absent | 36/72 h, 20 energy | 9/21/168 h | — |
| Spell costs | not in the source | 15 each, Minor Blessing 5 | — | 15 per large AoE |
| "pollination" → | — | Pest Zapper | — | — |

Public references for later checks: `docs/W101_GAME_RESEARCH_20261108.md` (official guide
gardening/gardening2: plants use Energy, expose need/pest cues, and elder harvest and plowing differ), and
`docs/W101_MASTER_REFERENCE_CORPUS.md` (Wizard101 Central category; the Final Bastion URL is marked wrong).

## Outcome

**Part A (offline, ready now).** Keep one sourced gardening data file that all four layers read:
- each value cites the legacy file, an official-guide page or a recording;
- every value without a source is marked `unknown`, never a guessed default;
- the false "ported directly" claim and the table that contradicts its source are removed.

**Part B (needs the owner's authorized manual session).** This is the dry-run report's stated next
step: record one plant's visible need, the selected spell's cost, the cooldown and the post-cast
screen. Use that recording to qualify `W101GardeningCareVisit`'s observation mapping offline.

## Proposed file ownership

- New: `ProjectMaelstrom/ProjectMaelstrom.Tests/TestData/Gardening/plant-facts.json` (sourced table,
  with a `source` field on each value).
- Edit:
  - `GardeningCareEngine.cs`: read the table, or be deleted if nothing needs it beyond the test;
  - its test in `NativeSuppliedIntegrationsTests.cs`;
  - `tools/gardening_pipeline.py`: drop or mark the unsourced Evil Magma Peas profile, and mark
    `build_care_cycle` as a non-executable draft;
  - the matching Python test, if one exists.
- Rust: annotate unsourced constants in `gardening_session_orchestrator.rs` as hypotheses. Do not
  change behavior. Check first whether another agent has a claim on it in `docs/coordination/claims.json`.
- Read-only: `W101GardeningCareVisit.cs`, the legacy zip, `workstreams.json`, `claims.json`.

## Scope and non-goals

- No live input, no game launch, no recognition training, no scheduler.
- No Crown Shop purchases or prompts. Snack and energy actions stay excluded from unattended work.
- Do not port the legacy timed-key movement lists: the legacy release-on-interrupt failure is the reason.
- Do not merge the Rust whole-garden planner into the one-plant visit. Whole-garden work waits for
  a qualified one-plant result.

## Acceptance and checks

- Each value in `plant-facts.json` has a source, or is `unknown`. A test fails on any unsourced value.
- One growth rule (compounding `(1 - boost)`, pixie mature-only, as in the source) across C# and Python. Each language has a
  test against the legacy Couch Potatoes numbers.
- `GardeningCareEngine` no longer claims a port it doesn't match. No Evil Magma Peas values
  without a source.
- `W101GardeningCareVisitTests` still pass unchanged.
- Checks:
  - `dotnet test ... --filter "FullyQualifiedName~W101GardeningCareVisitTests|FullyQualifiedName~NativeSuppliedIntegrationsTests"`
  - `python -m unittest discover -s tools/tests -p "test_*garden*.py"`
  - `$env:CARGO_BUILD_JOBS='2'; cargo test -p maelstrom-w101 --offline`
  - `python tools/check_text_encoding.py --quiet`
  - the pre-commit gate.
- Part B evidence: one recorded session with plant identity, need, cost, cooldown, and post-cast frame
  hashes, replayed through `W101GardeningCareVisit` offline. A replay pass is not a live qualification.

## Status return

**Part A done 2026-12-02 (offline).** `plant-facts.json` added (Couch Potatoes only; need-to-spell
and spell costs `unknown`). `GardeningCareEngine` rewritten to the legacy rule with no Evil Magma
Peas, no ×1.20 and no spell mapping; C# and Python tests check the legacy numbers and parity with
the JSON. The Python Evil Magma Peas profile is removed and `build_care_cycle` is marked
`executable: False`. The Rust orchestrator's numbers are annotated as unsourced hypotheses (comments
only). Not addressed: `games/w101/sidecars/w101_gardening_adapter.wat` has an unsourced energy
threshold of 45 (another agent's file). Part B still needs an authorized recorded session.

Use the return fields in the collaboration guide. Don't edit central status. The workstream's
`next_task` currently defers gardening behind auto-combat and Farm Finder travel. The coordinator
decides whether this brief goes ahead first.
