# Live Iron Butterflies journal check

The user authorized only the character and quest menu keys. Movement and
pickup remained with the user. The bounded Maelstrom command used the exact
Wizard101 window and the local Luke SkyWalker Fire profile.

The first attempt stopped before sending any keys because full-frame OCR did
not confirm the visible Find objective. The retained receipt under
`.local/iron-butterfly-work/journal-live-2705d9e6` has zero dispatch receipts.
A read-only window check showed **Find Iron Butterfly in Kondha Desert** on
the native Idle screen at the Mutation Chamber B sigil. The visible character
name agreed with the stored profile. That name alone did not verify the school.

The source update uses the same cropped HUD reader for journal admission and
pointer follow mode. It scales from window dimensions and separates bright
yellow HUD text from the surrounding scene. A subsequent journal run can retain
the images, OCR text and dispatch receipts at each transition.

At 1440p with Tiny UI, one later HUD read recognized the item but transcribed
the area as `KondPxa Desert`. An adjusted view was also partly unreadable.
Those runs stopped before their first key. See the retained
`journal-live-1f93505f` and `journal-live-f9eecaae` folders. Another attempt
was cancelled by the test wrapper while waiting for focus. The shared control
scope already pauses its active budget for up to five minutes of focus waiting.
The journal routine now waits at released checkpoints and shows a fresh
countdown before acquiring another observation.

A direct desktop diagnostic sent **C** and visibly opened **Monstrology Tome**.
That did not verify the wizard. Q was withheld, and no pickup or live pointer
bearing was observed. The desktop key was sent without a fresh hands-off
acknowledgment and interrupted the owner’s typing. Future live checks use the
shared Maelstrom owner and countdown, with a notification and a fresh quiet
window whenever the owner is interacting with the desktop.

## Optional read recovery

`--recover-quest-read` enables a bounded sequence on the journal command.
It tries **N**, pauses for a fresh observation, and pairs it with **N** after
confirming the overlay. If the restored world view is unreadable, it may send
one 60 ms **A** turn and repeat the confirmed **N** pair once. Uncertain
world, overlay, focus, ownership, or release checks stop the sequence. The
new camera angle is a recovery attempt, never a pickup or progress receipt.
The exact N overlay and C-to-character-tab path still need live qualification.

## Saved Tiny HUD replay

Both retained 2544×1372 preflight frames show the Kondha Desert objective
above a nearby location label. The original live OCR did not resolve the area
in either frame. The HUD reader now tries narrow low and raised tracker bands
when its normal crop cannot match a catalog area. The same fallback serves
the pointer and the journal preflight. It keeps exact catalog matching.

Set `MAELSTROM_FIND_REPLAY_ROOT` to the full `.local/iron-butterfly-work` path
and run `dotnet test` with filter `FullyQualifiedName~W101FindPointerTests`.
The warnings-as-errors run passed 19 tests. Its
`heartbeat-hud-replay.trx` receipt prints a Kondha Desert match for each of
the two named recordings. Formatting and analyzer checks also passed.
The input was saved screenshots. No game, overlay placement, menu dispatch,
position, or pickup was tested during the replay.

## Inactivity disconnect gate

On November 20, the journal workflow adopted the shared inactivity dialog reader.
It checks each frame before dispatching C, Q, N, or A, including optional map
recovery, and checks the result before crediting a journal read. It reuses the
OCR text from a frame already read, retains the first disconnect frame with
the operation receipt, and ends with an explicit disconnect status. This
guard has no reconnect action. [Disconnect evidence](W101-DISCONNECT-DIALOG-01.md)

Set `MAELSTROM_DISCONNECT_REPLAY_ROOT` to the saved fairgrounds operation folder
and `MAELSTROM_FIND_REPLAY_ROOT` to the Find evidence directory. The scoped
warnings-as-errors `dotnet test` filter
`FullyQualifiedName~W101DisconnectDialogTests|FullyQualifiedName~W101FindPointerTests|FullyQualifiedName~W101ModuleInputTests|FullyQualifiedName~MaelstromCliTests`
passed all 110 cases. Both captured disconnect frames and both Tiny HUD frames
were replayed. Formatting and analyzer checks passed. Receipt
`.local/iron-butterfly-work/journal-disconnect-verified.trx`. No live inputs
were sent. The character tab, wizard identity, and journal outcome still need
a connected-client trial.

## Character school label replay

The two distinct 1282 × 759 character-panel captures in
`.local/w101-cycle-06/live-data/operations/` show the character's name, level,
and yellow school title. The standard OCR pass missed the school title in both.
When the general read cannot identify one profile, the journal now looks in a
stripe below the observed `LEVEL` label and uses yellow-text contrast. It imports
only a recognized school title. The existing name and school checks, including
the requirement for a unique profile on two fresh frames, still apply.

Both captures now identify the correct school among same-name profiles in
replay. The wrong-school and duplicate-profile checks both withhold a match.
The warnings-as-errors native filter
`FullyQualifiedName~W101FindPointerTests|FullyQualifiedName~CharacterSwitchTests|FullyQualifiedName~W101DisconnectDialogTests`
passed all 67 cases with the identity, HUD, and disconnect fixtures enabled.
Set `MAELSTROM_JOURNAL_IDENTITY_REPLAY_ROOT` to the operations directory above
to repeat the identity cases. Receipt `.local/iron-butterfly-work/journal-identity-verified.trx`.
Scoped formatting and analyzers passed. No desktop actions occurred. The live
C binding and journal outcome remain unverified.

The workstream and encoding checks passed. The strict claim evidence check
flagged five release claims attached to concurrent edits outside this task's
owned paths.

## Map recovery ambiguity

The recovery classifier now treats a lone `Map` label as ambiguous. A complete
`Zone Map` or `World Map` label remains a candidate for the open-map phase.
Known conflicting panels such as Monstrology Tome, the quest journal, and the
Crown Shop block recovery even when the Find objective is readable underneath.
After a verified map close and turn, a fresh readable world view can end recovery
without another N pair. Unreadable or ambiguous views still withhold further keys.

The scoped warnings-as-errors filter
`FullyQualifiedName~W101FindPointerTests|FullyQualifiedName~W101ModuleInputTests`
passed 62 cases with the saved HUD and identity fixtures enabled. Receipt
`.local/iron-butterfly-work/journal-map-recovery-verified.trx`. Scoped format and
analyzer checks passed. Map states and branch decisions used synthetic inputs.
No saved open-map image was available, so the current N binding and map titles
still need a connected-client trial. No game inputs were sent.

## Character-panel close verification

The journal now requires a visible Find objective and withholds Q when the
post-C frame still contains the verified wizard's name and a level header.
The school title remains necessary to establish identity. It can be absent
or unreadable when detecting that the character panel may still be open. The
close check reuses the same frame and OCR result already used for the disconnect
check.

Both saved character panels block Q when paired with a synthetic readable HUD
line. Both saved Tiny HUD frames pass the post-C classifier in replay. The
warnings-as-errors filter
`FullyQualifiedName~W101FindPointerTests|FullyQualifiedName~W101ModuleInputTests|FullyQualifiedName~CharacterSwitchTests`
passed all 94 tests with both fixture directories enabled. Scoped formatting
and analyzers passed. Receipt
`.local/iron-butterfly-work/journal-character-closed-verified.trx`. No inputs were
sent, and the live C-to-Q transition remains unverified.

## Find HUD grammar at journal entry

The journal preflight now checks its HUD text with the shared Find parser and
requires a catalog item or title. A progress counter without an area, an
invalid counter, and a compound area fail the gate. A plausible spelling error
in the area can pass the readability gate. The pointer still requires an exact
catalog area before presenting a pin.

Five of seven new synthetic cases failed before the change. Afterward all
133 focused native tests passed, including both retained Tiny HUD frames and
both character-panel fixtures. Scoped formatting and analyzers passed.
Receipts `.local/iron-butterfly-work/journal-hud-grammar-before.trx` and
`.local/iron-butterfly-work/journal-hud-grammar-verified.trx`. Wizard101 was
closed, and no game input was sent.

## Panel check before C and Q

The normal journal path applies the same scene classifier used by optional
map recovery. It examines full-frame labels on the same capture as the HUD
before C and again before Q. A readable Find row underneath Monstrology Tome,
the quest journal, the Crown Shop, or a map title cannot establish a clear
world view. The post-C wizard-header check still applies. The guard adds one
full-frame line OCR pass at each of those two checkpoints when both are reached.

Seven synthetic covered-HUD cases were rejected by both gates. The two
retained Tiny HUDs still classified as clear, and the two retained character
panels continued to block Q with a synthetic readable HUD. All 176 focused tests
passed with the fixtures enabled. Scoped formatting and analyzers passed.
Receipt `.local/iron-butterfly-work/journal-panel-admission-verified.trx`.
The covered-map cases used synthetic labels, and C-to-Q remains unverified live.
Wizard101 was closed and no game input was sent.
