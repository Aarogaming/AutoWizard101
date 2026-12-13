# Fairgrounds capture latency and one X pulse

November 20, 2026. A receipt from the existing countdown-controlled visit confirmed that the sigil was recognized and control was ready, but the frame reached admission at 414.1 ms, beyond the 300 ms freshness limit. The visit sent no input. The fairgrounds runtime now processes the original captured bitmap directly and retains its hash-bound lossless BMP. It releases the capture before dispatch. The shared PNG path remains available to its existing callers, and the input age budget stays at 300 ms.

The next countdown-controlled visit admitted its first frame at 212.0 ms. Maelstrom sent one addressed X pulse and confirmed release. Two independently captured post-pulse frames still showed native Idle and the fairgrounds sigil, with content hashes identical to the pre-pulse frame. The selector did not appear during the observation window. The transport receipt established input delivery to Windows rather than a game response. There were zero clicks, no minigame selection, and no additional Idle input because the last frame already showed native Idle. The CLI exited 2 and released its owner.

## Verification

- Ran `dotnet test ProjectMaelstrom/ProjectMaelstrom.Tests/ProjectMaelstrom.Tests.csproj -c Release --no-restore -m:1 -p:UseSharedCompilation=false -warnaserror --filter 'FullyQualifiedName~W101Fairgrounds|FullyQualifiedName~MaelstromCliTests|FullyQualifiedName~W101ForegroundAdmissionTests|FullyQualifiedName~W101MenuRecognitionTests|FullyQualifiedName~W101ModuleObserverTests'` with both retained sigil fixtures. Exit 0, 146 focused tests passed, including direct-bitmap and saved-image recognition parity. Scoped format and analyzer checks exited 0.
- `.local/fairgrounds-frame-measure-01/` retains the initial 414.1 ms receipt and the test log `fairgrounds-frame-01.trx`. `.local/fairgrounds-frame-optimized-01/` retains the 212.0 ms receipt, countdown artifacts, three game frames of 13,961,526 bytes each, and `final-game.jpg`. The later recognized frame was 180.9 ms old at admission.

These timings are individual live measurements. The next test should compare the existing tagged foreground X transport while the same owner and countdown are in force. Selector opening, dismissal, and full round qualification remain open.
