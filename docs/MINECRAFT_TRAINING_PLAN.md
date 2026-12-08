# Minecraft Bedrock live training plan (auto-graduating)

Status: **approved by the owner 2026-12-08 ("Approve the plan")**. This is the only approval training
needs. Once the owner approves it, the agent is play-ready: it builds what each stage needs, runs
every stage live, grades itself from observations, recovers from its own failures, and moves on
without asking again, through Stage 10. The owner is never needed to continue, recover or
choose; the only things that stop training are the owner's own hard stop (Escape) or physically
taking the mouse or keyboard, and the boundaries in section 1, which the agent simply never
crosses.

Goal: take Maelstrom from "can press W" to "can survive a first night" (walk, look, explore a
bounded area, eat, gather wood, build a shelter). Each control and skill is learned the same
way: predict an observable effect, act once, measure the effect from frames, and count the
trial. A binding or skill is promoted only by measured outcomes, never because a dispatch
returned ok.

## 1. Standing envelope (every stage, every session)

**Target.** Local single-player Minecraft Bedrock only. `Minecraft.Windows.exe` must match the
pack's `game_build_fingerprint` (`games/minecraft/manifest.json`). On a mismatch (a game
update) the agent pauses input, re-verifies the new build offline with `--update-hash`'s
differential review, and continues once the pack is re-pinned; it never plays an unreviewed build.

**World.** The owner's existing single-player world ("World", Survival), reached by the verified
menu path (Title, Play, Worlds, World). Deaths are part of training: the agent clicks Respawn and
carries on. Never Realms, servers, Featured Servers or any multiplayer session: their servers run
movement anti-cheat, and the server boundary in AGENTS.md applies.

**Input path.** One input owner: the resident `--serve-pipe --with-ll-hooks` host holds the
`UserInputLease`. Every action goes through `actuate-manifest-action`,
`actuate-relative-look` or the verified click path, and is followed by `cleanup-verify`. Escape
is the owner's hard stop (`--with-ll-hooks`); a hard stop or physical takeover ends the session
and is never cleared by the agent (AGENTS.md). That is the owner choosing to stop, not a
checkpoint the agent waits on.

**Mode.** `Play` permission, `NORMAL` resume: after focus loss, a loading screen or mouse
movement, dispatch resumes on its own after the visible countdown and fresh re-verification of
target, focus, lease and cleanup (AGENTS.md runtime boundaries). The agent may re-foreground
Minecraft between trials, never during one.

**Budgets.**

| Limit | Value | Why |
|---|---|---|
| Session length | 30 min, then a 1 min idle, cleanup check and receipt; the next session starts automatically | Bounded runs with a verified clean break between them |
| Single key or button hold | 2,000 ms (code cap 5,000 ms) | A held key is the riskiest state |
| Actions per minute | 40 | Leaves frames between actions for grading |
| Look step | 200 px per `actuate-relative-look` | Small, measurable turns |
| Distance from start | 32 blocks (dead reckoning, Stage 5 on) | Keeps exploration recoverable |
| Retries per trial before the agent switches to fixing | 5 | Stops a loop that is not learning |

**Boundaries the agent never crosses (it avoids these, it does not ask about them).** Creating,
deleting, renaming or copying worlds; changing game settings (difficulty, controls, video,
volume); Marketplace, Minecoins or any purchase; sign-in or account screens; chat or commands;
Realms, servers or multiplayer; editing game files; anything over the network. If a menu path
would lead into one of these, the agent backs out with Escape.

## 2. Grading and graduation

Each stage lists trials. A **trial** is one predicted action and its measured effect:

1. **Before**: preconditions hold (section 3), a fresh WGC frame is captured.
2. **Act**: one bounded action through the input owner.
3. **After**: a fresh frame, then `cleanup-verify` (`os_keys_clean`, `lease_held` as expected,
   no `input-recovery-required`).
4. **Grade**: pass only if the measured effect matches the prediction and nothing unpredicted
   happened (vitals dropped, the phase changed unexpectedly, the death screen appeared).

**Graduation.** A stage graduates when its pass rule holds (default: the last 3 trials of each
listed item all pass) and none of those 3 needed a fault recovery. The agent then starts the next
stage in the same session if the budget allows. Graduation writes a receipt (section 5) and, for
controls, promotes the binding from `Unverified` to `Verified` in the pack.

**Stall.** A trial that fails 5 times in a row means the skill is wrong, not the luck: the agent
stops acting live, studies the recorded frames offline, fixes the measurement or the action,
tests the fix on the recordings, commits it through the gate, and resumes the stage. A stage
never graduates on a fix alone; it still needs fresh live passes.

**Fault recovery** (the agent handles these itself, then continues):

| Fault | Recovery |
|---|---|
| Health dropped unexpectedly | Release all input, step back along the last leg, wait 3 s, resume the stage from a fresh observation |
| Death screen | Click Respawn (verified click path), confirm `gameplay`, restart the current stage's trial |
| Unexpected screen (pause, inventory, chat) | Escape back to `gameplay`, verify, retry the trial |
| Focus lost mid-hold, or lease revoked | The hold releases itself; wait for the NORMAL resume conditions, re-verify, retry |
| `cleanup-verify` not clean or a key stuck down | Release all, verify clean; if it stays dirty, end the session and restart the host, then verify before any input |
| Radius or budget exceeded | Walk back toward the start by dead reckoning, then continue |
| Owner hard stop or takeover | Session ends; this is the owner's choice and is never auto-cleared |

## 3. Preconditions checked before every trial

- Target identity matches the pin; window is foreground; WGC frame is fresh (< 500 ms).
- Phase `gameplay` confirmed on that frame (hotbar slot-row score ≥ 2.0 at the measured scale);
  vitals read as ratios, not `Unknown`.
- Health above 0.5 and hunger above 0.3 before exploring; below that the agent eats (once Stage 7
  has graduated) or waits in place to regenerate before the next trial.
- No hard-stop or takeover latch; lease held by the training host.

## 4. Stages

Measurement names refer to existing code where it exists, and to work listed as **needs** where
it does not. A stage cannot start until its **needs** are built and unit-tested offline.

**Human pace (owner direction, 2026-12-08).** This is a human-machine interface, so the agent
acts on a human timescale: one action, then look at the result, about a second or more between
actions. Walking uses holds of a few hundred milliseconds, never millisecond bursts. Every graded
frame is fresh: `grab_fresh_frame_with_timeout`, never a frame left queued in the capture pool.
Stale frames made the first Stage 1 runs grade a real walk as "no motion" (MC-TRAIN-S1-20261208).

### Stage 1: look (mouse only; the player does not move)

- Trials: `actuate-relative-look` dx +100, then -100; dy +60, then -60, about 1 s apart.
- Measure: horizontal or vertical image shift by phase correlation on the frame centre. The
  return trial restores the view: the diff to the start frame is below threshold.
- Learn: pixels per degree for yaw and pitch at the current sensitivity. Stage 2 uses these to
  look down at the ground ahead; dead reckoning uses them for heading.
- Comes first because looking cannot walk the player off a ledge. Walking blind did exactly that
  in the first runs.
- Needs: a phase-correlation shift estimator.

### Stage 2: walk safely (look, then step)

- **Before each step**, look ahead and down (Stage 1's pitch) at the ground in front. Step only
  if the ground ahead looks like a surface at foot level. Do not step if the centre shows a void,
  a sharp darkness or brightness edge where the ground should be, water or lava colours, or the
  sky below the horizon. Look back up after checking.
- **Hold `Sneak` while walking** until the drop-ahead check has graduated. In Minecraft,
  sneaking stops the player at a block edge, so a missed cliff costs a stop, not a fall.
  `Sneak` is promoted from `Candidate` here, by its measured effect: the camera drops slightly
  while held.
- Trial: `MoveForward` 300-600 ms (with Sneak). Predict: forward motion and the same height.
- Measure: the on-screen `Position: x, y, z` line (OCR, top-left; the world shows coordinates).
  The horizontal position must change and `y` must not drop. Zoom about the centre is a second
  signal. A `y` drop is a fall: count it as a fault (section 2), even without damage.
- Control: an idle pair (no input) must show no position change.
- Pass: 3 of 3. Graduation proves keys reach Bedrock and the player walks without falling.
- Needs: Position OCR reader; drop-ahead check, tested offline on frames from the first runs (the
  hole the player fell into is recorded).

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
- Damage: heart icons decreasing (icon gauge) triggers the damage recovery in section 2.
- Graduation: each detector right on 10 of 10 labelled frames from live captures, plus 3 live
  confirmations.

### Stage 5: bounded exploration

- Walk and look in short legs (≤ 1 s each) inside the 32-block radius, tracking position by dead
  reckoning checked against the on-screen Position (look angle from Stage 1, speed from Stage 2).
  Turn back at 28 blocks. Sneak stays on near any edge the drop-ahead check flags.
- Avoid: stuck (Stage 4) and sudden darkness ahead (possible cave or drop); never walk into
  water or lava regions (colour regions ahead) until a later stage covers them.
- Pass: 3 round trips that end within 3 blocks of the start without taking damage.

### Stage 6: gather wood

- Find a tree trunk under the crosshair (log texture learned from labelled frames), hold left
  mouse up to 2 s, re-check; repeat until the hotbar shows a log.
- Pass: 3 logs collected (hotbar item count changes) without taking damage.
- Needs: a log-texture recogniser and an item-count reader.

### Stage 7: eat

- When hunger ≤ 0.6 and a food item is in the hotbar: select it, hold right mouse up to 2 s.
- Pass: hunger icons increase on 3 meals (icon gauge), nothing else changes.
- Food comes from what the world offers (apples from leaves while gathering wood, or food already
  in the inventory); the agent trains this stage whenever hunger first reaches 0.6.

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
- Pass: one full night survived without damage in the training world. A death resets the attempt
  (respawn, regroup, try again the next day); the stage graduates on the first damage-free night.

## 5. Receipts

Every trial appends one JSON line to `logs/training/<session>/trials.jsonl`: stage, trial,
prediction, action, before and after frame paths, measurements, verdict, `cleanup-verify`. Each
graduation, stall, fix or fault recovery adds one line to
`docs/coordination/LIVE_QUALIFICATION_RECORD.md` (`MC-TRAIN-S<n>-<date>`) with the runner
SHA-256 and the commit it was built from.

## 6. Build order (what the agent writes before going live)

1. `train` runner: drives the stages above over the resident pipe, enforces the envelope and
   budgets in code, grades trials, runs the fault recoveries, writes receipts, and stops only for the
   owner's hard stop or takeover.
   Offline mode replays saved frames so grading is testable without the game.
2. Stage 1-2 measurements (phase-correlation shift, Position OCR, drop-ahead check), unit-tested on recorded
   frames.
3. Hotbar selection locator and slot-change detector (Stages 3-4).
4. Later stages' recognisers, each built and tested offline before its stage runs live.

The agent builds, tests and commits each piece through the gate, then runs the stage live inside
the envelope, with no owner step in between. A piece that cannot be graded from observations
does not go live; the agent builds the missing measurement first.
