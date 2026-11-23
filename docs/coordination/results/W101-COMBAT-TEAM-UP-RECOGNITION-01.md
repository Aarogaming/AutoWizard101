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
