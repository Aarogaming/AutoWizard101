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

## Wild Blade recognition experiment

Two Night Orb training exemplars cover the enlarged and resting illustration. The source pixels in paired-night-4274.png were x=1198..1302, y=631..709; paired-night-4228.png supplied x=1142..1193, y=666..704. Both become 44 by 33 reference images. Native review found Wild Blade and one catalog candidate on the enlarged training frame. Its hover state remained uncertain.

The experiment fits a small regularized linear classifier on 16 by 12 grayscale descriptors. Training augments scale and translation; comparison with an exemplar can reject the highest-ranked name. No model downloads or new runtime dependencies were used. The other spell classes reuse prior pack templates. The encounter split qualifies the Wild Blade experiment only.

Replay command from the repository root:

    python tools/replay_wild_blade.py .local/battle-prediction-e2e/overlay/receipt.json ProjectMaelstrom/ProjectMaelstrom/Resources/Templates/CombatHandArt <new-report.json>

Seven original Twoface captures were checked against their saved hashes. With hand-reader rectangles from those exact frames, predictions recovered all four Wild Blade occurrences across 35 available rectangles, with zero extra Wild Blade calls. Among the remaining rectangles the classifier named two Satyrs and abstained on the rest. Reference names are joined after inference. A second check included all seven slot centers plus the deck back per frame: 4/4 positives and zero Wild Blade calls on the other 52 crops. The positives show nearly identical resting artwork in the same slot. They do not establish coverage across four independent layouts, gray Wild Blade, or unseen UI scales.

Before enrollment the native scan could not name Wild Blade. Adding either one or both exemplars did not recover the four small held-out cards in a native full-frame scan. We kept the native thresholds. Crop classification took about 3 ms median per annotated eight-crop hand, with image loading and rectangle detection excluded. Final native catalog review took about 2.7 s per frame including process startup and catalog loading. These timings measure different operations. The classifier remains an offline prototype; there is no live coach or input connection. Receipts are under .local/battle-prediction-e2e/wild-blade-trial (geometry.json, before/after/final files, hover-catalog.json).

## Whole-hand Wild Blade replay and hover continuity

The additional resting exemplar is a 27 by 20 crop of a single Twoface development frame, scaled to pack dimensions. The native reviewer now finds Wild Blade in the four small original hands it previously missed, including the enrollment hand; three original negative controls produced no Wild Blade match. It also found the card in four previously unused 2544 by 1372 duel frames. Native checks and the experimental classifier are separate measurements.

The offline experiment locates candidates anywhere in the planning band, ranks the artwork with the compact classifier and deduplicates overlapping detections. Ground-truth boxes are used for scoring. The pack for training is frozen by hash and excludes the newly published exemplar, which is supplied separately from its development crop. An initial development check mislabeled a region in the Shadow Fiend hand. Requiring 0.70 correlation for naming while retaining 0.66 for locating removed this error before the final split.

| Final replay | Inputs | Search rounds | Target present | Located | Correctly named | Extra Wild Blade calls |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Development | 19 source frames | 228 | 36 | 36 | 36 | 0 |
| Separate recordings | 8 positive duel frames, 8 raid and 5 animation controls | 252 | 96 | 96 | 96 | 0 |
| Controlled card movement on the 8 positive duel frames | Five destination slots, three card sizes, alternating dimming | 120 | 120 | 120 | 120 | 0 |

The 600 rounds reuse 40 source images plus one separate teaching image. Most of the 600 are transformed views. The positive holdout recording shows a repeated layout. Synthetic dimming and enlargement do not demonstrate natural gray Wild Blade recognition or sweeping in a new fight.

For the real Night Orb hover sweep, sequential decode began at video frame 4140 and ended at 4275. Excluding the two enrollment indices left 134 frames, 73 distinct detected crop hashes. All 134 detections were on Wild Blade in a visual audit of their crops. Five-frame position interpolation initially marked 4227 wrong. The actual sequentially decoded frame shows that the card briefly shifted farther than the interpolation and that its predicted center was inside it. This continuity check uses the training encounter. Seeking straight to a single index in this video can yield different pixels from sequential decoding.

Replay from the repository root using tools/benchmark_spell_search.py with arguments manifest, new output path, split, count. Use tools/fixtures/combat/wild-blade-search.json as the manifest. Run development 12, holdout 12 and holdout 15 --relocate. Local evidence is in .local/battle-prediction-e2e/wild-blade-trial: development-228.json, holdout-252.json, relocate-120.json, night-hover-continuity.json, night-hover-adjudication.json and night-predictions.jpg. The replay measures recognition of one spell. Cast legality, live latency, and other spell identities are outside these scores.

### Independent natural gray transition

A separate paired-combat coaching recording supplied a genuine transition. Its SHA-256 is d925ea5145044ce5f7e277c16a0ad5efb7ed86d5da7b89ea0ba16d5c51376ffd. Beginning at decoded frame 15640, 84 consecutive frames through 15723 show Wild Blade turning gray while neighboring Sun Serpent is enlarged and selected. The frozen whole-hand search returned exactly one detection per frame. Reviewing all 84 detected crops confirmed Wild Blade throughout. The native reviewer separately named Wild Blade at 15640 (colored), 15664 (appearance uncertain), and 15711 (gray-looking). Playability remained unknown. The 84 observations represent one transition.

Local receipts in the same replay folder are independent-gray-series.json, genuine-detected-art.jpg and genuine-15640/15664/15711.json. qualification-digests.json identifies the combined evidence. The final runnable benchmark independently reproduced the three scenario totals. Combined scope: 600 replay scenarios plus 218 consecutive-frame observations across two hover/selection sequences.

### Repairing symbolic localization keys

The importer formerly accepted only eight-digit localization keys. The saved English table also contains named keys, including Spells_Fireblade for the title and Spell_Fireblade for the description. Exact, case-sensitive suffix lookup in the original namespace now supports both forms. Rejoining the 18,290 saved records against matching journal and language table hashes filled 829 display names and 1,183 descriptions without changing an existing non-null value. Fireblade now returns 13 spell records and one treasure record; spell records include encounter-specific variants. Native artwork identity and catalog membership still cannot determine which copy Luke can cast. The corrected offline catalog is .local/battle-prediction-e2e/wild-blade-trial/catalog-named-keys.json. The original historical catalog is preserved. All 13 importer tests passed.
