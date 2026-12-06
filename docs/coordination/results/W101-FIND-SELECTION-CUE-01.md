# Character-selection screen cue

November 20, 2026. The shared menu reader recognizes the `Exit`, `Options`, and
`Play` labels in the character-selection footer. It requires the three labels
in order, on the same row, in bounded screen-relative regions. The scene emits
`wizard101.character-selection-visible` with no input controls. It does not
identify the selected wizard.

All three distinct 1282 × 759 frames from the saved character-inspection visit
matched through Windows OCR. They come from one visit. Synthetic annotations at
720p and 1440p also passed and withheld the cue for a lone Play label,
misalignment, an out-of-position label, and duplicate labels. The saved sigil,
Conjuration instructions, and disconnect replays remained in the regression set.

All 81 scoped native tests passed with the retained fixtures enabled. Scoped
formatting and analyzers passed. Set `MAELSTROM_CHARACTER_SELECTION_REPLAY_ROOT`
to `.local/w101-cycle-06/live-data/operations/ef7b2979d738457c8c7a8912aac87d7b`
to run the three recorded cases. Receipt
`.local/iron-butterfly-work/character-selection-vision-verified.trx`.

## Find tracker integration

Follow now checks the footer when it has evidence to clear and the current
frame lacks a recognized Find area. A fresh selection cue clears completed
areas, the observed pickup count, and pending/confirmed objective evidence even
when the Observe capture stays connected. The footer check uses one cropped OCR
pass. The tracker still requires two fresh objective reads to pin the next area.
Late OCR from a replaced capture and stale, future or duplicate frame times
cannot clear the current tracker.

All 107 focused native tests passed with scoped formatting and analyzers.
The cropped reader recognized all three saved selection frames and rejected
both saved Tiny Find HUDs. The tracker test reapplies an area marked complete
before the reset. Receipt
`.local/iron-butterfly-work/find-selection-boundary-verified.trx`.
A live wizard switch, selected-wizard identification, and pickups remain
unverified in this pass. No desktop input or live capture occurred.
