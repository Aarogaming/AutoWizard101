# Recognizing artwork in saved combat hands

Run the Release executable with `--review-hand-art <saved-frame.png> <new-report.json>`. Each row locates the inner illustration in source-frame pixels and reports a visual spell name, color appearance, enlargement and template similarity. Multiple copies can appear in one hand. The deck illustration serves as a scale reference. When it is obscured, a smaller recognized card can supply evidence of enlargement. With insufficient scale evidence, hover appearance stays uncertain.

The template pack contains five spell names and a deck reference. The Pixie and Reshuffle examples include gray and colored artwork from the Twoface encounter. Shape matching uses grayscale first, then measures saturation on the original pixels. Similarity is a correlation score. All results leave playability unknown. A coach still needs independent evidence for the card instance, turn and cast legality.

## Saved-fight results

| Recording | Observed result |
| --- | --- |
| Twoface, 13 annotated frames | 36 of 37 annotated card appearances located, previously 32. No extra matches in the comparison. Immolate at 2:53 was missed. Calibration includes frames from this encounter. |
| Twoface, 5:12 and 5:19 | Both gray Reshuffle and gray Pixie recognized at 5:12. Enlarged gray Reshuffle recognized alongside resting colored Pixie at 5:19. |
| Night Orb, round 1 | Gray Reshuffle located between two separate colored Satyrs. In round 2 the single visible Satyr matched, with size uncertain. |
| Separate full encounter ea10dbc4 | Pixie matched at 250, 300 and 590 seconds in color, then at 599 seconds in gray. These four observations evaluate Pixie specifically. |
| Raid, frame 0682 | Enlarged colored Satyr and gray Reshuffle matched with the deck obscured. This frame helped calibrate the peer-size check. |

Offline receipts are in `.local/battle-prediction-e2e/art-review/`. The Twoface comparison is `final-comparison.json`, Night Orb reports are `native-round-*-review.json`, and the four Pixie reports are `holdout-review-*.json`. The focused suite recorded 12 passes in `art.trx` using the local focused targets file to exclude unrelated quest-travel and Diego test compilation issues. The Release application build passed with warnings treated as errors. Coverage is limited to the reviewed frames and named artwork. Live latency and use in dispatch remain unqualified.

## Follow-up on intermediate artwork sizes

The replay now refines near misses in a small neighborhood and requires correlation of at least 0.90 for a refined result. In the 2:53 frame, Immolate matched at 45 by 35 pixels with correlation 0.957. Using the ordinary 0.82 threshold for the extra sizes also mistook part of Shadow Fiend for Heck Hound at 6:05. The stricter refinement rejected that match. The 13-frame calibration set now returns all 37 annotations without extra matches. Pixie retained the expected identity and appearance in all four separate encounter frames. Final receipts use the prefix `tuned-` in the same local directory.

## Same-capture fallback

Append a reduced width and optional independently observed hand count to the review command. For example, `--review-hand-art raid.png report.json 1280 7` starts with a 1280-wide copy of the original. A missing or mismatched count or uncertain appearance requests the original. When the input is already at or below that width it is reviewed directly. The report identifies the selected source and its pixel dimensions for interpreting artwork bounds. The original command still returns its existing array.

The raid replay returned one name at 1280, then recovered enlarged Satyr and gray Reshuffle from the original. Reshuffle size remained uncertain. In encounter ea10dbc4 at 599 seconds, the 640-wide pass returned zero names and the original recovered gray Pixie, two Immolates and Satyr. Receipts are raid-auto-real.json and pixie-auto-real.json in the replay evidence directory above.

## Archive candidate lookup

Append `--catalog <joined-catalog.json>` to a saved-hand review (optionally after reduced width and expected count). The report includes the catalog journal digest and preserves one observation and candidate list per visible card. Lookup uses the exact localized display name, ignoring case, across spell and treasure records. Each candidate retains its archive member and available decoded fields. An unrecognized name has an empty list. Candidate count alone never identifies the hand instance or its playability. The chosen archive snapshot must be supplied by the caller.

The Twoface 319-second frame produced 11 candidates for gray Reshuffle and six for colored Pixie. A separate encounter at 599 seconds produced six for gray Pixie and 32 for each of two gray Immolates. Receipts are catalog-319.json and catalog-review-599.json in the replay folder. The artwork pack still covers five spell names; this lookup adds candidate metadata to recognized artwork.
