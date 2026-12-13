# Reading Luke's seven-card solo hand

The read-only Battle recording contained two backend observations of Luke's round 3 hand. The first preceded the first video frame by 951 ms. The second fell within video coverage. Sequentially decoded frame 3 was 4.27 ms earlier than that observation using the recorder's first-frame clock pair. The gap describes the recorded timestamps. The two observations cannot both be treated as paired samples.

## What MaelstromVision recognized

| Screen position, left to right | Visible spell | Appearance | Backend instance in this hand |
| --- | --- | --- | --- |
| 1 | Colossal | Colored | 985559 |
| 2 | Meteor Strike | Gray | Unknown |
| 3 | Meteor Strike | Gray | Unknown |
| 4 | Immolate | Gray | Unknown |
| 5 | Satyr | Gray | 985561 |
| 6 | Meteor Strike | Gray | Unknown |
| 7 | Fire Dragon | Gray | 985569 |

The instance column uses the three individually named spells unique in both observations. In this frame, the control named Card1 corresponded to Fire Dragon at the right edge. Screen order alone cannot identify a control. The three Meteor Strikes are separate visible copies. Their template matches supply a name and location; none supplies a unique instance ID. The isolated artwork search leaves playability unknown for every card.

Before this change the native review identified Immolate and Satyr in this frame. The three added artwork references came from the same recorded frame. Search now covers the integer widths between adjacent scale steps for small illustrations up to 32 pixels wide. This recovered a 26-by-20-pixel Colossal missed by the previous scale steps without lowering the similarity threshold. The catalog now also accepts an exact internal spell name when a localized name is missing. The Colossal row retains its original null localization. Archive variants remain candidates.

## Independent checks

For the three added spell names, the native reviewer found all ten labeled appearances across ten additional source frames, with zero extra calls for these names. The ten appearances were two Meteor Strikes, three Colossals and five Fire Dragons. Returned locations were checked against the illustrated cards and their titles. The set covers Twoface, a raid, an entry duel, a separate hover recording, an animation without a hand, and rounds 1, 10 and 11 of the next recorded encounter. The Twoface Colossal informed the small-scale repair. The three subsequent frames remained withheld during that repair. They supplied two Colossals and a Fire Dragon. The set measures these spell names on the selected frames.

The saved Battle card now retains the Rust reviewer's reason when it withholds advice. Both round 3 observations produced `no-supported-observed-castable-play` with zero dispatches. Luke had two effective pips. Seeing the colored Colossal supplies evidence of an enchantment in his hand. A supported enchantment target and legal follow-up cast still need their own evidence.

The 46 focused native tests passed. Reproduce a frame comparison with `--review-hand-art <frame.png> <new-result.json> --catalog <joined-catalog.json>` and a Battle review with `--replay-battle-card <training-directory> <new-output-directory>`. The local evidence directory is `.local/battle-rescue-checks-20261127/raw-pip-qualification/solo-art-replay/`. It contains the frame and timestamp digests in `alignment.json`, case inputs in `final-cases.json`, all detections in `final-results.json`, verified crops in `independent-calls.jpg` and the scheduler result under `card-replay/`. The saved-frame review has no input path.

The separate one-hour passive watch completed its second encounter with nine observation refreshes, verified exit, video and paired backend evidence. The round 10 and 11 frames above came from that recording. Its receipts are in `../live-recovery/clip-002/clip.json` and `../live-recovery/clip-002/training/encounter.json` relative to the evidence directory.

## Why the coach withheld all 13 rounds

Replaying that second clip through the Battle card returned `no-supported-observed-castable-play` on all 173 planning observations. Of 519 decoded card appearances, 362 were marked as potentially castable and ungrayed. Every one of the 519 lacked a reading for whether the player had already selected it.

For an offline comparison, take the earliest complete planning observation of each round. The 13 originals produced zero recommendations. Changing only the missing selected-state readings to “unselected” produced 13 hypothetical recommendations. This isolates a sufficient change to the evaluator's input in those samples. The recording still needs independent evidence that a card was actually unselected. The Battle card keeps the original unknown values and issued zero inputs. The comparison is in `selection-counterfactual.json`, with per-round inputs identified by window and line number. The existing W101LiveBattleTargetVisuals reader provides a positive cue for selecting a combatant target. Its absence cannot establish an unselected hand. Compare a positive card-choice prompt with combatant and enchantment-targeting prompts in the next calibration.
