# Live combat hand shimmer alignment

The bounded alignment check borrows the REAL view from one selected-window
capture. It uses the unselected-hand prompts and Pass, Flee, and Cards labels
to locate the current card row. It verifies individual card edges in the
same frame and records the supported positions by slot from the right.
Images with missing or conflicting planning cues yield no usable hand.

The trial highlights a verified card with the existing gold renderer and an
Alignment label. The visual test supplies positions for later coach binding.
It carries no recommended spell or approved target. The overlay is
click-through and nonactivating. It hides on focus loss, changed geometry,
loss of planning cues, or an observation older than 650 ms. It clears if
the pointer enters the marked card and waits for a new frame before showing
the outline again. This keeps the overlay clear of the enlarged hover
preview. The client and capture bounds are checked before each show. It
uses no input lease, game hook, or window activation request.

```text
ProjectMaelstrom.exe --review-w101-live-hand <saved-frame.png> <new-report.json>
ProjectMaelstrom.exe --test-w101-live-shimmer <window-handle> <pid> <start-ticks> <seconds> <new-output-dir>
```

The first aligned hand crop and its measured rectangles are retained in the
test directory. `alignment.json` records recognized frames, placements,
visible repaint ticks, focus changes, and errors. Those are placement and
window evidence. A live Rust recommendation still needs its fresh duel,
round, caster, and card-instance binding.

## Verification

- Saved Night Orb planning frames matched all seven cards at 2544 × 1372
  and 1280 × 690. The independent Team Up frame matched six of seven. The
  targeting screen produced no positions. The four receipts are named
  `visual-*.json` in `.local/w101-live-shimmer-alignment-01`.
- The first 105-second live alignment trial completed with exit code 0. It
  recognized 28 planning frames with card positions and drew 254 overlay
  updates. It withheld placement on 74 samples without planning cues and
  three samples with inconsistent hand spacing. The first captured hand
  bound seven of seven cards at 2544 × 1372. The user saw the outline close
  to the resting card. They observed that alignment only without hover. The
  trial sent zero game inputs and did not request or take focus. See
  `.local/w101-live-shimmer-alignment-01/live-alignment/alignment.json`
  and `first-placement.json` in that directory.
- The hover-aware build passed all seven focused placement and renderer
  tests, the full 4,490-test native suite, and the whitespace and analyzer
  checks. The full-suite receipt is
  `.local/w101-live-shimmer-alignment-01/native-full.trx`. A 55-second follow-up
  completed with exit code 2. None of its 110 frames had planning cues, so
  there was no display to verify on that pass. See
  `.local/w101-live-shimmer-alignment-01/final-focused.trx` and
  `.local/w101-live-shimmer-alignment-01/hover-alignment/alignment.json`.
