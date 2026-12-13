# Training evidence and experiments

Maelstrom can use player-visible capture as the common source across games. Where a game pack has a qualified process adapter, its readings add a separate layer. The original recording remains the reference for what appeared on screen and which inputs were observed.

## Evidence layers

- **Sources.** Retain the original video and frame hashes, input and telemetry tracks, source timestamps, game and build identity when available, and geometry. Reuse identical bytes by their hash. Keep operator annotations as overlays over the source.
- **Comparisons.** Match independently identified anchors to align saved captures. Keep capture size, encoded size, client rectangle, OS DPI and game UI scale as separate facts. An inferred transform carries its supporting anchors and residuals. A matching viewport can suggest a layout hypothesis for another capture. A direct read or controlled confirmation can verify it.
- **Reactions.** Compare separate demonstrations relative to a reviewed cue in each recording. Use the cue-to-press interval, hold time, input sequence and observed result. If the cue appeared between two frames, preserve the latency range. An older state sample supplies its age at input time. The state sample need not be the onset of the cue.
- **Revisions.** Publish a new identifier for a new comparison or experiment. Link its parent and every source by hash. Keep observations, hypotheses, rejected candidates, and verified outcomes available for later review. A Workshop view can combine those layers without altering them. [W3C PROV-O](https://www.w3.org/TR/prov-o/)

## Carry-forward and investigations

| Finding | Treatment |
| --- | --- |
| Unchanged | Carry forward the existing evidence by reference when the scope and validation still apply. Keep its provenance and qualification. |
| Added or changed | Open a hypothesis with the exact difference, source references, expected result, and the next comparable observation or experiment. |
| Apparently removed | Record that the item was missing from the inspected area. Check detection quality and scene coverage. After confirming removal in that scope, append a retirement record and preserve older revisions. |
| Unknown or conflicting | Preserve the disagreement or missing data. Queue a resolving observation when the required capture, test environment, and authorization become available. |

An investigation records the baseline, proposed change, controlled conditions, outcome checks and rollback target before it runs. Evaluate on comparable recordings or a controlled environment. Confirm an apparent improvement using fresh trials. Keep a failed result with the study so a later investigator can distinguish a repeated failure from a new lead. Review internet sources as attributed claims that can suggest experiments. Local observation and controlled outcomes provide runtime evidence. [NIST experimental design](https://itl.nist.gov/div898/handbook/pmd/section3/pmd31.htm) [NIST confirmation runs](https://itl.nist.gov/div898/handbook/pri/section4/pri46.htm)

## Saved-frame alignment

`--align-training-frames <study.json> <evidence-folder>` pairs two saved captures. The study names the game, its two PNG paths and three to eight anchor regions in the reference frame. Each anchor can restrict its search area in the candidate. Maelstrom finds the corresponding templates, fits capture-space scale and offset with the first two anchors, then checks the held-out anchors. It saves the comparison and any missing, ambiguous or shifted anchor hypotheses under the report's SHA-256.

A study can point at a parent revision in the same evidence folder. A rejected candidate preserves the previous aligned comparison. The saved-frame test can establish a geometric mismatch, such as a landmark displaced by 20 pixels. Click effectiveness requires the separately observed action and outcome. The runtime selection remains a separate step with fresh verification of the game, scene, build, target and geometry before a qualified calibration can be used again.

This is the first comparison layer. Reaction overlays across independent sessions, discovery of new controls, investigation dispatch, and active calibration selection still need their own implementation and verification. Use the existing experiment workbench for paired trials and the existing card qualification ledger for execution evidence.
