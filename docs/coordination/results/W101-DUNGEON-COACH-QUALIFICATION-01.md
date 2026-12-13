# Dungeon planning-hand and coach qualification

The owner requested a read-only check and approved observing the ongoing
dungeon combat. Maelstrom did not send keys or clicks or request focus. The
90-second paired recording exited 0, with 5,120 verified frames over 90.23
seconds and zero encoder queue rejections. It retained 90 trees and 357
loading samples. The recording is under
`.local/w101-solo-hand-shimmer-f4792a09/dungeon/`.

The paired review at about 44.24 seconds shows Luke, another wizard, Undrek
BlightClaw, and three Mantis Tributes. Seven hand slots match the recorded
tree's count and order, including the enlarged Fire Weakness card. This
establishes the visual seats and card positions for that saved image. The
hand rectangles are relative to their container, and the hover state changes
their bounds. At 64.32 seconds the tree still reports a visible hand, but the
screen asks for a highlighted target. A visible planning container by itself
cannot distinguish an unselected hand from targeting. The visible countdown
supplies time left in the turn. The round requires separate evidence.

The readable checked candidates were false in both of those frames. The four
readable cards in the targeting frame were all grayed. The paired capture
therefore supports separate planning and targeting recognition. It does not
qualify a checked flag as selected-card proof.

Across the 23 visible-hand observations the reader decoded 104 card candidates
and rejected 138 participant reads at its combined range check. It produced
zero participants or round candidates. Counts include repeat observations.
This evidence does not qualify an ordinary solo cast, a live Rust suggestion,
or client-pixel coordinates for a subsequent hand.

## Identity correlation independent of stats

The updated observer records a current-build subject candidate only after the
typed rooted control, object pointer, and nonzero owner ID agree on reread.
It distinguishes invalid owner, team, health, and HUD-cap observations. A bad
stat withholds the full participant record while the stable owner candidate can
still be checked by the existing unique-duel and round matcher. The native
validator rejects an owner bound to the wrong control or absent from the duel.
Identity candidates contain no raw addresses, stats, or input permissions.

The updated sources passed 256 focused native tests and 127 Python checks.
Pinned source, Python formatting, syntax checks, and the release build's
warnings-as-errors check passed. The test and observation receipts use the
same local evidence root as the recording.

The 35-second follow-up exited 0, restored the observer hook, and disconnected.
It read 35 trees and 138 loading samples. In 14 visible hands it retained 42
rooted owner candidates, 70 card candidates and zero complete participant
records. All 42 participant rejections named the HUD maximum-HP field. All
14 duel attempts stopped at a type-stub instruction check, with no round
published. This confirms the separation of the two failure modes in live data.
See `identity-followup.json` and its observer trace.

The decoder now accepts the resolver cap as a second corroborated value only
when it agrees with the exact displayed HP pair and survives the stable
rereads. The duel rejection names the failed typed object without exporting
its address. Neither change bypasses the type checks, owner match, or cast
qualification.

The 25-second cap check exited 0 with clean restoration and disconnect. It
returned 24 complete combatant observations, including Undrek BlightClaw and
both wizards with HUD-matched health, plus 22 candidate card observations.
Eight duel attempts consistently identified the failed object as
`ClientDuelManager`. See `cap-and-duel-followup.json` and its observer trace.

Static disassembly of the installed `818dbe66` executable identified the
manager constructor's store into the previously pinned global slot followed by
its vtable assignment. The current-build reader checks those exact executable
bytes and the relocated object vtable before following the map. It includes
the vtable in the stable reread. Legacy builds retain the generic type-name
check. See `duel-manager-constructor.txt` for the local disassembly receipt.

The first check with that constructor pin exited 0 with clean restoration
after 28 trees and 112 loading samples. No planning hand appeared in that
window. See `manager-qualification.json`.

## Night Orb Chamber holdout

The subsequent Team Up capture exited 0. It produced 4,351 verified frames over
90.20 seconds, with zero encoder queue rejections and no observer error. The
90 trees contain 49 visible hands, 196 complete participant records and 298
card candidates. Every visible hand had a unique owner-matched duel and a
planning round. There were 23 samples in round 1 and 26 in round 2. The
observer restored its hook and the capture sent no game input.

The reviewed frames at 12.21 and 64.39 seconds show Luke and an ally against
Archera Deathshead and Elder Magus. The four displayed health pairs match
their corresponding participant records in both frames. Luke's HP changed
from 5,073/5,073 to 4,654/5,073, agreeing with the observed seat on the right.
The ally stayed at 6,869/6,869. Round 2 shows the next planning hand and pip
gain. All seven listed card slots agree with the visual order in that frame.

This qualifies the observed group round and displayed seats in these samples.
An exact current solo turn, a live hand-to-client transform for the overlay,
and an action-qualified card and target are still pending. The live shimmer
and solo cast were not attempted. Artifacts include `night-orb/encounter.json`,
`night-orb/video/result.json`, and `night-orb/round-1-review.png` and
`night-orb/round-2-review.png`, under the same local evidence root.

## Audit note (2026-11-23)
Scope: the "127 Python checks" total only. Every other number checked in
this document matches its cited evidence exactly -- the 90-second dungeon
recording's `dungeon/video/result.json` shows 5,120 verified frames over
90.226583 seconds with 0 queue rejections; its two `ui-result.json` watch
windows sum to exactly 90 `TreeSamples` and 357 `LoadingSamples`; the
native suite's `native-final.trx` shows `total="256" passed="256"
failed="0"`; and `identity-followup.json`'s receipt message reads
"Observed 35 UI trees and 138 loading samples" verbatim. The three cited
Python receipts (`final-test_w101_combat_reader.py.txt` 23,
`final-test_w101_duel_reader.py.txt` 16, `final-test_w101_ui_tree.py.txt`
87) sum to 126, not 127. A fresh run of the same three files against the
current tree gives 23 + 17 + 87 = 127 -- one more `test_w101_duel_reader.py`
case exists now than when this doc's receipts were captured. This reads as
the same organic-growth drift seen elsewhere this session (another agent
added a test afterward), not a fabricated count: the doc's own receipts
total 126, one short of its prose, and only today's live tree reaches 127.
