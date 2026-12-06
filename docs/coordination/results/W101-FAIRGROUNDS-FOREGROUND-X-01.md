# Fairgrounds foreground X comparison

November 20, 2026. The `selector-visit-v2` runtime uses the existing tagged foreground keyboard dispatcher for the 40 ms X pulse. It preserves the exact target, shared input lease, countdown, and fresh-image guard. One reassessment of the same Wizard101 window admitted the verified sigil in native Idle at 208.6 ms. The dispatcher accepted one X and confirmed release.

Both post-pulse game frames visibly show the game selector behind an `ATTENTION` dialog that says `You have been disconnected due to inactivity` and offers `RECONNECT` and `QUIT`. The second frame was 139.6 ms old at admission. This verifies the visible response to foreground X in this run. The prior addressed X left three identical sigil frames. The production reader classified the obscured selector as `Unknown`, withheld the close click, and recorded no dismissal or Idle confirmation. The CLI exited 2. No click, reconnect, game choice, or further input occurred. The client was left at the disconnect dialog.

## Verification

- Ran `dotnet test ProjectMaelstrom/ProjectMaelstrom.Tests/ProjectMaelstrom.Tests.csproj -c Release --no-restore -m:1 -p:UseSharedCompilation=false -warnaserror --filter 'FullyQualifiedName~W101Fairgrounds|FullyQualifiedName~MaelstromCliTests|FullyQualifiedName~PetDanceMenuInputTests|FullyQualifiedName~W101MenuRecognitionTests'` with both saved sigil fixtures. Exit 0, 137 passed. Scoped whitespace and analyzer checks exited 0. Receipt `.local/fairgrounds-frame-optimized-01/fairgrounds-foreground-x.trx`.
- `.local/fairgrounds-foreground-x-01/` retains the live CLI receipt, countdown artifacts and all three original window images. `first-post-x.jpg` and `selector-review.jpg` are reduced views of separate post-X frames. The original confirmation BMP SHA-256 is `2a10df8814fd61183b9a200305aa4ea5b1a229138e4ab2d12cb58dc27ce74d7c`.

Replay the retained disconnect frames to distinguish a modal from a usable selector. Current-client dismissal and return to native Idle require a connected game with an unobscured selector.
