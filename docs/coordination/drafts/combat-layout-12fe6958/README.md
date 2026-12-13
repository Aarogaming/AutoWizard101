# DRAFT: combat reader layout for client 12fe6958 (not applied)

Written 2026-11-25 by Claude, offline, at the owner's request ("Yes, draft it"). Nothing here is installed over `tools/`; this folder is a reviewable draft, not runtime code.
`tools/w101_combat_reader.py` is unchanged and still matches its native pin (`2c4047bc...`).

## Files
- `w101_combat_reader.py`: full draft module. `w101_combat_reader.patch`: the 50-line diff against `tools/w101_combat_reader.py`.
- `test_combat_layout_draft.py`: runs the existing 23 reader tests against the draft plus 7 draft tests. Result: 30/30 pass.
  Run: `python docs/coordination/drafts/combat-layout-12fe6958/test_combat_layout_draft.py`.

## What the draft changes
1. Adds layout `deimos-12fe6958-draft`: participant pointer `0x768` (was `0x760`; seen directly in `CombatantDataControl::UpdateHealth`),
   spell pointer `0x458` and grayed `0x4C0` (inferred from the +8-byte growth of the shared control base), `checked` not read
   (its offset depends on an insertion point the exports do not show). GraphicalSpell/SpellTemplate offsets carried over unverified;
   CombatParticipant fields unchanged (its methods are identical apart from addresses).
2. Adds a build gate in `read_combat_fields`: on 12fe6958 only the draft layout is accepted, on 818dbe66 only `deimos-development-df2283f`,
   and the draft layout is refused on any build except 12fe6958. Refusal happens before any memory read. Unknown builds behave as before.
3. Does not carry over the 818dbe66 runtime-type variants (`ClientCombatParticipant`, `TieredSpellTemplate`); on 12fe6958 they stay a
   type mismatch until a paired observation on that build exists.

## Checks
- 30/30 tests pass; the unchanged original suite still passes 23/23; `black --check` clean.
- Mutation check: putting back the old participant pointer, the old spell pointer, or reading `checked` each makes the draft tests fail.

## Before this can be applied (not done; each needs its owner)
- Coordinator: apply the patch, update `W101CombatRuntime.FieldReaderSha256` (it also guards pose-context runs, which pin this file), and
  rebuild in the build slot. Editing the file without that rebuild blocks the pose observations that work today.
- `tools/w101_ui_tree.py` hard-codes `layout_id="deimos-development-df2283f"` (lines ~617, ~1584). With the gate alone, combat context on
  12fe6958 fails closed with "does not match the client build"; selecting the draft layout needs a separate reviewed change there.
- Live qualification: a paired combat observation on 12fe6958 (tree + frame + visible HUD health) under an explicit owner scope. Until then
  every value is `source-layout-only`. Combat context stays off on 12fe6958 per the handling guide.
