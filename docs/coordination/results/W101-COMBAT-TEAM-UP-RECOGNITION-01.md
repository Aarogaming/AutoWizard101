# Combatants and round on the current Wizard101 client

The saved Team Up capture had 296 UI trees and 119 visible planning hands.
Each visible hand had three structural combatant containers and three
displayed health pairs. The old reader rejected 366 participant observations
on the health-visibility byte and produced zero round candidates.

## Corrected source checks

- Static review of the pinned `818dbe66` installation corroborates current HP
  at `+0xFC`. `CombatantDataControl::UpdateHealth` uses the current HUD cap
  at `+0x1A4`. The resolver's base cap at `+0x100` is a separate field. The
  old visibility offset pointed into current HP.
- The exact reviewed client class now requires both numeric HP fields to
  agree with one visible, root-bound `CombatantControl/BackFrame/Health`
  label. The control pointer, typed record, HUD cap, and pips retain their
  stability checks. An unavailable, ambiguous, or disagreeing label rejects
  that participant. Legacy layouts retain their own visibility flag.
- This build has a different duel-manager slot. The source pins its image size
  and twelve executable bytes at the planning window's manager-load and call
  site. Exact bytes and the computed slot are checked before one manager read.
  The map, shared participant vector, duel ID, phase and round are then checked
  with the original stable rereads. The two derived class names are admitted
  only under the exact current image.
- Static lookup code confirms the manager map layout. The game logs and phase
  handler corroborate the round at `+0xC0` and the phase at `+0xC4`. The pip
  accessor at `+0x48` dispatches to a virtual function that indexes the school
  bytes at `+0x52` through `+0x58`. The existing contiguous pip decoder stays in
  place. These are source-layout candidates.

The recording retains structural labels and rejections, so it can seed replay
fixtures. It has no raw participant or duel object bytes. The fixture that uses
the recorded `5,864/16,200` HP pair separates the HUD cap from the resolver cap
and exercises a mismatch and a missing label. The round fixture checks the
current build's class variants and rejects the same variants without that pin.

The offline suites passed 4,486 native checks and 125 Python checks spanning
combatants, duel correlation and the UI tree. The worker hashes, Python syntax,
and formatting checks passed. Receipts are under `.local/w101-team-up-recognition-01/`.

## Live observation

The corrected observer attached to the selected client, published 20 trees and
80 loading samples, restored its hook and disconnected with exit 0. The window
did not show an open planning hand during those samples. The run exercised
attachment and cleanup. The combatant and round data paths still need an open
hand for comparison. See `current-combat-observation.json` and
`observation-command.json`. No game input or focus changes were sent.

## Offline audit (2026-11-24)

Checked against the real source and evidence instead of trusting the prose:

- Confirmed at this report's own commit `ad26f304`: 4,486 native checks
  (`native-full.trx` `total="4486"`); 125 Python checks exactly
  (`test_w101_combat_reader.py`=23 + `test_w101_duel_reader.py`=15 +
  `test_w101_ui_tree.py`=87 test methods at that commit); the live-observation
  sentence verbatim-matches `current-combat-observation.json`'s receipt
  message; and the `5,864/16,200` HP pair, `+0xFC` current HP, `+0x100`
  resolver cap and `+0x1A4` HUD cap all match
  `test_w101_combat_reader.py:162-219` exactly, including the mismatch and
  missing-label fixtures the paragraph describes. Round `+0xC0`/phase `+0xC4`
  match `w101_duel_reader.py`'s `address + 192` two-int32 unpack exactly
  (192 decimal = 0xC0).
- **Discrepancy:** "the school bytes at `+0x52` through `+0x58`" (pip-accessor
  paragraph) contradicts this same pinned `818dbe66` build's own
  already-recovered layout. `docs/coordination/results/DECOMPILE-AUDIT-01.md`
  (lines 97-98) and `W101-COMBAT-LAYOUT-GATE1-818DBE66-01.md` (lines 41-43,
  160-161) both state `schoolPips[7]` sits at `+0x48` with the struct ending
  at `0x52` for this build, and explicitly flag `+0x52` as the old deimos
  ordering that "does not hold here" ("schools@+0x48, not +0x52, must be a
  named test"). `+0x52` is past the end of this build's `PipState`, not the
  school-byte range. This paragraph's school-byte offset should be corrected
  to `+0x48` through `+0x4E`, or re-derived, before being treated as
  evidenced.
- **Unverified:** the opening paragraph's capture statistics (296 UI trees,
  119 visible planning hands, three containers/health pairs per hand, 366
  rejected participant observations) cite no file, and no matching evidence
  was found under `.local/w101-team-up-recognition-01/` or elsewhere in the
  repository — that directory's only capture is the 20-tree/80-sample live
  re-observation already covered above, not a 296-tree saved recording.
  Treat these four numbers as unconfirmed until the original capture artifact
  is located or re-attached.
- The "twelve executable bytes" duel-manager image-size pin and the manager
  map/vector/duel-ID structural claims were not found in any committed
  Python, C#, or Rust source, so they could not be checked against code; the
  report itself already marks this section "source-layout candidates," so no
  correction is made, only this note that it remains code-unverifiable.
