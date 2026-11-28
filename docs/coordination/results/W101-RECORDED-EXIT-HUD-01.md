# Combat recorder exit during quest dialogue

In the saved Kozak Blackheart victory, quest dialogue already covers the experience bar. The previous reader matched the gold dialogue border in the original screenshot, then lost it in three encoded video frames. The spellbook remained visible. MaelstromVision read the centered “VICTORY!” banner in all four images.

The existing recorder now also recognizes the returning spellbook together with one centered, banner-sized victory word. It checks for readable Pass and Flee controls before using this fallback. The spellbook template threshold and the trigger's requirement for three successive overworld observations remain unchanged. The cue feeds only the recorder's scene classification. Battle victory, loot and journal credit still require their own evidence.

## Offline rehearsal

| Saved clip | Frames replayed | Recording started at | Exit confirmed at |
| --- | ---: | ---: | ---: |
| Kozak, calibration | 18 | 1.00 s | 545.37 s |
| Second encounter from the same capture session | 29 | 2.46 s | 1120.90 s |
| First encounter from a different capture session | 29 | 5.43 s | 196.76 s |
| Second encounter from that capture session | 29 | 3.46 s | 696.70 s |

Kozak's previous replay opened the recording and stayed open through the last saved frame. The repaired reader confirmed exit on the third distinct overworld image. Two earlier planning frames still returned unknown with cards covering footer controls. The complete per-frame Kozak manifest therefore retains two mismatches even though the recording started and ended correctly.

The three additional clips came from two continuous game sessions in total across this table. Each additional excerpt sampled the first ten seconds at half-second intervals, one point midway through the fight and the last three seconds at half-second intervals. Each produced one start and one exit, with no early exit on sampled frames. The three frames supporting each exit had different image hashes. Unsampled intervals and live play remain unverified. Sparse pairs of opening frames missed several planning hands. Retaining later frames was necessary to observe two consecutive planning readings.

Kozak uses the saved review manifest's clock. For the other clips, all 87 selected images were decoded a second time and compared pixel for pixel. Each frame's decoder presentation time matched one entry in the recorder's timestamp index within 0.02 ms. Each of the three source clips records a one-to-one mapping between encoded frames and submitted timestamps. The native replay reproduced every original decision on those measured times. The table reports the measured video times for these three clips.

Four modified controls tested the two cues independently, moved the banner outside its region, and overlaid the banner and book on a readable planning hand. None produced an overworld decision. In an additional staged sequence, a saved loading screen interrupted two positive exit frames. The trigger waited for three new positives after loading. The existing Combat Review card independently reproduced the previous Night Orb and raid reports byte for byte through the scheduler and Rust coach.

## Reproduction

- Run `dotnet test ProjectMaelstrom/ProjectMaelstrom.Tests/ProjectMaelstrom.Tests.csproj -c Release --filter FullyQualifiedName~W101AutomaticCombatRecordingTests` for the OCR, layout and temporal regressions. The OCR test uses an artificial banner and the shipped spellbook image.
- Run the Release host with `--replay-w101-recording-trigger <saved-frame-manifest.json> <new-report.json>`. Source recordings are under `F:/Modlists/AutoWizard101/.local/automatic-combat-recorder-20261124/`. Frozen frame manifests, native results and the separate boundary check are in `.local/exit-hud-20261128/`. Run `python .local/exit-hud-20261128/score.py` to verify starts, exits and supporting image hashes. The three `pts-N.json` manifests use the measured times. Each corresponding `pts-bindings-N.json` lists the original submitted timestamps and decoded frame indices.
- The focused Release suite passed 61 tests. Scoped whitespace and analyzer checks passed. The desktop and game client were untouched.
