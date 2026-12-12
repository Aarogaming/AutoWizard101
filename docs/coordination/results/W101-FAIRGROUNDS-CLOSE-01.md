# Fairgrounds selector close control

November 20, 2026. The shared screen reader can now look for the red close disc in the fairgrounds selector's footer. The read starts only after the same frame shows the selector footer and multiple game labels. It samples one footer-relative strip at 128 × 64 pixels. A single rounded red region must contain a contrasting diagonal X before the reader returns image-local bounds. Missing or ambiguous matches yield no close control. OCR text by itself supplies no close location.

The owner's screenshot established the control's appearance and position relative to the footer. The original file was unavailable for replay, so the position, shape, and color tolerances are calibrated only against synthetic controls. Tests exercise two resolutions, changed placement, lookalikes, multiple matches, and the same-image selector gate. The saved Bastion sigil frame remains a regression for entry recognition. The live runtime still needs to pass these bounds through the existing owned click and countdown path, and a current-game trial must independently verify dismissal and native Idle.

## Verification

- With `MAELSTROM_FAIRGROUNDS_REPLAY_FRAME` set to the retained Bastion sigil PNG, ran `dotnet test ProjectMaelstrom/ProjectMaelstrom.Tests/ProjectMaelstrom.Tests.csproj -c Release --no-restore -m:1 -p:UseSharedCompilation=false -warnaserror --filter 'FullyQualifiedName~W101Fairgrounds|FullyQualifiedName~W101MenuRecognitionTests|FullyQualifiedName~W101RoutineIdleTests'`. Exit 0, 67 passed including nine close-control cases. Receipt `.local/bastion-observe-4c42046f/fairgrounds-close-01.trx`.
- Scoped whitespace formatting, whitespace verification, and analyzer verification exited 0.

No live input, focus change, application launch, or installation occurred.
