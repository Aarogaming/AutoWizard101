# Dueling Diego opening jump

The existing Diego work covers an opening capture, a reviewed four-pose pack,
barrel tracking, guided recording, and a native pixel reader for Diego's cape.
Prior saved-frame replay confirmed six landings and withheld an interrupted
jump. The automatic combat inputs are still pending.

`--cli fairgrounds-visit --diego-jump-trial` uses the normal Fairgrounds
countdown, board verification and window ownership. On the calibrated
2544 × 1372 layout it requests REAL frames at 60 Hz and reads the existing
150 × 354 marker crop. Three consecutive grounded pose readings admit a
single Space pulse. The landing verifier uses captures after that pulse and
requires a confirmed release before reporting a verified jump. The enclosing
visit closes the recognized panel and independently verifies native Idle.
The trial does not evaluate barrel clearance, attacks, rewards, or whole-game
completion.

The live opening capture saved 55 frames and returned to native Idle.
Its first ten saved images contained a cape marker within the existing
ground tolerance. Evidence and the test build are under
`.local/diego-attempt-20261125-034403/`.

The jump trial sent and released one Space pulse in 95.9 ms. It retained
147 source-clock pose readings. Diego's marker moved about 54 pixels above
the calibrated ground in the normalized viewport and returned to the
ground band about one second after the press. The live run verified Idle.
Its landing verifier withheld the outcome because some consecutive crops
were identical.

The corrected verifier ignores a short repeated image without counting it
toward the three required distinct ground frames. It still resets on a
long gap or missing marker. Replay of the same live capture confirms the
landing at 1,042.7 ms. Replay of the earlier guided evidence reproduced six
confirmations and withheld the interrupted jump. No barrel clear or attack
was attempted.

The live visit receipt is `jump.json` under that evidence folder. The
pose and key-release packet is
`data/operations/c0c6d9bf556742c0bcfd319101179b15/diego-opening-jump.json`.

All 294 focused native checks passed before the live jump. All 4,880 native
checks passed after the verifier update with the actual live pose replay
enabled. Scoped whitespace and analyzer checks passed. The full receipt is
`diego-opening-jump-replay-full.trx` in the evidence folder.

## Live holdout

The corrected verifier passed a second visit on the same calibrated layout.
Maelstrom released Space after 90.5 ms. The capture showed an airborne pose
65.1 ms after the press and confirmed the landing at 1,031.6 ms. The 64 pose
samples had a median frame interval of 16.7 ms and a maximum of 22.2 ms. The
outer visit exited successfully and verified native Idle at the sigil.
The receipt is `holdout-035836/jump.json` in the evidence folder.

The saved spaced-barrel replay identifies the first group and the separate
barrel together in two frames about 100 ms apart. By the first confirmed
grouping, only 4 pixels separated Diego's box from the nearest barrel in the
reduced view. That grouping supplies the obstacle order. The current
recognizer needs earlier near-barrel tracking before it can supply the
forward-jump trigger. Timing the stationary jump establishes the response
measurement, while barrel clearance still needs its own live evidence.
