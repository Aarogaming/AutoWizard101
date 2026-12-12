# Combat coach hand binding

The native review pairs a saved planning tree with a timestamped image from
the same recording. It requires a matching duel, a reviewed wizard owner,
and a complete visual row. The images provide card rectangles. Observed
control rectangles are used to cross-check order and spacing. Enlarged,
partial, or ambiguous rows produce no binding. The pairing allows up to
150 ms of skew on the recording clock. Each result identifies the exact
tree and image by a combined digest.

The bind uses the observed spell instance ID, including when several
instances share a template name. Each box inherits the observed card's
enabled state. The renderer accepts the paired report directly and checks
the result's observation, wizard, caster, encounter, round, and spell
instance before drawing. The reported coordinates apply to the review
image. They carry no input authority.

```text
ProjectMaelstrom.exe --review-w101-coach-hand <tree.json> <paired-frame.png> <reviewed-owner-id> <frame-utc-ticks> <new-report.json>
maelstrom-replay --combat-coach <reviewed-turn-model.json>
ProjectMaelstrom.exe --preview-w101-combat-shimmer <coach-result.json> <binding-report.json> <paired-frame.png> <new-preview.png>
```

## Evidence

- Night Orb Chamber. Three paired round 2 observations each bound all
  seven visible cards, including three separate Colossal instances. The
  Rust evaluator used a manually prepared, two-spell replay model with
  the recorded wizard, pips, health, hand instances, and round. It
  returned Wild Blade, slot five from the right. The resulting preview
  changed 4,384 pixels near that card's edge and preserved its center.
  Rendering that same suggestion against the next binding drew no
  outline. This tests the identity and renderer path. The restricted
  replay model supplies card costs and neutral assumptions for unmodeled
  combat stats.
- Fresh raid observation. The first 45-second capture returned 46 UI trees
  without a planning hand. The 70-second capture on the owner's signal
  recorded 70 UI trees, 3,905 verified video frames, and 34 owner-matched
  planning samples across rounds 2 and 3. Both capture commands exited 0,
  sent no input, and every observer window confirmed hook restoration and
  cleanup. Four saved frame pairs were checked. Two bound all five visible
  slots, including Sharpened Blade copies in slots one and four. Two
  withheld placement because the full visual row was unconfirmed.
- All 4,493 native tests passed, including ten focused hand, binding, and
  renderer checks. The new cases cover repeated spells, shifted slots,
  a changed round, a disabled card, stale pairing, a conflicting row,
  and selection. Whitespace and analyzer checks passed.

Receipts are under `.local/w101-coach-hand-binding-01`, including
`focused.trx`, `native-full.trx`, `replay/preview-commands.json`,
`raid-planning/encounter.json`, and `raid-replay/binding-commands.json`.
The live raid qualified observation and saved frame pairing. Continuous
live turn model construction, display of actual advice, and solo casting
still need qualification. Current evidence does not qualify a full set
of live regular, school, and shadow pip costs or raid-specific rules.

## Offline audit (2026-11-24)

Re-ran this doc's own cited evidence: 4,493/10 native test totals match
`native-full.trx`/`focused.trx` exactly; the 45-second capture's 46 trees
and absent planning hand match `raid/backend/operations/553da299.../`
`ui-result.json` (`TreeSamples: 46`, `PlanningVisible`/`HandVisible:
false`) exactly; the 3,905 verified video frames and ~70-second duration
match `raid-planning/video/result.json` (`verified_video_frames: 3905`,
`verified_video_duration_seconds: 70.18`) exactly; and re-rendering
`replay/frame-01.png` against `same-frame.png` and `frame-02.png`
against `different-frame.png` reproduces the claimed 4,384-pixel diff
(bbox `(1187,641)-(1284,766)`, the card edge) and the zero-pixel "no
outline" case exactly, pixel for pixel.

The 70-second encounter lists two observer windows. The first
(`64aff0c47e5c4701878ec42d0d696926`) contains 60 UI trees and 238
loading samples. The second (`574c502aee604fc0abd3a4baddc821c3`)
contains 10 UI trees and 40 loading samples. The second observer
confirmed cleanup and hook restoration at the recording boundary.

Matching the reviewed wizard from `raid-replay/binding-commands.json`
against each complete visible planning hand confirmed 19 matching
samples in round 2 and 15 in round 3, all in one duel. The saved
visual replay separately bound two five-card hands and withheld two
ambiguous frames. See the two raw `ui-observations.jsonl` streams
under `raid-planning/backend/operations/` and the generated
`raid-planning/aggregate-audit-20261124.json`.
