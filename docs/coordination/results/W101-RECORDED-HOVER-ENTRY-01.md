# Recording a planning hand during hover

On three saved fight openings Maelstrom started recording on the second sampled frame. Previously it waited up to 5.43 seconds for readable Pass and Flee labels. A raised Colossal obscured Flee, and the bottom of its illustration could still match the coach's Flee glyph. Using that match alone would have attributed text to a covered control.

The recorder now borrows the coach's reference scale and selection-instruction masks on a cropped center band. The existing two-label OCR check still works. When it misses a footer, the recorder requires a recognizable instruction and either an independently readable footer label or a centered, clock-sized number from 0 to 30. A fragment of the ordinary Select/Discard instruction requires both the clock and a readable footer. For enchantments, either “non-grey spell” or “cast enchantment” identifies the instruction when the other half is covered. These readings describe the scene. The clock is seconds remaining. The Battle card independently establishes the turn, caster, card instance, playability and target.

## Measured replay

Each of the three openings contributed 21 visually reviewed planning frames across its first ten seconds. Each clip also contributed one middle frame and seven frames near its end. Old and new results used identical image hashes and presentation times.

| Source session and clip | Opening frames recognized before → after | Start before → after | Verified exit |
| --- | ---: | ---: | ---: |
| 73b55733, clip 2 | 13 → 21 | 2.461 → 0.456 s | 1120.903 s |
| f8118c6b, clip 1 | 10 → 21 | 5.433 → 0.467 s | 196.763 s |
| f8118c6b, clip 2 | 14 → 21 | 3.456 → 0.478 s | 696.695 s |

The first clip supplied the left-side enchantment mask. The other two clips came from a different session and were also inspected during development. These are retrospective results. Kozak's separate 18-frame replay recovered both previously missed planning hands and kept its verified exit at 545.370 seconds. The sampled animations, transitions and six noncombat menu/world controls produced zero false starts. A saved loading interruption still required three fresh overworld observations. A rescaled and padded 1280×720 opening pair also started on the second frame. It is a synthetic size check. The original recordings are 2544×1372.

## Reproduction

- Run the Release host with `--replay-w101-recording-trigger <saved-manifest.json> <new-report.json>`. The reviewed manifests, native receipts, contact sheets and comparison are under `.local/hover-entry-20261128/`. Original recorded timestamps and the previous reader's results are under `.local/exit-hud-20261128/`. Run `python .local/hover-entry-20261128/summarize.py` to compare them.
- The small tracked fixture `ProjectMaelstrom/ProjectMaelstrom.Tests/TestData/Combat/planning-clock-and-footers.png` contains just the two footer labels and clock from session f8118c6b, clip 1, frame 0, and the “non-grey spell” fragment from session 73b55733, clip 2, frame 283. The right-side phrase uses the existing Night Orb enchantment glyph. Its regression also uses the existing `selection-instructions.png`.
- Run the native tests filtered to `W101AutomaticCombatRecording`, `W101CombatSelectionPrompt`, `W101CombatHandPlacement`, `W101CombatCoachBinding`, `W101CombatRecordingTrigger` and `W101PartyReviewCardTests`. All 44 focused checks passed. The read-only Combat Review card reproduced both the previous Night Orb and raid Rust coach reports byte for byte.

The tests cover sampled saved frames. Live recording, unseen fights, UI scales beyond the tested layouts and continuous coverage between samples remain unverified.
