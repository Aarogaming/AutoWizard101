# Iron Butterflies live observation and pointer tracking

On November 19, 2026, a read-only capture of the single Wizard101 game window
showed **Find Iron Butterfly in The Hive** above the Mutation Chamber B sigil.
A second capture at the same sigil showed **Find Iron Butterfly in Crescent
Beach** with the game's native Idle banner visible. Both text lines resolve to
the existing Iron Butterflies catalog. The screen evidence establishes an
objective change while the wizard stayed at the sigil. No pickup, journal
completion marker, or position reading was visible. No inputs, foreground
activation, game hook, or process-memory read was performed.

## Follow the visible objective

**Follow visible objective in Observe** reads the most recent distinct frame
from the existing Observe workspace at most once per 850 ms. A bounded local
OCR crop covers the visible HUD objective. Two fresh reads pin an area. Another
area of the same quest can cycle through the HUD without moving the pin. An
exact goal-complete message for the pinned area supplies pickup evidence once.
The counter path requires a fresh incomplete reading, then two consistent
complete readings for the same objective and total. An already-complete
counter retires the pin without recording a new pickup. After the cue expires,
the tracker needs two fresh objective reads and starts a new counter baseline.
Pickups are session observations. Current quest-journal checkmark
recognition is still unqualified.

The follow-up native run passed 21 focused tests. The new synthetic regressions
cover opening Observe on an already-complete counter, counting a later pickup
only once, and reacquiring an expired target without carrying over its counter.
Both saved Tiny HUD frames also matched on replay. Formatting and analyzers
passed. Receipt `.local/iron-butterfly-work/heartbeat-find-pickup-proof.trx`.
The counter behavior was tested with synthetic readings, and no live pickup
was observed during this run.

On November 20 the tracker split target freshness from counter freshness. A
readable objective or another objective rotating into view can keep the pin
visible. Only a repeated counter reading refreshes its four-second evidence
window. A later completed counter can retire the pin once the earlier count
has expired, with zero newly credited pickups. Both same-objective and rotation
regressions failed before the fix and passed afterward. The warnings-as-errors
`dotnet test` filter `FullyQualifiedName~W101FindPointerTests` passed all 34
tests with the two retained Tiny HUD frames enabled. Scoped format and analyzer
checks passed. Receipts `.local/iron-butterfly-work/find-counter-rotation-before.trx`
and `.local/iron-butterfly-work/find-counter-rotation-verified.trx`. No live action.

If one frame contains two different numbered readings for the pinned objective,
the tracker now clears its prior progress baseline immediately. The pin stays
visible. Two later agreeing completion readings can retire the pin, but the
discarded baseline cannot establish a pickup. An extra unnumbered copy of the
objective does not hide a conflict between two numbered copies.

Both synthetic conflicts reproduced the old retained counter. The scoped
warnings-as-errors `dotnet test` filter
`FullyQualifiedName~W101FindPointerTests|FullyQualifiedName~W101ModuleInputTests`
then passed all 64 tests with the saved HUD and character-panel fixtures enabled.
Scoped formatting and analyzers passed. Receipts
`.local/iron-butterfly-work/find-counter-conflict-before.trx` and
`.local/iron-butterfly-work/find-counter-conflict-verified.trx`. No live inputs or
pickup observations occurred.

## Optional position input

The overlay can show a rotating direct bearing when **Reveal archive pin** is
enabled and **Position feed** points to a fresh same-zone position file. It
consumes a local JSON snapshot updated atomically by a separately supplied
observer, without launching that observer. The format uses these fields.

| Fields | Meaning |
| --- | --- |
| `schemaVersion` | Set to `1`. |
| `windowHandle`, `processId`, `processStartedUtcTicks` | Exact lifetime of the window selected in Observe. |
| `observedUtcTicks`, `loading` | Reading age must be 750 ms or less and loading must be false. |
| `zone`, `x`, `y`, `z` | Zone identifier and same-frame navigation coordinates. A large altitude difference suppresses the bearing. |
| `headingRadians` | Canonical counterclockwise heading from world +X in `[-π, π]`. |

A stale or foreign sample leaves the archive pin and zone hint available. The
arrow shows a direct bearing without claiming a walkable route. Fresh position
input and multiple-step pickup handling are exercised offline with fixtures.
The current read-only screen check supplied no live XYZ source. The existing
in-client pose observer uses a hook, so it did not run during this check.

On November 20 the snapshot reader was tightened to require every listed field.
Previously a missing coordinate or heading became zero at deserialization,
which could produce a plausible but false bearing. Explicit zero coordinates
and headings still work. Unknown loading continues to suppress the bearing.
The archive pin and zone hint remain available when the bearing is withheld.

All 11 omitted-field fixtures reproduced the acceptance bug before the repair
(`.local/iron-butterfly-work/find-pose-before.trx`). Scoped whitespace and
analyzer verification passed, and the warnings-as-errors `dotnet test` filter
`FullyQualifiedName~W101FindPointerTests` passed all 32 tests afterward, including
the two saved HUD frames, with `MAELSTROM_FIND_REPLAY_ROOT` set to the evidence
directory. Receipt `.local/iron-butterfly-work/find-pose-verified.trx`. No game
inputs, live position collection or installation occurred during this check.

## Wizard-scoped journal visit

The explicit `--cli quest-journal` command accepts the exact selected window,
`--enable-client-observation`, `--enable-module-actions`, and `--selection`
with a wizard profile file or directory. It uses the shared input owner and
visible countdown. It reads the visible Find objective, opens **C**, requires
two fresh readings that uniquely match a stored wizard name and school, closes
**C**, and rechecks the visible objective before sending **Q**. A verified
journal heading admits a read of the visible page and a wizard-bound receipt.
No quest selection, pagination, delivery, or pickup action is sent. The visit
leaves a verified journal page open for review.

This explicit action is separate from passive follow mode. The command was
built and tested offline, with no live **C** or **Q** dispatch in this pass.

The scoped warnings-as-errors native run passed 83 Find pointer, CLI, and
input-guard tests. Formatting, analyzers, project board, and claim checks passed.
Local test receipt `.local/iron-butterfly-work/find-live-02-verified.trx`.

## Shared Find objective facts

The shared quest parser now reports `Find` for bounded `Find <item> in <area>`
text. It preserves the item, area, original objective, and any valid counter
suffix. The existing snapshot and recorded-fact paths can expose that intent as
quest data. Find has no execution key, and its route resolver returns no action,
mode, or next hop. The separate pointer still needs a catalog match and its
own visual evidence before displaying a pin.

Both saved Tiny HUD frames parsed as Find objectives in Kondha Desert. Tests
also exercised the previously observed Hive and Crescent Beach text, a
synthetic counter, recorded-fact projection, and route advice from the same
and different zones. A warnings-as-errors native run across quest intent,
Find replay, deck host, and quest resolution passed all 172 tests. Scoped
formatting and analyzers passed. Receipt
`.local/iron-butterfly-work/find-advisory-intent-verified.trx`.
No live state, movement, or pickup was observed in this pass.

## Observe preview frame identity

The Find pointer now uses the receipt timestamp and capture instance published
with the displayed bitmap. A newer image may still be saving while the old
image is visible. In that interval the old image keeps its original timestamp.
A restarted observer cannot supply the previous observer's bitmap as a fresh
frame, even when it targets the same Wizard101 window.

The offline copy test verified the image and its original timestamp, and
rejected repeated, stale, future, and old-observer frames. All 125 focused
native tests passed with the saved HUD and character-panel fixtures enabled.
Scoped formatting and analyzers passed. Receipt
`.local/iron-butterfly-work/find-preview-source-verified.trx`. No live capture,
desktop input, or pickup was observed.

When the capture instance changes, the pointer also starts a new tracking
session. Pending confirmation, the observed pickup count and completed-area
filtering are scoped to that instance. A result that finishes OCR after its
observer detached is discarded. The offline test completed one area, kept the
state on the original observer, and reacquired the same area after two fresh
reads on a replacement observer. The reset is based on Observe capture identity.
A wizard change inside an uninterrupted capture still needs separate detection.

All 126 focused native tests passed with the retained HUD and character-panel
fixtures enabled. Scoped formatting and analyzers passed. Receipt
`.local/iron-butterfly-work/find-observer-reattach-verified.trx`.

## Counted HUD objectives

The OCR reader and Follow now use the shared quest-intent parser for Find
rows. The first OCR pass can supply an exact catalog area together with a
valid `(current of total)` counter. That avoids the two narrow-band retries
and the selection-footer check on a readable counted frame. Readable
objectives for two distinct areas remain ambiguous. Rotation alone still
cannot count as a pickup, and a malformed counter remains unreadable.

A rendered `1 of 2` objective returned the first OCR pass with no added rows.
Windows OCR read `0` as `O` in a rendered baseline, so a regression test
checks that the parser rejects that substitution. Both retained Tiny HUDs
and all 153 focused native tests passed. Formatting and analyzers passed.
Receipt `.local/iron-butterfly-work/find-counted-hud-shared-parser.trx`.
No live inputs or pickups were observed.

## Conflicting counts on a mixed-area HUD

When two areas appear in one HUD sample, the tracker keeps the existing pin
and checks the counts shown for that area. Conflicting readings clear the
pickup baseline, even if an unnumbered copy is also visible. A later repeated
full count can retire the pin without crediting a pickup from the invalidated
baseline. Counts shown for another area do not resolve the conflict.

Both new mixed-area cases failed before the fix. All 175 focused Find and
quest tests passed afterward with the saved Tiny HUD and character panel
fixtures enabled. Receipts
`.local/iron-butterfly-work/find-multiarea-count-before.trx` and
`.local/iron-butterfly-work/find-multiarea-count-verified.trx`.
Wizard101 was closed and no game input was sent.
