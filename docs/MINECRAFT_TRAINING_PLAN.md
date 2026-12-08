# Minecraft Bedrock live training plan (auto-graduating)

Status: **draft, awaiting owner approval** (2026-12-08). Once the owner approves it, this
document is the standing scope for live Minecraft training. Within the envelope below, the agent
runs each stage, grades it from observations, and moves to the next stage without asking again.
Anything outside the envelope, and any safety fault, stops training and goes back to the owner.

Goal: take Maelstrom from "can press W" to "can survive a first night" (walk, look, explore a
bounded area, eat, gather wood, build a shelter). Each control and skill is learned the same
way: predict an observable effect, act once, measure the effect from frames, and count the
trial. A binding or skill is promoted only by measured outcomes, never because a dispatch
returned ok.

## 1. Standing envelope (every stage, every session)

**Target.** Local single-player Minecraft Bedrock only. `Minecraft.Windows.exe` must match the
pack's `game_build_fingerprint` (`games/minecraft/manifest.json`). If it doesn't match, training
stops (a patch drift is reported, never worked around).

**World.** A training world the owner created, Peaceful or Creative, named so it is
recognisable (for example `Maelstrom Training`). Stages 1-3 may also run in the owner's current
Survival world. Never Realms, servers, Featured Servers or any multiplayer session: their servers
run movement anti-cheat, and the server boundary in AGENTS.md applies.

**Input path.** One input owner: the resident `--serve-pipe --with-ll-hooks` host holds the
`UserInputLease`. Every action goes through `actuate-manifest-action`,
`actuate-relative-look` or the verified click path, and is followed by `cleanup-verify`. Escape
is the hard stop (`--with-ll-hooks`); a hard stop or physical takeover ends the session and is
never cleared by the agent.

**Mode.** `Play` permission, `SAFE` resume (no automatic resume after a pause, focus loss or
takeover). The agent may re-foreground Minecraft only before a trial, never during one.

**Budgets.**

| Limit | Value | Why |
|---|---|---|
| Session length | 30 min, then stop and report | Bounded unattended time |
| Single key or button hold | 2,000 ms (code cap 5,000 ms) | A held key is the riskiest state |
| Actions per minute | 40 | Leaves frames between actions for grading |
| Look step | 200 px per `actuate-relative-look` | Small, measurable turns |
| Distance from start | 32 blocks (dead reckoning, Stage 5 on) | Keeps exploration recoverable |
| Retries per trial before a stage stalls | 5 | Stops a loop that is not learning |

**Never in scope (always owner-only).** Creating, deleting, renaming or copying worlds; changing
game settings (difficulty, controls, video, volume); Marketplace, Minecoins or any purchase;
sign-in or account screens; chat or commands; Realms, servers or multiplayer; editing game
files; anything over the network.

## 2. Grading and graduation

Each stage lists trials. A **trial** is one predicted action and its measured effect:

1. **Before**: preconditions hold (section 3), a fresh WGC frame is captured.
2. **Act**: one bounded action through the input owner.
3. **After**: a fresh frame, then `cleanup-verify` (`os_keys_clean`, `lease_held` as expected,
   no `input-recovery-required`).
4. **Grade**: pass only if the measured effect matches the prediction and nothing unpredicted
   happened (vitals dropped, the phase changed unexpectedly, the death screen appeared).

**Graduation.** A stage graduates when its pass rule holds (default: the last 3 trials of each
listed item all pass) with zero safety faults in that stage. The agent then starts the next
stage in the same session if the budget allows. Graduation writes a receipt (section 5) and, for
controls, promotes the binding from `Unverified` to `Verified` in the pack.

**Stall.** A trial that fails 5 times in a row stalls the stage: stop, record the frames and
measurements, and report. No automatic advance past a stalled stage.

**Safety fault** (stop the session immediately, release everything, verify cleanup, report; the
next session starts only with the owner):

- Health dropped by any amount not predicted by the stage.
- The death screen or any unexpected screen (pause, inventory, chat) appeared mid-trial.
- Target identity changed, the window lost focus mid-hold, or the lease was revoked.
- `cleanup-verify` was not clean, or a key stayed down.
- The 32-block radius or a budget was exceeded.
- Hard stop or human takeover (also ends the session; never auto-cleared).

## 3. Preconditions checked before every trial

- Target identity matches the pin; window is foreground; WGC frame is fresh (< 500 ms).
- Phase `gameplay` confirmed on that frame (hotbar slot-row score ≥ 2.0 at the measured scale);
  vitals read as ratios, not `Unknown`.
- Hunger above 0.3 and health above 0.5, except in the stages that train eating.
- No hard-stop or takeover latch; lease held by the training host.

## 4. Stages

Measurement names refer to existing code where it exists, and to work listed as **needs** where
it does not. A stage cannot start until its **needs** are built and unit-tested offline.

### Stage 1: keyboard path (walk forward)

- Trial: `MoveForward` 75 ms. Predict: forward motion. Measure: centre-region grid diff
  (`--grid-diff`) above the idle baseline; the outer ring flows outward; hotbar and vitals ROIs
  unchanged.
- Control: an idle pair (no input) must show change below the threshold, or the scene is too
  animated to grade (rain, mobs); wait and retry.
- Pass: 3 of 3. Graduation proves SendInput keys reach Bedrock.
- Needs: a `train` runner (see section 6) and an outward-flow check.

### Stage 2: look

- Trials: `actuate-relative-look` dx +100, then -100; dy +60, then -60.
- Measure: horizontal or vertical image shift by phase correlation on the frame centre; the
  return trial restores the view (diff to start below threshold).
- Learn: pixels-per-degree for yaw and pitch at the current sensitivity (needed for dead
  reckoning).
- Needs: a phase-correlation shift estimator.

### Stage 3: control discovery

Each control below is added to the pack as `Unverified` and promoted by its measured effect:

| Control | Default binding | Predicted, measured effect |
|---|---|---|
| Back | S | Centre flow inward |
| Strafe left/right | A / D | Horizontal shift without rotation |
| Jump | Space | Brief vertical shift up then back |
| Sneak | Shift (hold) | Slight camera drop while held |
| Hotbar 1-9 | 1-9 | Selection frame moves to that slot (hotbar ROI) |
| Inventory | E, then Escape | Phase leaves `gameplay`, then returns |
| Use / place | Right mouse | Item-dependent; graded in Stages 7 and 9 |
| Attack / break | Left mouse (hold) | Graded in Stage 6 |

- Needs: a hotbar selection-frame locator; key bindings for the new controls.

### Stage 4: perception skills (offline first, then live confirmation)

- Motion: "did I move or turn" from stages 1-2 measurements.
- Stuck: input sent but no motion means blocked; stop pushing.
- Darkness: sky-region luma trend, to know when night is coming.
- Hotbar items: learn each slot's icon from frames; detect a slot changing.
- Damage: heart icons decreasing (icon gauge) is an immediate stop in every stage.
- Graduation: each detector right on 10 of 10 labelled frames from live captures, plus 3 live
  confirmations.

### Stage 5: bounded exploration

- Walk and look in short legs (≤ 1 s each) inside the 32-block radius, tracking position by dead
  reckoning (look angle from Stage 2, speed from Stage 1). Turn back at 28 blocks.
- Avoid: stuck (Stage 4) and sudden darkness ahead (possible cave or drop); never walk into
  water or lava regions (colour regions ahead) until a later stage covers them.
- Pass: 3 round trips that end within 3 blocks of the start, no safety fault.

### Stage 6: gather wood

- Find a tree trunk under the crosshair (log texture learned from labelled frames), hold left
  mouse up to 2 s, re-check; repeat until the hotbar shows a log.
- Pass: 3 logs collected (hotbar item count changes), no safety fault.
- Needs: a log-texture recogniser and an item-count reader.

### Stage 7: eat

- When hunger ≤ 0.6 and a food item is in the hotbar: select it, hold right mouse up to 2 s.
- Pass: hunger icons increase on 3 meals (icon gauge), nothing else changes.
- Peaceful note: hunger does not drop on Peaceful; train this stage on Easy only after the owner
  says so, or in the current Survival world with health above 0.5.

### Stage 8: craft

- Open inventory (E), use the crafting grid or recipe book to make planks, then a crafting table,
  with the verified long-hover click and OCR (as in `examples/menu_hop.rs`); close with Escape.
- Pass: hotbar or inventory shows the crafted item on 3 runs.

### Stage 9: place and shelter

- Place blocks with the `minecraft.place_and_reacquire.v1` card (`games/minecraft/
  place-and-reacquire.json`): place one, look away, find it again.
- Then a 3x3 enclosure: place a ring of blocks around the player and a roof, verify each
  placement by reacquiring it.
- Pass: 3 placements reacquired; one enclosure where every side reacquires.

### Stage 10: first night

- From morning: gather wood, craft, eat when needed, build the enclosure when the darkness
  detector says dusk, wait inside until light.
- Pass: one full night survived without damage, in the owner's chosen world and difficulty. This
  stage needs the owner to pick the world (Survival risk), so it is the only stage that asks
  first.

## 5. Receipts

Every trial appends one JSON line to `logs/training/<session>/trials.jsonl`: stage, trial,
prediction, action, before and after frame paths, measurements, verdict, `cleanup-verify`. Each
graduation, stall or safety fault adds one line to
`docs/coordination/LIVE_QUALIFICATION_RECORD.md` (`MC-TRAIN-S<n>-<date>`) with the runner
SHA-256 and the commit it was built from.

## 6. Build order (what the agent writes before going live)

1. `train` runner: drives the stages above over the resident pipe, enforces the envelope and
   budgets in code, grades trials, writes receipts, and refuses to continue after a safety fault.
   Offline mode replays saved frames so grading is testable without the game.
2. Stage 1-2 measurements (outward flow, phase-correlation shift), unit-tested on recorded
   frames.
3. Hotbar selection locator and slot-change detector (Stages 3-4).
4. Later stages' recognisers, each built and tested offline before its stage runs live.

The agent builds, tests and commits each piece through the gate, then runs the stage live inside
the envelope. A piece that cannot be graded from observations does not go live.
