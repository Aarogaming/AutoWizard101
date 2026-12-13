# Wizard101 inactivity disconnect recognition

November 20, 2026. The shared menu reader recognizes the centered inactivity disconnect dialog from its message and either the aligned heading or the two button labels below it. It returns `Disconnected` and no controls. This state takes precedence over a visible Idle banner or selector cues on the covered screen. The fairgrounds visit now records an inactivity-specific stop reason and ends before any subsequent input, whether the dialog was already present or appeared after X.

Both original Wizard101 window BMPs from the [foreground X trial](W101-FAIRGROUNDS-FOREGROUND-X-01.md) replayed as `Disconnected`, with no Selector, Close, Reconnect, or Quit control. Synthetic cases verify dialog context is required and the scheduler sends zero actions when the modal is visible initially and at most the single preceding X when it appears afterward. This pass replayed saved evidence only.

## Verification

- Set `MAELSTROM_DISCONNECT_REPLAY_ROOT` to the prior trial's operation directory containing `after-open.bmp` and `selector-confirmation.bmp`, and set both fairgrounds sigil replay variables to the retained PNGs. Ran `dotnet test ProjectMaelstrom/ProjectMaelstrom.Tests/ProjectMaelstrom.Tests.csproj -c Release --no-restore -m:1 -p:UseSharedCompilation=false -warnaserror --filter 'FullyQualifiedName~W101DisconnectDialogTests|FullyQualifiedName~W101Fairgrounds|FullyQualifiedName~W101MenuRecognitionTests|FullyQualifiedName~PetDancePostGameTests|FullyQualifiedName~ModuleRecognitionTests'`. Exit 0, 96 passed. Receipt `.local/fairgrounds-foreground-x-01/disconnect-dialog-verified.trx`.
- Scoped whitespace formatting, whitespace verification, and analyzer verification exited 0.
- The project board and encoding checks passed. The strict claim evidence check reported three release-claim violations from concurrent uncommitted changes in `docs/INDEX.md` and `crates/maelstrom-fallback/src/maelstrom_bridge.rs`. Both files were outside this task's owned paths.

No desktop, reconnect, or game actions were performed. Selector dismissal, return to native Idle, and the Conjuration board still need connected-client evidence.
