# Party hands in Combat Review

The existing Combat Review job card can now review a saved party hand through the deck scheduler. Its party-hand mode takes the hand and roster, visual card binding, and health-globe reading. The operation pins the three source files and the bundled Rust reviewer, freezes the inputs in its own directory, and runs the same Rust evaluation as direct replay. Existing cards default to the original turn review.

## Recording results

| Offline input | Result through the card |
| --- | --- |
| Night Orb, frame 1589 | Wild Blade instance 4880430 on Luke (1688849862594384). |
| Raid, frames 550 and 610 of the same planning hand | Both recommended Satyr instance 5309800 on teammate 19984723391169603. |
| Raid with the saved participant rows reversed | The same Satyr instance and teammate. |
| Raid with the visual round changed | Withheld advice because the planning observation and binding disagreed. |
| Raid with the other frame's globe | Withheld advice because the image hashes differed. |
| Raid with a duplicated health match | Withheld advice because the local health reading was ambiguous. |

The first three observations are unmodified saved captures. The final four comparisons are deliberate test variations. The scheduled report matched the direct Rust report in all seven comparisons. Each scheduler receipt retained four matching SHA-256 pins, all three snapshot files matched their sources byte for byte, and every recommendation was advisory. A separate truncated globe file returned exit code 1 with one failed operation and no recommendation.

## Reproduction

From the repository root in PowerShell, with the Rust reviewer bundled beside the Release assembly:

```powershell
$app = 'ProjectMaelstrom/ProjectMaelstrom/bin/Release/net9.0-windows10.0.22621.0/ProjectMaelstrom.dll'
$recordings = 'F:/Modlists/AutoWizard101/.local/party-owner-coach-replay'
dotnet $app --replay-party-hand $recordings orb-r1-1589-read.json orb-r1-1589-bind.json orb-r1-1589-globe.json .local/review-orb-new
dotnet $app --replay-party-hand $recordings raid-3-read.json raid-3-binding.json raid-3-yellow.json .local/review-raid-new
```

Use a new output folder for each run. The full comparison and scheduled receipt paths are in `.local/party-review-card-20261128/results.json`. The reviewer SHA-256 was `e3a7f25b27ad04b2064328fc844121f852c0c751c74c4c648da7ac38722be0ad`.

The existing Twoface Fire Dragon turn and three opening hands also ran through `--replay-combat-log`. The report SHA-256 matched the preceding run exactly at `86ec0c65f8fc79039d6d37913d7ba28afa955625538fef08a0efbdf686f4c10d`. The focused Release suite passed 54 tests using the filter `FullyQualifiedName~W101PartyReviewCardTests|FullyQualifiedName~W101BattleCardReplayTests|FullyQualifiedName~JobDeckServiceTests`. The scoped whitespace and analyzer checks both exited 0.

**What this evidence does not prove.** These observations establish offline card and target selection. The desktop and game client were untouched. Live target binding, sending a cast, and observing its effect remain separate qualifications.
