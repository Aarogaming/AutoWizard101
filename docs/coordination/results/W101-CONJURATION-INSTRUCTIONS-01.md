# Conjuration instructions recognition

November 20, 2026. The shared menu reader recognizes the Conjuration
Concentration title with the `Scores`, `Play` and `Page` labels in an ordered
footer below it. Footer geometry scales from the title. The recognized scene
emits `wizard101.conjuration.instructions-visible`. It supplies no click target
or playable board state. The existing disconnect and selector
checks retain precedence.

The replay uses the single distinct 1282 × 759 Conjuration recording frame,
SHA-256 `c738f117bf34363a32e1652164796ed13397b1e6c658d99e4e54a3813768175d`.
The shared Windows OCR entry point recognized that screen. Annotated cases at
720p and 1440p also recognized the panel and rejected incomplete, misaligned,
and ambiguous footer text. Only the saved page-one artwork was tested.

The saved-frame case failed before the classifier was added. Afterward all 85
focused native tests passed with the retained instructions, sigil and
disconnect fixtures enabled. Scoped formatting and analyzers passed.
Receipts `.local/conjuration-board-receipt-01/conjuration-instructions-before.trx`
and `.local/conjuration-board-receipt-01/conjuration-instructions-verified.trx`.
Wizard101 was closed and no game input was sent. Playable board capture and
current-client entry recognition remain pending.

## Play button appearance

After the instructions text qualifies the scene, the reader checks a small
region around the Play label for the maroon fill and both gold borders seen in
the retained image. A match adds `wizard101.conjuration.play-appearance-visible`.
Text-only frames keep the instructions fact. Enabled state, click bounds, and
the transition into a playable board require separate evidence.

The same saved frame supplied the pixel reference and passed the replay check.
Synthetic tests required both fill and borders and rejected an invalid crop.
All 88 focused native tests passed with the retained instructions, sigil, and
disconnect fixtures enabled. Scoped format and analyzer checks passed. Receipt
`.local/conjuration-board-receipt-01/conjuration-play-pixels-verified.trx`.
Wizard101 was closed and no game inputs were sent.

## Page recognition

The rendered footer reads `(page 1 of 2)`. The ordinary OCR pass recognized the
page label but missed the digits. After the title and ordered footer match, a
single yellow-text OCR crop retries the page number. The reader emits
`wizard101.conjuration.instructions-first-page-visible` or
`wizard101.conjuration.instructions-last-page-visible` when the full indicator
can be read on the footer row. Missing, conflicting or unsupported page text
leaves the instructions scene available without a page fact.

The first page passed on the retained Wizard101 frame, with the Play appearance
fact and zero available controls. The last-page reading was checked using
synthetic OCR annotations at 720p and 1440p. A real page-two frame, the page
controls, and a playable board still need capture. All 88 focused tests passed
with the saved sigil and disconnect frames enabled. Scoped formatting and
analyzers passed. Receipts `.local/conjuration-board-receipt-01/conjuration-page-cue.trx`
and `.local/conjuration-board-receipt-01/conjuration-page-cue-verified.trx`.
Wizard101 was closed and no desktop inputs were sent.

## First-page Next arrow appearance

When the first page is confirmed, the shared reader samples small regions on
both sides of the title. The gray Back face and the red Next face with its gold
mark add `wizard101.conjuration.next-arrow-appearance-visible`. The sample
offsets scale with the recognized title, and the reader still exposes no click
target or page-change action.

The saved first-page frame passed. Synthetic 720p and 1440p checks rejected
missing Back artwork, missing gold on the Next face, and clipped regions. All
90 focused native tests passed, including the retained sigil and disconnect
checks. Scoped formatting and analyzers passed. Receipt
`.local/conjuration-board-receipt-01/conjuration-next-arrow-verified.trx`.
The color check was calibrated on one real frame. A connected-client page
change, page two, and the playable board remain unverified. No input was sent.

## Close button appearance

The shared red-disc matcher now recognizes the Close artwork in a small strip
anchored to the Conjuration title and Play row. The saved frame required a
stricter red mask to separate the disc from the parchment and a small search
around each highlighted diagonal on the shaded X. The instructions scene
emits `wizard101.conjuration.close-appearance-visible` with no click target.
The selector retains its original matching rules.

The initial unmodified glyph check missed the saved button. The adapted check
matched it and rejected synthetic solid discs, plus signs, squares, and an
off-strip X. Synthetic X discs passed at 720p and 1440p. All 96 focused native
tests passed, including the retained sigil and disconnect replays. Scoped
formatting and analyzers passed. Receipt
`.local/conjuration-board-receipt-01/conjuration-close-verified.trx`.
Live dismissal and return to native Idle remain unverified. No input was sent.
