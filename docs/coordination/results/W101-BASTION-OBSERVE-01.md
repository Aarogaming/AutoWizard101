# Fairgrounds sigil start observation

On November 20, 2026, the window-only capture showed `YOU ARE IDLE` and the `MINI GAME SIGIL` interaction prompt together. The prompt offered `X` or a mouse click to play. Zarina the Stonestepper was visible, consistent with the owner's Bastion description. The clip did not independently resolve the zone name. The HUD also showed `Find Iron Butterfly in Kondha Desert`, which identifies the tracked objective and describes a different destination.

## Evidence

- `--cli windows` exited 0. The matching window was `WizardGraphicalClient`, PID `32536`, handle `1245119910`, start ticks `639307337835562060`. Inventory is retained at `.local/iron-butterfly-work/windows-heartbeat-0ca626d72eb24b819713172a05058bac.json`.
- `--verify-external-video-only 1245119910 .local/bastion-observe-4c42046f 2` exited 0. The receipt reports a completed 2544 × 1372 capture and two verified output frames. This stationary sample does not measure gameplay frame rate.
- `.local/bastion-observe-4c42046f/review-960.jpg` is a reduced review frame. The source `capture.mp4` SHA-256 is `6eb73831543bed68af22b6566c3a9eae997495bf490a617f5babab92771a0c97`. The capture directory retains the result and timestamp records.

The game stayed in the observed native Idle state. No input or focus change was requested. The minigame selector, Conjuration board, and round outcomes remain untested by this check. A follow-up collection should reverify the target and prompt, open the selector through the shared input owner and countdown, and collect preview, card flip, and result frames before training or evaluating a recognizer.
