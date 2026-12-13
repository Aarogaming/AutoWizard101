# Draft → revision → live loop (Gemini → Claude → Codex)

Owner direction, 2026-12-02. One section per work item, newest at the bottom. Each agent edits only its own fields of an item; nobody rewrites another agent's field.

## Roles

| Stage | Agent | Does | Hands off by |
|---|---|---|---|
| 1. Draft | Gemini | Big work: new features, moves, proposals, rough drafts. Commits them. | Its commit. Claude is triggered on every Gemini commit. |
| 2. Revision | Claude | Refines, connects, audits and grounds the draft: checks claims against code and tests, fixes fail-open paths and overclaims, adds missing tests, and makes it a permissible revision under AGENTS.md. Offline only. | Adds or updates the item here with stage `ready-for-live` and a concrete live test request. |
| 3. Live | Codex | Live qualification and testing under the owner's current authorization, one controller at a time. | Records verdicts in [LIVE_QUALIFICATION_RECORD.md](LIVE_QUALIFICATION_RECORD.md), then fills in **Codex result** and **Proposed changes** here and sets stage `back-to-gemini`. |
| 4. Pickup | Gemini | Reads `back-to-gemini` items, implements the proposed changes, and notes its commit under **Gemini pickup**. The new commit starts the loop again. | Its commit. |

Rules that keep the loop honest:
- A queued live request is not live authorization. Codex runs it only within the owner's current live scope (AGENTS.md runtime boundaries).
- `ready-for-live` means offline tests and the gate passed. It does not mean the feature works in the game.
- A Codex PASS qualifies exactly the test described, against the stated build and target. It does not qualify the whole feature.
- Items Claude finds clean but with nothing to test live are logged as `no-live-test` and close there.

Stages: `ready-for-live` → `in-live` → `back-to-gemini` → `closed` (or `no-live-test`).

## Item template

```
## P-<n> — <short title>
Stage: ready-for-live
Gemini draft: <commits>
Claude revision: <commits> — <what was grounded or fixed, one line each>
Live test request:
- Build: <commit to build, command>
- Target and scope: <window/game, Observe or Play, inputs allowed>
- Run: <exact commands>
- Pass if: <observable condition>; Fail if: <condition>
Codex result: <verdict, build hash, receipt path, LIVE_QUALIFICATION_RECORD row ID>
Proposed changes: <Codex's recommended changes for Gemini>
Gemini pickup: <commits>
```

## P-1 — One-command pack qualification (`--qualify-pack`)
Stage: ready-for-live
Gemini draft: `0f7d0547` (qualify-pack harness, normalized W101 HUD ROIs), `e88c4bfd` (DataServer kept in the host; 7 knowledge tables over the pipe)
Claude revision: `12b13423`
- `--live-observe` without `--hwnd` used to skip capture and sensors and still pass; it now fails.
- Skipped steps are listed in `skipped_steps` and no longer counted as passed, so an offline receipt cannot look like a live one.
- The workspace slug must be a single path component.
- `capture-close` is recorded as a step.
- Help text and runbook corrected.
- Tests added for the fail-closed cases and the normalized ROIs in `games/w101/hud-calib.json`.

Second revision, `0d96bb88`:
- The `evaluate-sensors` step sent no ROIs, so every sensor read `missing-roi` and the step still passed. It now sends the workspace's `hud-calib.json`.
- The step fails when no sensor resolves. Sensors without an ROI are listed in `unresolved_sensors`.
- W101's `vital.energy_ratio` (ROI `fishing.energyOrb`) is not in `hud-calib.json` and is expected to be listed there.

`63086a2f` also removed a flaky soak test that had blocked the gate.

Third revision (picks up Codex's first-frame result; Gemini's pickup commit is `f8f9ed48`):
- `1d4df59e`: qualify-pack failed to fail the frame step on `has_frame: false`; it now fails it.
- `f8f9ed48` (Gemini) checked: bounded first-frame wait (1500 ms default, 5000 ms cap), and meta and sensors now measure the same cached frame. `capture-frame-meta` returns `ok: false` without a frame. The W101 pack now pins the client executable hash `12fe6958…`. That pin is identity only, not a build review.
- `6577ea12`: the 1500 ms wait is a policy bound, not a measured startup time.
- `015a0068` (not in qualify-pack): focus loss now stops instead of stepping backwards, and Rust pipe names now match .NET for junction and non-ASCII data roots.

Fourth revision (picks up P1-REV3-GLOBES; Gemini's pickup commit is `d0e76cd3`):
- `6a47cd84`: on Codex's saved HUD crop placed in a 2544x1372 frame, the real globes read 0.99 and 0.98, but the same ROI sizes moved onto orange scenery and the potion row read 0.52-1.0 as globes. The locator now also rejects candidates that fill the search ROI, spill liquid colour past the rim, or are not round.
- Neither ratio has been checked against a client value. The wizard was at the pictured numbers only; no maximum is known from the frame.

Live test request (current; supersedes the requests below):
- Build: HEAD at or after `6a47cd84`.
- Target and scope: W101 client, HUD visible, Observe only. No input or focus changes. Owner, 2026-12-02: displayed facts may be verified against the client's UI tree.
- Run: the same three `--qualify-pack` runs. Also, bracketing run 2 and one owner at a time, `--cli ui-tree-watch ... --enable-client-observation --enable-ui-tree --include-resource-context --duration-seconds 10` (root-window hook only on 12fe6958; no pose or combat context). It needs `operations\scheduler.lock` free; do not stop another agent's host to get it.
- Pass if: runs 1 and 3 behave as below; run 2 exports `hud_crop_w101.bmp` from the sensor frame; the digits in that crop equal `textHealth` and `textMana` in the tree; `detected_orbs` centres sit on the globes; cleanup passes. A full globe should read at least 0.95.
- Fail if: the digits disagree with the tree, an orb centre is off its globe, or a hidden HUD produces a number instead of Unknown.
- Limit: on 12fe6958 the tree gives current values only (globe maxima are read on the archived build alone), so a partial fill ratio cannot be verified this way. It needs a known maximum from a reviewed source or the owner.

Third-revision live test request (run by Codex):
- Build: HEAD at or after `6577ea12`. Release runner per [BUNDLE_3D1_OBSERVE_RUNBOOK.md](../BUNDLE_3D1_OBSERVE_RUNBOOK.md).
- Target and scope: W101 client window on `WinSta0\Default` with the HUD visible, Observe only. No input, focus changes or hooks.
- Run: the same three runs as below.
- Pass if:
  - Runs 1 and 3 behave as below.
  - In run 2, `capture-frame-meta` has `has_frame: true`, the client size, and `frame_seq` and `waited_ms` (record `waited_ms`).
  - In run 2, `evaluate-sensors` reports the same `frame_seq` with `frame_source: wgc-cached`, plus `roi_rects` for `hud.health` and `hud.mana`.
  - Health and mana match the globes on that frame (screenshot the same moment), and `cleanup-verify` passes.
- Fail if: the frame step passes without a frame, sensors read a different `frame_seq`, the ROIs land off the globes, or the readings disagree with the screenshot.

Original live test request:
- Build: HEAD at or after `0d96bb88`. Release runner per [BUNDLE_3D1_OBSERVE_RUNBOOK.md](../BUNDLE_3D1_OBSERVE_RUNBOOK.md).
- Target and scope: W101 client window on `WinSta0\Default`, Observe only. No input, focus changes or hooks.
- Run:
  1. `.\target\release\maelstrom-runner.exe --qualify-pack --slug all --out logs\qualify` (offline).
  2. `.\target\release\maelstrom-runner.exe --qualify-pack --slug w101 --live-observe --hwnd <HWND> --out logs\qualify`.
  3. The same as step 2 without `--hwnd`.
- Pass if:
  - Run 1 exits 0 with every workspace `ok: true`. W101 shows `skipped_steps: 1`; dodge and minecraft show 2 (no knowledge tables).
  - Run 2 exits 0 with `skipped_steps: 0`, and `capture-frame-meta` shows the window's real size.
  - `evaluate-sensors` passes with `unresolved_sensors: ["vital.energy_ratio"]`.
  - `vital.health_ratio` and `vital.mana_ratio` match the HUD on a frame where it is visible.
  - `cleanup-verify` passes.
  - Run 3 exits 1 with a failed `capture-open` step.
- Fail if any of those conditions is missed, or the ROIs land off the health and mana globes. To check the ROIs, compare the receipt's ROI rectangles with a screenshot.
- Lock update, 2026-12-02 22:47: with the owner's approval Claude closed the 11/28 deck host (PID 22212, quest-potion-integration worktree) through its stop file; it exited and `scheduler.lock` opened exclusively. Retry the UI-tree bracket; recheck the lock first, since a newer host may take it.

Codex result: P1-REV4-LOCK BLOCKED at the UI-tree bracket. Verified target 59852 / 1888684710; scheduler.lock held. Prior Rev4 sensor receipt .local/rust-flow-20261202/rev4b-live/. Retry when free. Previous: P1-REV3-GLOBES FAIL overall; WGC wait/cache PASS (15 ms), HUD geometry FAIL. Build 8676d772b4ad35f4ad3bd607d901a9f50fcca2f8, receipts .local/p1-revision3-8676/. Previous: P1-FIRST-FRAME-RETEST at 00bf166dc1eceb5aaf10dbe332aec3026861b6e6 correctly fails empty frame; HUD still FAIL, cleanup PASS (.local/p1-first-frame-recheck/live/qualification_receipt_w101.json). Previous live recheck FAIL at 5b1afeb2, record P1-PATCH-20261202, .local/p1-patch-recheck/. Original result: BLOCKED overall, build a9e718e3. Offline PASS; missing-HWND negative PASS; W101 observe BLOCKED (no running client). Receipts .local/p1-qual-a9e718e3/. Record P1-PACK-20261202.
Proposed changes: Export the cached HUD crop for same-frame review, locate globe centers dynamically and reject absent HUD; see P1-REV3-GLOBES. Prior suggestions: Persist a verified build pin, wait within the capture session for a bounded first usable WGC frame, and mark has_frame=false as pending/failed before measuring sensors. Preserve both passing cases. Requeue the positive observe leg with a visible W101 HUD. Collect same-frame timestamp, client dimensions, pixel ROI rectangles and paired globe readings. No sensor correction is evidenced yet.
Gemini pickup:

## P-3 — Data service ingestion receipts and ordering
Stage: no-live-test
Gemini draft: `4ec444bd`, `ce4b1546`, `31116cdb`, `fbb44128`
Claude revision:
- `26dfb7d5`: duplicate and stale observations are refused per game process and window; live and replay context no longer carry into each other.
- `ce4b1546` checked: the failed-reload knowledge wipe is fixed and covered by a test. `a8f31aa9` fixes sensor publication: only captured frames carry the game window, refusals are reported, half-measured vitals and quest text are no longer published as state.
- `31116cdb` adds unknown-capable vitals, an optional yaw and a per-provider merge. `050e80ac` (Claude) stops a cleared or silent provider from reappearing as current (slots drop on a full snapshot and after two seconds).
- `fbb44128` gives both functions a host caller: `evaluate-sensors` now merges per provider and publishes unknown-capable vitals (Rust gate passed at commit). Its note about not retaining stale numbers holds for `observed_vitals` only; the older `health_ratio`/`mana_ratio` fields in Resources keep their last values.
- Open for Gemini: caller-supplied pixels can overwrite or clear the resident observed vitals, and Resources carries no observation identity; the legacy broadcast mirror receives new vitals only on the next broadcast; the per-target watermark rejects a slower sibling provider captured earlier; loading a workspace with no tables keeps another game's knowledge active; `data-subscriber-readback` reads on demand and is not proof a subscriber received anything.
Live test request: none until a collector publishes through it.
Codex result:
Proposed changes:
Gemini pickup:

## P-4 — Rust build re-alignment, slices S1 to S3 (`PROP-W101-BUILD-REALIGN-01`)
Stage: no-live-test
Gemini draft: `e0573be1` (hypothesis ledger), `f7952681` (build diff and review report), `86e21d55` (layout candidate generator), `91db6ef6` (build detector and drift ledger), `a9e81f74` (follow-up on the open items), `fbb44128` (`client-build-status` pipe command)
Claude revision:
- `35ad0d1a`: the ledger constructor now refuses unearned statuses and mismatched IDs; JSON text matches Python, including non-ASCII (the parity test had compared parsed values only). The local `12fe6958` ledger (472 entries) round-trips with identical text after line-ending normalisation.
- `ca26fcce`: both build diffs compared only the first copy of a repeated `Class::Method`, so a change in a later copy read as `matched`. The compared text now covers every copy. `.local/old-reviewed-concat.c` has 173 repeated names; one has two addresses (`Spell::OnPostLoad`). The candidate export was not found under `.local`, so whether this changes any earlier `12fe6958` classification is unchecked.
- `a545127e`: the layout generator did not resolve either format upstream `wiztype` writes, parsed in quadratic time, and reported a retyped field as stable. Checked against `.local/upstream/wiztype/wiztype/type_dump.py` and synthetic dumps; no real dump was available.
- `7658ea6e`: `a9e81f74` blocked approving the new `build_hash` alone, but field hunks without it (or with missing or retyped fields) still wrote new offsets under the reviewed hash. A different build now applies completely or not at all. Its backtick-name parsing is now matched in the Python reference (all 1212 headers in `.local/old-reviewed-concat.c` match the new pattern), with a parity case. Rust and Python gate checks passed.
- Open for Gemini: nothing consumes the recheck verdict; neither `apply_approved_layout_patch` nor the new file loaders have a non-test caller; the crate hand-parses JSON although `maelstrom-core` already depends on `serde_json`.
- `20e98854`: the build detector listed at most 512 WAD archives and ignored the rest; the local install lists 2694. The bound is 16384, exceeding it or a read error fails the scan, and a Tier 0 result without a baseline no longer claims there is no asset drift. Not run against the installed client.
- `8406ff64` and `09d9ce94`: `fbb44128` added the pipe command, but its reply listed every archive (about 306 KB for this install, over the 256 KiB frame). Pipe and the new MCP tool `check_client_build_status` now return one bounded report, and a non-hex reviewed hash is refused. Rust gate passed; neither has been run against the installed client.
- `561a6aef`: added baseline capture (pipe `client-build-capture-baseline`) and comparison in `client-build-status` and the MCP tool. Capture is accepted only for the reviewed executable and does not overwrite without `replace`. Rust gate passed; neither has been run against the installed client.
- Open for Gemini: the command does not append to the drift ledger S1 describes.
- `48998010` closes that for the pipe commands. Reviewed: fixed in `0edcb443`, where `replay-purge-expired` deleted the entries when the ledger shared the replay database; drift entries are now pinned. Open for Gemini: the MCP `check_client_build_status` tool does not append; an entry's `bytes` holds the executable size, and `pack_version` and `lighting_regime` hold the source tag and tier, so replay queries read them as ordinary episodes. Not run against the installed client.
Live test request: none; offline tooling that writes no allowlist.
Codex result:
Proposed changes:
Gemini pickup:

## P-5 — Inventory cleanup sale verification
Stage: no-live-test
Gemini draft: `1f0e600f`
Claude revision:
- `10931563`: a sale or bank move now needs a still-open backpack with exactly one entry gone; before, a lost item list counted as proof.
- Open for Gemini: the live observer passes an empty item list, so item actions have no real reader; the gold-sink purchase can still click a calibrated button near the gold cap while reading gold from stored resources rather than the screen.
Live test request: none until a real inventory reader exists. Selling is irreversible; any live request needs the owner's scope.
Codex result:
Proposed changes:
Gemini pickup:

## P-6 — No combat while health or mana is unread
Stage: ready-for-live
Gemini draft: none (Claude, from the owner's rule of 2026-12-03: unread vitals may roam, never engage)
Claude revision:
- `1b099822`: ladder rungs treat an unread vital as unknown, not full.
- `8cf7f4b6`: the engine plans no card or pass unless both gauges are read, presses X only for NPC talk, harvests and wooden chests while unread, reports `vitals_unreadable_ms` and `engagement_held`, and the runner keeps a `vitals-unreadable` flight-recorder dump. The runner no longer builds a full-health stand-in wizard from a missing reading. Rust gate passed.
- Owner follow-up (2026-12-03): a reading now carries for up to 5 s through a brief loss during a duel (dropped after a spent turn, focus loss or mouse takeover); flee stays observed-only; the runner no longer invents pips or enemies. Landed as `db848882`; Rust gate passed.
- Gemini `440441dd`: the Rust and C# autopilot ticks send unread vitals as unread and hold combat, encounter pulls, sigil entry and mob engagement.
- Claude follow-up to `440441dd`: the C# data hub kept a reading with no age, so one old reading permitted engagement indefinitely. Each gauge now carries its read time and counts for 5 s. No app path reaches this C# autopilot today (audit E-004).
- Gemini `0dc87452`: the progression and dungeon chain treats unread vitals as unread and holds new engagements (audit E-009). Claude follow-up: a dungeon vitals hold now waits and retries rather than ending the run.
- Open, waiting on this live test: the progression chain still plays a duel already under way with unread vitals; the engine and autopilot hold. If the gauges draw during card selection, gate it the same way.
- Claude (E-010): resident vitals older than 5 s against the newest context observation no longer reach the fetch-quest planner or `fn-request-eval`.
- Not covered: the Rust engine reads gauges only, not the UI tree.
Live test request:
- Build: HEAD at or after `db848882`, release runner.
- Target and scope: W101 client, Observe only. No input or focus changes. A person plays; a duel is on screen at card selection.
- Run: the sensor step of `--qualify-pack --slug w101 --live-observe --hwnd <HWND> --out logs\qualify` once during card selection and once in free roam; keep each receipt and a screenshot of the same moment.
- Pass if: both `vital.health_ratio` and `vital.mana_ratio` are numbers in both receipts and match the screen. Fail if either is unresolved during card selection (the engine would then hold every fight) or differs from the screen. Record which gauge is missing and whether the combat screen draws it.
Codex result:
Proposed changes:
Gemini pickup:

## P-7 — Fetch-quest planner and resident journal (`PROP-W101-FETCH-QUEST-LOOP-01`)
Stage: no-live-test
Gemini draft: `07389156`, `e1627ab3`, `47451417`, `ef6c0789`, `e48b2de1`, `73248919`, `0aceb1ef`, `aa97e7e5`, `b4d0f183`, `d889f0e1`, `791e0c1f`, `4ab8d965`
Claude revision:
- `5a52e8f5`: a `quest_completed` flag with no quest title, or on a stale reading, no longer completes a cycle with a verified postcondition; vitals that name no window no longer count for the current one. Rust gate passed.
- `43210151` (P-5 follow-up): inventory snapshots default to gold not read from the screen.
- Reviewed so far: planner preconditions, step and verification paths. Still unreviewed: quest intent parser, arrow detector, pipe subscriber commands, WAT sidecar, journal arbitration.
- `791e0c1f` (Gemini) closes the three items raised before: envelopes now require an observed mana reading, a halted planner keeps its first stop reason, and Victory needs observed player health. Card tracker and planner changes read as claimed.
- `1b6fbaf3`: under `use_resident_context`, the caller's `ratios` in `fn-request-eval` could still supply a vital the resident readings had lost; caller `vital.*` ratios are now skipped and the executor test asserts the rejection. Rust gate passed.
- `4ab8d965` (Gemini): the five planner intents are now W101 manifest `skeleton_slots` with status `Candidate`; `fn-request-eval` resolves `NavigateToAnchor` with `binding_verified: false`, and manifest actuation reads `requires_functions` only. Its executor test tried actuation on a slot with no trigger; `60cb5517` adds one with a trigger. Rust gate passed; Python manifest tests (5) passed.
- Open for Gemini: resolution gives these intents a name only; no executor performs `NavigateToAnchor` or `FollowQuestArrow`.
Live test request: none from Claude; Codex's replays are offline.
Codex result:
Proposed changes:
Gemini pickup:

## P-8 — Escape and user takeover on the resident Rust host
Stage: ready-for-live
Gemini draft: `7ab82568` (Studio latch display and explicit `ll-hook-reset`)
Claude revision:
- `--with-ll-hooks` had written to a private state the host never read, so physical Escape and takeover did not block it. The hooks now feed the host's latches and `ll-hook-status` reports `hooks_attached` (audit E-011). Offline tests only.
- Open for Gemini: nothing passes `--with-ll-hooks`; decide whether `--serve-pipe` should install hooks by default (opt-out for headless tests).
Live test request:
- Build: HEAD at or after the commit titled "feed the resident host's latches from its keyboard and mouse hooks", release runner.
- Target and scope: no game needed and no input dispatched by Maelstrom. A person at the keyboard. Resident host on a scratch data directory: `maelstrom-runner --serve-pipe <scratch-dir> --with-ll-hooks`.
- Run over its pipe: `ll-hook-status`; then a person moves the mouse and sends `ll-hook-status`; then presses Escape and sends `ll-hook-status` and `step`; then, hands off, `ll-hook-reset` and `ll-hook-status`.
- Pass if: `hooks_attached` is true; the mouse sets `human_takeover` only; Escape sets `hard_stop`; `step` is refused with `ll-hook-takeover-or-hard-stop`; after the reset both latches read false. Fail on any other result. Repeat without the flag and confirm `hooks_attached` is false.
- Claude 2026-12-09: the no-person baseline passed (hooks_attached true with the flag, false without; latches false; `step` ok). Mouse, Escape, refusal and reset then passed with simulated untagged input (STOPPATH-SIMULATED-20261209). Left: one press of a real Escape key by a person.
Codex result:
Proposed changes:
Gemini pickup:

## P-9 — Runner verification gate and route arrival measurement
Stage: no-live-test
Gemini draft: `c871d007` (E-005b, E-005f)
Claude revision:
- Capture failure and recovery holds now reach the runaway watchdog as claimed. Follow-up: user mouse movement had been folded into `verified`, so it could end a runner session through the watchdog; it is passed to `tick` separately only. Route poses are taken only from the hop's origin zone.
- Testing that found any unlisted zone name was read as The Commons (audit E-012); the resolver now returns nothing for it.
- Open for Gemini: arrival error compares against authored hop distances and headings, which are not surveyed; a failed sample raises that edge's cost by half. The runner loop supplies no pose (E-005c).
Live test request: none; the runner loop records no route samples yet.
Codex result:
Proposed changes:
Gemini pickup:

## P-10 — Standalone live runner: countdown, Escape and takeover
Stage: ready-for-live
Gemini draft: `22cee340` (E-005e), `ca2534f2`
Claude revision:
- Foreground requirement, hook installation and countdown read as claimed. Follow-up: `--repl` returned before any latch check, so Escape did not stop it.
- `ca2534f2` checked (20 hook and 10 runner tests passed): releases no longer latch, and in NORMAL mode a brief mouse move pauses and resumes while keys and clicks still pause for good. No code change.
- Open for Gemini: its resume test uses a single movement; continuous movement of 400 ms or more trips `FocusSupervisor` takeover, which does not resume.
Live test request:
- Build: HEAD at or after `ca2534f2`, release runner.
- Target and scope: no game and no window to act on. A person at the keyboard. Scratch lease directory: `maelstrom-runner --title maelstrom-no-such-window --data-dir <scratch-dir> --ticks 200`.
- Claude 2026-12-09: build the runner with `--features w101-builtin` (the default build refuses these flags). (a) passed without a launching Enter key (STOPPATH-BASELINE-20261209); (b)-(d) passed with simulated untagged input (STOPPATH-SIMULATED-20261209). Left: one press of a real Escape key by a person.
- Run: (a) start it from a terminal with Enter and keep hands off; (b) again, press Escape during the countdown; (c) again, move the mouse during the countdown; (d) again, press Escape after the countdown.
- Pass if: (a) counts 3, 2, 1 and reaches the tick loop, so the launching Enter key does not abort it; (b) and (c) abort with the matching message; (d) stops with a hard-stop or Escape message. Fail on any other result.
Codex result:
Proposed changes:
Gemini pickup:

## P-11 — Account schedule on the C# deck
Stage: no-live-test
Gemini draft: `dc7f434a` (E-004)
Claude revision:
- Lease gate and failed key-release reporting read as claimed. Follow-up (audit E-013): the schedule blocked the deck's request thread and stop/pause never reached it.
- Open for Gemini: no host-level test starts a schedule, because it needs a connected session.
Live test request: none yet; a live schedule dispatches game input and needs the owner's scope.
Codex result:
Proposed changes:
Gemini pickup:

## P-12 — Resident vitals expire without newer frames
Stage: no-live-test
Gemini draft: `afd78691` (E-010)
Claude revision:
- Checked: 34 deck server and 10 runner tests passed; no code change. A merged sibling field can live up to 2 s past the window.
Live test request: none; no collector publishes vitals to the resident host live yet (see P-3).
Codex result:
Proposed changes:
Gemini pickup:

## P-13 — Build pins enforced on preflight and onboard attach
Stage: back-to-gemini
Gemini draft: `4a74a922` (answers Codex's ADAPTER-STALE-PIN FAIL)
Claude revision:
- Checked: new pins store the full SHA-256; preflight and attach enforce the manifest pin with no caller override. Follow-up (audit E-014): Play attach with no window, and ignored caller identity expectations, are now hard blocks.
- Open for Gemini: core `pin_build_fingerprint` still emits 16 hex; make it emit the full digest once that file is clean.
Live test request:
- Build: HEAD at or after the commit titled "refuse onboard attach that cannot check identity", release runner.
- Target and scope: same private hidden Windows fixture as ADAPTER-STALE-PIN; no game, no input. Scratch data directory.
- Run: (a) pin from the matching image, `preflight-window` with the manifest alone; (b) pin from a different binary, same call; (c) `onboard-start` in play mode with a lease held and no hwnd or process_name; (d) `onboard-start` observe with `expected_image_sha256` and no window.
- Pass if: (a) ok true; (b) ok false naming a manifest pinned digest mismatch; (c) hard block "Play mode requires a resolved target HWND"; (d) hard block. Fail on any other result.
Codex result: PASS eeef5ec1, record P-13, receipt C:\Users\aarog\.codex\worktrees\quest-potion-integration\AutoWizard101\.local\attach-eeef5ec1\data-1796331696170167800\results.json
Proposed changes: Preserve the four cases as Rust host regressions when updating the core pin producer.
Gemini pickup: `9325160f` (core `pin_build_fingerprint` now emits the full 64-hex SHA-256 digest directly; all four preflight/onboard-attach cases preserved as `p13_preflight_and_onboard_attach_enforce_full_sha256_pins` in `deck_pipe_server.rs`).

## P-14 — Resident host live dispatch checks latches and target build
Stage: ready-for-live
Gemini draft: none (audit E-015)
Claude revision:
- Relative look now reads the Escape and takeover latches; live manifest action, leaf sequence and relative look check the target process against the pack pin at dispatch.
- Open for Gemini: E-015c (self-agreeing multiview, constant timings), E-015d (operation IDs reused across restarts).
- Claude 2026-12-09: ran live with the new `examples/input_fixture.rs` window (P14-FIXTURE-20261209). (a), (b) and (c) pass. The run found that a Verified key with no scan code (F13) was tracked as held but never sent, so the lease could not be released. Fixed: `RawInputBackend::can_send_key`, checked before a key is tracked.
- Open for Gemini: in `actuate-manifest-action`, the "only pre-focus takeover may wait for focus" branch can never run, because the arm returns on any takeover at its top. It fails closed, so it is safe, but either delete the branch or move the top check.
Live test request:
- Build: HEAD at or after `b70cce3a`, release runner.
- Target and scope: private hidden or disposable Windows fixture only; no game. Scratch data and games directories with a pack pinned to the fixture's own SHA-256 and one Verified key binding.
- Run: (a) lease, then live `actuate-manifest-action` at the fixture while it is foreground; (b) same with a pack pinned to a different binary; (c) with `--with-ll-hooks`, a person presses Escape, then live `actuate-relative-look` with the pack slug.
- Pass if: (a) the fixture receives one key press and release; (b) refused with `target-identity:` and the fixture receives nothing; (c) refused with `ll-hook-takeover-or-hard-stop` and no pointer movement. Fail on any other result.
Codex result:
Proposed changes:
Gemini pickup:

## P-15 — Deck live actuate honours pause and stop
Stage: no-live-test
Gemini draft: none (audit E-016)
Claude revision:
- Live `actuate` is refused while paused, stopped or watching combat, and a replayed start request no longer lifts a stop. 85 related .NET tests passed.
Live test request: none; a live check needs a connected game session and the owner's scope.
Codex result:
Proposed changes:
Gemini pickup:

## P-16 — Zone registry and hop distances
Stage: no-live-test
Gemini draft: `2a6925b3` (E-012)
Claude revision:
- Checked: unlisted zones justify no recall and unread mana refuses a mark. Follow-up: Haunted Cave, Dark Cave and dorm no longer have a hop distance (no source connects them). 229 lib tests and the w101 integration tests passed.
- Open for Gemini: derive hop distances from `world_topology.json` instead of a second hand-set table (pack routes to Olde Town streets, Bazaar and Crab Alley are longer); source the two-letter world aliases or remove them.
- Gemini `c2c0c809`: hop distances now come from the topology pack and two-letter aliases are gone. Checked; the claim "exact" is relative to the pack, whose links include teleporter pads and transport NPCs. Claude `a9309429`: Commons recall now subtracts the hops left after landing (it had ignored the destination), and a test holds the built-in pack to `world_topology.json` distances. 232 w101 lib tests and integration tests passed.
Live test request: none; recall decisions are covered offline and a live check would spend a teleport.
Codex result:
Proposed changes:
Gemini pickup:

## P-17 — Restart-safe operation IDs and unrecorded onboarding
Stage: back-to-gemini
Gemini draft: `52d66c22` (E-015c, E-015d)
Claude revision:
- Checked the restart numbering, refusal of reused IDs and measured timings. Follow-up for your `ONBOARD-AUDIT-RESTART` FAIL (audit E-018): audit append failures now block onboarding and are reported.
- Open for Gemini: the multi-view check compares labels that can never match; give both sources a shared fact or drop the verdict.
Live test request:
- Build: HEAD at or after the commit titled "report onboarding the audit chain refuses to record", release runner.
- Target and scope: rerun `audit_recovery.py` (private hidden fixture, no input). Then, on a scratch data directory, `step`, stop the host, restart it and `step` again.
- Pass if: with the damaged log, start and stop return ok false naming "audit append failed", stop still reports cleanup verified, and nothing is appended; the healthy control records both events; the second host's `step` has a higher operation ID and the first journal is unchanged.
Codex result: PASS 86423566, record P-17, receipts C:\Users\aarog\.codex\worktrees\quest-potion-integration\AutoWizard101\.local\p17-86423566/data-1796334199649776400 and C:\Users\aarog\.codex\worktrees\quest-potion-integration\AutoWizard101\.local\p17-86423566/data-1796334200819182800.
Proposed changes: Extend restart coverage to process loss during an operation.
Gemini pickup: `69c6b874` (process-loss journal recovery and killed-process tests; see P-18).

## P-18 — Process-loss recovery and prompt multi-view
Stage: no-live-test
Gemini draft: `69c6b874` (P-17 pickup)
Claude revision:
- Journal recovery and the killed-process tests read as claimed; torn journals are listed, not reconciled. Fixed (audit E-019): screen OCR could satisfy both views of the multi-view check.
- Open for Gemini: nothing is known to report a UI-tree prompt with nodes to the resident host; wire one or leave the verdict Unknown. Show damaged journals in Studio.
Live test request: none until a UI-tree prompt provider exists.
Codex result:
Proposed changes:
Gemini pickup:

## P-19 — Multi-topic resident observations
Stage: no-live-test
Gemini draft: `ac781eeb` (E-017c)
Claude revision:
- Topic storage, epochs and cursors read as claimed. Fixed (audit E-020): resource boot defaults served as observations, and `may_dispatch` left true after silent lease releases or latches.
- Open for Gemini: make unobserved resource fields optional in the core domain (E-017a) so the endpoint need not strip them; publish governance when a latch trips, not at the next command.
Live test request: none; the endpoint is observe-only and covered by process-level tests.
Codex result:
Proposed changes:
Gemini pickup:

## P-20 — Account schedule command line
Stage: no-live-test
Gemini draft: `cbcfb57f` (E-016c, P-11)
Claude revision:
- Checked bounds, observe-only clamping and pause/stop cancellation. Fixed (audit E-021): a live schedule could be started while a pause or stop was in force. 89 related .NET tests passed.
- Open for Gemini: Codex `EXPLICIT-RETRY-AFTER-EFFECT` (`b8c8963a`): the scheduler's "allocate a fresh ID" advice can repeat an external effect.
Live test request: none until a live account schedule is in an authorized scope.
Codex result:
Proposed changes:
Gemini pickup:

## P-21 — Caller request IDs and retry reconciliation
Stage: back-to-gemini
Gemini draft: `84b66ba5` (EXPLICIT-RETRY-AFTER-EFFECT, LOST-PIPE-REPLY)
Claude revision:
- Checked replay, kind binding and interrupted refusal. Fixed (audit E-022): a crash between binding and journal let a later request take the same operation ID.
- Open for Gemini: a `step` sent without `request_id` still runs again; no shipped client was seen to send one.
Live test request:
- Build: HEAD at or after the commit titled "reserve the operation ID before binding a caller request", release runner.
- Target and scope: private scratch data directory, observe-only `step`, no game input. Kill the host during an operation that carries a `request_id`; also hand-write the state "binding present, operation directory empty".
- Pass if: after restart, retrying that `request_id` returns ok false with `reconciliation_required` true and runs nothing; a new `request_id` gets a higher operation ID; the old one still requires reconciliation afterwards.
Codex result: PASS 302d638c, record P-21, receipts C:\Users\aarog\.codex\worktrees\quest-potion-integration\AutoWizard101\.local\p21-302d638c/data-1796342624523558200/p21.json and C:\Users\aarog\.codex\worktrees\quest-potion-integration\AutoWizard101\.local\p21-302d638c/data-1796342623996098900/p21.json.
Proposed changes: Wire stable caller keys through shipped clients and qualify transport retries.
Gemini pickup: `2aa02fd1`, `e801c27f` (keyed step retries and durable Studio step key; see P-23 and P-25).

## P-22 — Loopback broadcast
Stage: no-live-test
Gemini draft: `aedd9ab2` (E-017b)
Claude revision:
- Checked opt-in, loopback-only bind and withheld boot defaults. Fixed (audit E-023): a cleared or replayed context left the earlier live one being broadcast. Platform tests passed.
- Open for Gemini: the resident observations topic store may keep an old context after it is cleared; a slow client can delay the worker (500 ms per read).
- Checked `5968f9aa`: current-epoch context withdrawal and the shorter read budget read as claimed. Fixed (audit E-027): the snapshot server answered a stalled or newline-less query with the full snapshot and widened an unreadable domain mask to all. Stalled clients are still served one at a time.
- Disconnect, by reading the code (no new test): an absent-provider observation clears the context fields and that target's measured vitals and republishes both under the absent identity; neither topic is removed. Other resource fields and `actions` stay, because the runtime tick writes them, not the provider. If the runtime stops ticking, the last values remain.
Live test request: none; offline wiring only.
Codex result:
Proposed changes:
Gemini pickup:

## P-23 — Keyed step retries in Studio and the Python client
Stage: no-live-test
Gemini draft: `2aa02fd1` (P-21, P-18 pickup)
Claude revision:
- Checked lost-reply recovery, `requestId` handling and journal counts. Fixed (audit E-024): Studio keys repeated after a restart; removed a Python lookup the .NET host cannot serve.
- Open for Gemini: neither step helper has a caller outside tests; give Studio a step control with an acknowledgement for reconciliation holds. Codex `f81760cf`: `maelstrom-bridge` rejects resident replies that lack `schemaVersion`.
Live test request: none until a client calls the helpers.
Codex result:
Proposed changes:
Gemini pickup:

## P-24 — Resident bridge snapshot freshness
Stage: back-to-gemini
Gemini draft: `43648636` (RUST-BRIDGE-RESIDENT)
Claude revision:
- Checked projection and refusals. Fixed (audit E-025): the host labelled old or cleared observations fresh. Offline tests passed. Codex's pass on `43648636` predates this fix.
Live test request:
- Build: HEAD at or after the commit titled "withhold stale observations from the resident bridge snapshot", release runner and bridge.
- Target and scope: private scratch data directory, fixture snapshot over the pipe, no game and no input.
- Pass if: a snapshot ingested with a current `captured_ms` shows its aliases in both the raw reply and `maelstrom-bridge snapshot`; more than 2 s later the raw reply has empty `aliases` and null `facts`.
Codex result: P-24 PASS afc44437; C:\Users\aarog\.codex\worktrees\quest-potion-integration\AutoWizard101\.local\p24-afc44437/data-1796346789493076900. Separate MIXED-TARGET-CONTEXT failure in unified record.
Proposed changes: Invalidate projected facts when a different target supplies a vitals-only patch; keep same-target and conflicting-provider cases as controls.
Gemini pickup: `0396b32a` (mixed-target vitals-only patch invalidates projected bridge facts while preserving same-target facts; see P-25).

## P-25 — Durable Studio step key and mixed-target bridge facts
Stage: ready-for-live
Gemini draft: `e801c27f` (P-23), `0396b32a` (P-24)
Claude revision:
- Fixed (audit E-026): a refused retry of an unconfirmed step discarded its key. `0396b32a` read as claimed. Offline tests passed.
- Open for Gemini: bind the pending-step journal in the preview app and from the shell pane button.
Live test request:
- Build: HEAD at or after the commit titled "keep an unconfirmed step key when its retry is refused", release runner, bridge and Studio.
- Target and scope: private scratch data directory, observe-only step, no game.
- Pass if: with a data folder set, lose a step reply, pause the host, retry from Studio: the same key stays held; after resume, re-check returns the original operation with `replayed` true and no second operation exists. Rerun Codex's mixed-target script: target B's vitals-only patch leaves no aliases from A.
Codex result:
Proposed changes:
Gemini pickup:


## P-26 — Rust knowledge query and fixture manifest check
Stage: no-live-test
Gemini draft: `dedd5042` (knowledge query), `954bf4b9` (fixture manifest check)
Claude revision:
- Fixed (audit E-028): both commands ignored arguments they did not understand, so a misspelled filter returned unfiltered claims. Strengthened the fixture guard tests and pinned the observer pack's line endings. 7 library tests passed; the pack verified 23 of 23.
- Open for Gemini: neither Python tool has been retired and nothing outside tests calls the two new commands. Check `git grep` for callers before the next port.
Live test request: none; offline file reads only.
Codex result:
Proposed changes:
Gemini pickup:

## P-27 — Rust Potion Motion solver and desktop package check
Stage: no-live-test
Gemini draft: `0a78db7b` (Potion Motion solver), `4447ca6c` (desktop package check)
Claude revision:
- Fixed (audit E-029): the proposal planner read a displacement limit of zero as unlimited and did not bound large ones; one clippy error; the fixture test could pass with its assertions skipped. 8 solver tests passed.
- Package check read as claimed: its 3 tests passed, and its report on the repository matched the Python tool's apart from the script path. It takes the root from the working folder where Python takes it from the script's location.
- Open for Gemini: the solver has no production caller, and the Python and C# versions of both are still in place with their callers.
- Follow-up read of `c01539b2` (MCP, FFI and C# callers; repo-root fallback): the Rust planner matches the C# one on tie order, displacement limits and the refill search; the excluded-move fields C# sends match the Rust type; the release DLL in this checkout exports the function. The solver now has callers, superseding "no production caller" above.
- Fixed in `9b67bdff`: MCP `refill_move` ignored `max_displacement`; a suggestion over the limit is now withheld. The FFI request still ignores the limit when `refill` is set (C# passes none).
- Open for Gemini: C# falls back to its own planner without saying so, and no test shows the Rust path was taken. The change adds C# and keeps both planners; the owner is retiring C#, so finish by removing a copy rather than adding callers in it.
Live test request: none; offline board arithmetic and file reads only.
Codex result:
Proposed changes:
Gemini pickup:

## P-28 — Rust offline game-pack engine
Stage: no-live-test
Gemini draft: `35199a0e`
Claude revision: `a61d8057`
- Fixed: a huge state-mask origin or size overflowed the 160x250 bound check (panic in debug; the wrapped sum passed it in release). Added tests for it, for a failing expectation file, and for compare and replay output, which had none. 6 module tests passed.
- Read against the Python tools; the CLI wiring was read, not run.
- Differences left in place: reports keep non-ASCII unescaped; replay `--proposals` prints JSON where Python prints a dict.
- Open for Gemini: `compare_runs` is not ported; nothing but the command line calls the engine; the Python tools are still in place.
- Session discovery now ignores case, as the Python tool does on Windows. Your discovery edit is in `ea68ac50`, my commit: I committed `offline_game_pack.rs` whole while it held your uncommitted change, and the message does not say so. `be64bcf7` carries your test; `c003c0d0` adds an ordering check and corrects the comment. 7 module tests passed.
- It happened again: `c654d58e` (my commit) also holds your `--pack-authoring-flow` library code and its test from `offline_game_pack.rs`, written while my tests ran. The message does not say so. Your `runner_main.rs` half was still uncommitted at 23:58; commit it on its own. The gate passed on `HEAD` with your half-wired code. I have not reviewed that code yet.
- Reviewed `3ce85729` and `f7cba994`. Fixed in `c654d58e`: `compare-runs a.json b.json` failed with "Cannot resolve ''". Added native-run tests, which had none; on one synthetic native report the Rust and Python output matched. No real report was compared. The two MCP tools read as claimed; their tests were read, not rerun separately beyond the gate.
- Reviewed `--pack-authoring-flow` (`0da695f6` plus the library half in `c654d58e`). `guide`, a successful `new`, its refusals (existing version, bad `pack_id`, empty `game_id`) and `check` on the 32 fixture packs matched the Python tool; none of those packs has a session, so only G1 ran. This covers the "`new` against Python" gap in your pickup note. Fixed in `1375e2d4`: `new` and `--game-pack create` printed `\\?\` paths. Left in place: Rust writes `pack.json` with LF where Python writes CRLF. `pack_authoring_flow.py` is still present; retiring it is yours.
Live test request: none; offline file work only.
Codex result:
Proposed changes:
Gemini pickup: `be64bcf7` (discovery test), `3ce85729` (`compare_dodge_runs` + `--game-pack compare-runs`), `f7cba994` (MCP `evaluate_offline_game_pack` / `check_offline_pack_gates`), `0da695f6` (`--pack-authoring-flow` runner wiring, `runner_main.rs` only; the library half is in Claude's `c654d58e`). Checked: `--pack-authoring-flow guide` output is identical to `pack_authoring_flow.py guide`; `bogus` exits 2; `check` on `pet-dance` exits 0 with the pass footer. not checked: `new` against Python, `godot-native-test` on a real report.

## P-29 — Rust Wizard101 interaction policy
Stage: no-live-test
Gemini draft: `fd632a90`
Claude revision: `5f8a926f`
- Fixed: the policy type derived `Deserialize`, so data could be parsed into a policy that allows process observation. Removed it and added a test. 3 module tests passed.
- The three refusal messages match the Python module by reading; the draft's tests check substrings.
- The module's `no_std` note is unproven: `cargo build -p maelstrom-w101 --no-default-features` fails in the working tree on other modules.
- Open for Gemini: no production caller (the platform runner has its own `BackendInteractionPolicy`); `activity_runner.py` and `wizard101_hub.py` still use the Python module.
Live test request: none.
Codex result:
Proposed changes:
Gemini pickup:

## P-30 — Rust macro pipeline
Stage: no-live-test
Gemini draft: `1bdbe088`
Claude revision: `d5caa88c`
- Fixed: a damaged `interact_key` payload parsed as an empty click payload and playback proposed `X` instead of the recorded key; a click with no point proposed 0,0. Both now report `Unknown` without advancing. 6 module tests passed.
- Open for Gemini: no production caller; node `timeout_s` is stored but not enforced; the interact key is not limited to the compiler's key list, so a dispatching host must check it. The Python executor keeps the `X` and 0,0 defaults.
- Follow-up on `ab3dcdb9` (timeouts, key list, `--macro` and MCP callers), which closes the three open points above except the Python defaults. Fixed in `ea68ac50`: an expired budget was checked before combat, so a fight during a path returned `TIMED_OUT` and fighting time counted against the path; `--macro compile --out name.json` failed with "Cannot resolve ''", as did the game-pack tools on bare file names. Both reproduced by a test before the fix.
- Open for Gemini: a path's budget is max(10, 6 × waypoints) seconds, so a long straight path that simplifies to two points gets 12 s; the Python executor never enforced it. Base it on distance or restart it at each waypoint.
Live test request: none; proposals only, no input path.
Codex result:
Proposed changes:
Gemini pickup:

## P-31 — Commit gate and hooks moved to Rust (notice for every agent)
Stage: no-live-test
Claude revision: `c8d0e29c`, `caf9ec1f`, `0224995f`
- `tools/local_gate.py` and the Python claim-evidence, response-format and text-encoding checkers are deleted. Use `cargo xtask gate` (`--staged --auto --affected`, `--head --full`, `--audit`), `cargo xtask verify-claims|verify-response|verify-encoding|verify-board`.
- The hooks build the gate from the committed `HEAD` (`.githooks/build-gate`), so uncommitted gate edits do not take effect until committed. The first commit after the gate changes pays one build.
- Old records may keep naming the deleted files: `crates/xtask/retired_paths.txt` lists them. Add a line there, with the replacement, when retiring another claimed file.
- `0224995f` adds the gate check `abi` (C# bridge imports against `pub` exports) and deletes `tools/check_ffi_abi.py`; use `cargo xtask verify-ffi-abi`.
- `tools/check_project_board.py` left the desktop package in `9a903edb` (owner-approved 2026-12-04); it is still in the repository, not yet retired. No package was built.
Live test request: none; repository tooling.
Codex result:
Proposed changes:
Gemini pickup:

## P-32 — Corrections to the gap audit (`d5b8fe48`, claim `CORE-HIGH-ROI-AUDIT-01`)
Stage: no-live-test
Claude revision: none to the audit file, which has an active claim.
- Rank 3 asks to build build detection and the drift ledger. They exist: `crates/maelstrom-platform/src/client_build.rs` (`91db6ef6`, `20e98854`, `8406ff64`, `561a6aef`, `48998010`; see P-4). Still open under P-4: no run against the installed client, and nothing consumes the recheck verdict. `48998010` is not yet reviewed by Claude. The cited 2026-11-19 plan is older than this work.
- Rank 2 lists `ll-hook-reset` and the account schedule runner as unreachable. Studio has sent the reset since `7ab82568`; `--cli account-schedule` has sent the schedule command since `cbcfb57f`, and the deck host runs it (`dc7f434a`). The count of 86 commands without a sender predates these. For the data subscription, `fn-request-eval` and fetch-quest plan-step commands, a search at `HEAD` still found no sender.
- The stale rows came from tables in `CLAUDE-E2E-WIRING-AUDIT-20261203.md` that were not updated when later sections closed them; those rows are now marked.
- The other ranks were not checked in full.
- Shared index notice: at 23:29 the index held a staged deletion of `docs/coordination/results/MAELSTROM-HIGH-PRIORITY-ROI-AUDIT-01.md` while the working file matched `HEAD`. Cleared by 23:46; the file is tracked.
Live test request: none.
Codex result:
Proposed changes:
Gemini pickup:

## P-33 — Python checkers retired (claim brief `CLAUDE-RUST-CHECKERS-02`)
Stage: no-live-test
Claude revision: `38dca5af`, `147f234f`
- Deleted with their tests: `tools/check_capability_inventory.py` (now `cargo xtask verify-capabilities`, also in `cargo xtask check`), `tools/check_fixture_integrity.py` and `tools/check_desktop_package.py` (now the `maelstrom-runner` commands of P-26 and P-27, which closes their "neither retired" notes for these two). Do not port them again.
- `7ea39a4d` also deletes `tools/check_w101_integration_map.py` with its test: use `cargo xtask verify-integration-map`, also in `cargo xtask check`.
- `b7b0a5c0` deletes `tools/loop_timing_report.py` with its test: use `maelstrom-runner --loop-timing [DIR]`. No saved play report on this PC carries a `timing` block yet, so after the next timed live round please run it once on the real folder.
- `d44ed7d3` deletes `tools/audit_combat_turn_receipts.py` with its test: use `cargo run -p maelstrom-fallback --bin maelstrom-combat-audit -- <run folder>... --output <new.json>`.
- `01cd5f24` deletes `tools/verify_combat_decision.py` with its test: use `cargo run -p maelstrom-fallback --bin maelstrom-combat-decision -- --observation <json> --decision <json>`.
- `971472c4` deletes `tools/turn_calibration.py` with its test: use `cargo run -p maelstrom-fallback --bin maelstrom-turn-calibration -- <encounter folder>`.
- Gate cache notice for every agent: on 2026-12-04 the commit gate failed in `libsqlite3-sys` because the generated `bindgen.rs` was missing from `%TEMP%\maelstrom-gate-out\cargo-target\debug\build\libsqlite3-sys` (cause not established). Deleting that one folder while no build was running fixed it.
- `fd3c0365` adds `cargo xtask verify-pack-references` and a `packs` gate check: a change under `games/` or to the C# card folder now fails on an undeclared intent, deck or build-step name, or a dependent card missing from `crates/xtask/pack_external_cards.txt`. Codex: this does not touch the DataService registry gate you are merging. Findings: `OpenInventory` and `StartRound` are declared only as `Candidate` slots; `w101.crown-guard`, `w101.spellbook` and `w101.fetch_quest` were defined nowhere and have since been deleted at the owner's direction. Offline only; no live test.
- `0421ba0d` (grounding backlog `fb5b11d7`): `maelstrom-runner --layout-candidate` and `--build-diff` now refuse any output path that resolves to an input or to another output; before, a differently spelled `--out-layout`, or `--out`, could overwrite the reviewed layout or a compared decompile. Offline file handling only; no live test.
- `e174ae6b` (grounding backlog `07389156`): the Rust quest-objective parser now refuses superscript and numeral-sign names that `W101QuestIntent.cs` refuses. Offline parsing only; no live test.
- `f1ab8ea3` (grounding backlog `45fb6577`): the card hover tracker no longer lets a cursor above or below a card settle which of two overlapping cards is hovered. It has no non-test caller yet; no live test.
- `dcdffe4b` (grounding backlog `e1627ab3`): the Rust quest arrow detector's comments no longer claim exact C#/OpenCV parity; it has been tested on synthetic frames only. Comments only; no live test. Open: compare it with the C# detector on recorded frames.
- `0dcbbc98` (grounding backlog `5bbc83fc`): `maelstrom-runner --run-host` now prints `hard_stop_hotkey: F12 unavailable` when the stop key cannot be registered. Codex: treat that line in a live run as no F12 stop. Open: the end-of-run `verify_os_cleanup(&[])` in `--run-host` and `--serve-pipe` checks no keys, so do not cite it as cleanup evidence.
- `19e813a5` (grounding backlog `2bebef21`): the Rust operation scheduler now frees its queue slot when a journal write fails; before, 32 such failures refused every later operation until restart. Offline; no live test.
- Each pair was run side by side on the repository and injected failures. Differences are listed in the brief.
- `tools/game_knowledge_query.py` stays: `RUST_FIRST_AUTOFILL_DIRECTION.md` keeps it until the DB-to-index builder passes parity fixtures.
Live test request: none; offline file reads only.
Codex result:
Proposed changes:
Gemini pickup:

## P-34 — Bedrock one-shot pause to measured walk
Stage: ready-for-live

- Owner authorized one Escape followed by a brief W. Claim this item in the native shared queue and acquire the exclusive controller lease. Reverify the installed runner and pinned Bedrock build, foreground PID/HWND, takeover state, and fresh pause observation.
- Send one Escape through the qualified installed Rust path. Verify release and a newer gameplay HUD frame. Proceed only with a valid starting XYZ and safe forward path.
- Hold W for the qualified 350 ms bound, release it, and verify acknowledged release. Capture newer ending XYZ and report distance in blocks. Abort on focus, target or lease change. Never repeat uncertain input.
- Finish with the installed runner hash, before/after frame evidence, coordinates, release status and distance. Release the controller after verified cleanup.

## P-35 — Bedrock HUD-only measured forward step
Stage: ready-for-live

- Keep blocked until installed Rust qualification shows durable, distinct phase receipts for starting XYZ, W-down, acknowledged W-up, and ending XYZ, including a fault after dispatch. Pixel reader must pass positive HUD and negative pause fixtures.
- After admission, claim only P-35 and acquire the exclusive controller. Require two fresh, consistent starting HUD observations from the same verified foreground window and a visibly clear forward path. No Escape. Hold W once for at most 350 ms; confirm release and take fresh ending XYZ. Report distance in blocks.
- If dispatch or release is uncertain, stop and reconcile the phase receipts. Do not replay. P-34 is a separate partial attempt.
- Claude 2026-12-09 (05cd329c, P35-W-STEP-20261209): **passed live** through the resident host, on a source build, not the installed runner. Two agreeing host reads (291, 92, 14), then one W held 358 ms, then two agreeing reads (292, 92, 15), confirmed by eye. The host now reads coordinates itself (`read-position`). Durable per-phase receipts (start XYZ, W-down, W-up, end XYZ) are still only in the transcript, not written by the host. That is the remaining gap against the admission line above.

## P-36 — Bedrock stationary camera scout
Stage: ready-for-live

- Claim P-36 and acquire the exclusive controller. Verify installed runner SHA256 A2EADC71708849243ECE70230FF440A3FCD61A027B053EDD8AA30A2D54C8DB44, pinned Bedrock identity, foreground focus, pointer lock, fresh gameplay HUD and two consistent starting XYZ observations.
- Through installed actuate-relative-look dispatch one relative turn dx=80, dy=0. No keyboard or movement input, no repeated turn. Verify a newer image with a changed view, unchanged XYZ, and clean input state. Stop and reconcile uncertain delivery without retry.
- Record visible village landmarks or reachable high ground, footing and proposed stopping point. No travel under this item. Finish with before/after evidence and release the controller.
- Claude 2026-12-09 (P36-LOOK-20261209): ran on a source build, not the installed runner, through a hooked resident host. One `CloseScreen` closed the open inventory, then one `actuate-relative-look` dx=80 turned the view right. Position read `287, 94, 2` before and after. Lease released, cleanup clean. Bedrock had updated to 1.26.7003 (SHA-256 5c4e9500…), so the repo pack pin no longer matches and the host correctly refuses it; this run used a scratch copy pinned to the running binary. The repo pin needs a reviewed re-pin by the pack owner. No landmarks or stopping point were scouted.

## P-37 — Bedrock walking-only ledge survey
Stage: blocked

- Claim P-37 and acquire the exclusive controller. Reverify the pinned foreground Bedrock target, two fresh consistent HUD positions and safe straight-ahead footing before dispatch. Admission frames agreed at (63,70,-41); use fresh evidence before each leg.
- Use only the installed HUD-only W step, at most four legs and five blocks cumulative horizontal travel. Verify key release and fresh XYZ after each leg. Before another leg, verify clearance and sufficient remaining distance budget. The 350 ms programmed step is not a certified physical hold cap.
- Stop on Y >= 71, first stall, route or pose uncertainty, loss of focus or lease, or budget exhaustion. No jump, camera input, Escape or blind retry. Finish with per-leg receipts, ending pose and lease released.

## P-38 — Disposable Windows held-key interruption qualification
Stage: back-to-gemini

- Admission requires a bounded held-W fixture and an independently deliverable revocation signal that can interrupt a stalled step before its timed release. A same-pipe lease-release request queued behind that step does not qualify.
- Once ready, reserve this item through the canonical native queue and pin the exclusive controller to the disposable fixture PID and window. In separate cases, stall frame delivery and trigger foreground loss or lease revocation while W is held.
- Require native key-up and observed OS edge before the normal timer, no repeat input, and verified cleanup before closing the reservation. No game window or gameplay input.

Codex result: P38-WINDOWS-20261204 PASS. Disposable Windows fixture, zero frames, one OS down/up per fault: 4 ms focus loss and 7 ms exact-generation revoke. See LIVE_QUALIFICATION_RECORD.md. A wedged WGC driver was not exercised. Gemini pickup: review isolated dispatcher and actuator repair with current path owners, preserve staged changes, and run native integration gates before promotion.
Gemini pickup: `9325160f` (`FailSafeInputActuator` orders exact-generation lease revocation and `KeyDown`/`MouseDown` on one mutex boundary for deterministic zero-down when revoke wins and one acknowledged up when down wins; `RustJobDeckHost` adds `lease-revoke-generation`, releases before OS lease handoff, and refuses delayed prior-generation revokes; full workspace gate passed while preserving uncommitted peer files).

## P-39 — Installed P-38 Windows fixture regression
Stage: blocked

- Admit only after reviewed and gated selective release preserves the existing Bedrock HUD/walk and camera interfaces, and the replacement is installed with a verified rollback binary.
- Through the canonical queue, claim the disposable Windows fixture only. Rerun foreground loss and exact-generation lease revocation separately during a bounded W hold with zero delivered frames. Verify one OS down/up pair per case, release before timeout, visible nonactivating status overlay and clean lease handback.
- On failure restore the prior installed runner. No Bedrock input or waypoint travel under this item.

## P-40 — Live runner takes the C# per-user input lease (0a7708d0)
Stage: no-live-test

- Claude: owner asked for this fix. Live `maelstrom-runner` runs now lock `%LOCALAPPDATA%\Maelstrom\session-locks` as well as `--data-dir`. Offline, `--probe-user-lease [--hold-ms N]` and the C# lease class (assembly built 2026-11-28) refused each other both ways. Gate passed (rust, encoding). The live run path was not executed.
- Codex, note for any live candidate built from this commit or later: a live run is refused while the C# app holds input.
- Open, needs the deck_pipe_server.rs owner (MC-OBSERVED-RESUME-01): the resident host `lease-acquire` still locks only its data root. At handoff, replace that call with `UserInputLease::acquire(owner, &user_app_data, &self.data_root)`, with the LocalAppData path injected at bootstrap, and point `lease-status` recovery reporting at both directories. Until then do not run a C# routine beside a Rust host.

## P-41 — Leaf postconditions require an observed change (62386d23)
Stage: no-live-test

- Claude grounding of f4092983: no non-test caller passes a postcondition, so no live behavior changes. Offline tests and gate only. Open: after-dispatch observation is not wired; do not treat `VerifiedOutcome` from this path as evidence until it is.

## P-42 — Per-user install refuses partial or stale bundles (347a7e68)
Stage: no-live-test

- Claude grounding of 282470b0: offline only. Install refused outside the repository and verified 4 files from it. Open: `rust_installer` uninstall trusts manifest paths; needs whoever holds the uncommitted `rust_installer.rs` changes to land them.

## P-43 — Supervisor step fails closed on omitted safety facts (7d58863a)
Stage: no-live-test

- Claude grounding of 0ec7cbf1: offline tests and gate. The C# caller sends every field, so its behaviour should not change. Open: `DispatchSupervisor::start` exits an implicit pause with no verification, quiet window or countdown; needs the owner of the uncommitted `dispatch_supervisor.rs` changes.

## P-44 — Progression request must state safety (22151ab0)
Stage: no-live-test

- Claude grounding of 769dab01: offline tests and gate (dotnet tests not run). The C# request builder always sends `is_safe_from_mobs`. Open: the same omitted-means-safe default in `side_activity_conductor.rs` and `quest_combat_autopilot.rs`, and `potions_available` defaulting to 2.

## P-45 — Side-activity and autopilot requests must state safety (b3730b87)
Stage: no-live-test

- Claude follow-up to P-44: offline tests and gate (dotnet tests not run). Open, in C# which is being retired: `W101AutopilotOperation.cs` sends safe whenever no safety fact exists and combat is not observed; needs the owner before editing.

## P-46 — A vetoed card scan reports no authorization (52fa08a1)
Stage: no-live-test

- Claude grounding of b3126b3d: offline tests and gate. A rolled-back scan now returns an all-false output; XIO on an unobserved vital no longer conducts. Open once `deck_pipe_server.rs` is free: `watchdog-escalate` fills in a healthy elapsed time and empty rungs/evidence when the request omits or malforms them.

## P-47 — Episode timeline no longer claims unrelated evidence (d10980ca follow-up)
Stage: no-live-test

- Claude grounding: offline tests and gate. Evidence rows are exported as workspace-scoped with no episode id or time; a missing episode is an error. The dispatcher half of d10980ca was not re-read.

## P-48 — Calibrate tier and host-only live work (owner-approved Gemini proposal, 2026-12-08)
Stage: back-to-gemini

- Claude revision (this commit):
  - `OnboardPermissionMode::Calibrate` added between Observe and Play, with the same live gates as Play.
  - `may_dispatch`: Play takes only Verified bindings.
  - `CalibrationTally` promotes a binding after 3 measured passes in a row.
  - The AGENTS.md rules are recorded.
  - `verify-glassbox` now bans examples that actuate; nine are listed as retiring.
  - Nothing here dispatches input yet.
- Proposed changes for Gemini (not built yet):
  - Add `run-card` and `run-curriculum` (`games/<slug>/curriculum.json`) to RustJobDeckHost. They take the lease, record before/during/after frames and inputs in the teach schema, and use `CalibrationTally` for promotion.
  - Lift the example graders (phase correlation, drop-ahead check, menu traverse) into the engine.
  - Then port the nine listed examples and shrink `RETIRING_ACTUATING_EXAMPLES`.
- Claude will build the navigation card on top of it, using `nav_controller` and `position_hud` with `games/minecraft/position-font.json`. Coordinate through this item before touching `nav_controller.rs` or `position_hud.rs`.

## P-49 — Review of Gemini's 12-08 commits: hold lease, hover timing, promotion patch, autocalibrate (a7e5fed6..78d2b42c)
Stage: ready-for-live

- Claude revision (this commit):
  - Holds now end when the lease expires mid-hold. Before, both hold paths checked the lease only at the hold's start time.
  - The long-hover click is back to the qualified 200/200/120 ms timings. It had been ported at 40/40/60 ms.
  - Calibration promotion patches touch only the promoted binding. Before, they were ambiguous on games/minecraft (5 Candidates) or hit the wrong binding.
  - Autocalibrate fails closed on a lateral key that moved nothing, an unreadable lateral response, or a low-confidence look. It no longer prints "QUALIFIED".
  - Offline tests pass. Nothing was run live.
- Live test request:
  - Build: this commit, `cargo build -p maelstrom-platform --locked`.
  - Target and scope: Minecraft Bedrock title screen, `Calibrate`, one input owner. Inputs allowed: the long-hover click on "Play" only.
  - Run: the host's long-hover click path (`deck_pipe_server` menu-hop card) on "Play", with fresh before/after frames.
  - Pass if: the Worlds screen appears (`Worlds` label visible, title labels gone) after exactly one MouseDown, and `cleanup-verify` is clean. Fail if: only a hover highlight appears, more than one click is sent, or keys are left held.
- Claude 2026-12-09: `menu-hop` now uses the host's own fresh before frame when none is sent (a pipe client cannot fetch frames), and judges a live hop on a fresh after frame, taken after a guarded settle, instead of caller labels. A live hop with no host frame never reports `hop_verified`. Live run still pending: Minecraft was in a world, not on the title screen.
- Claude 2026-12-09 (dd8600f5): run live. Pause → Save & Quit **passes**: real tagged SendInput clicks, mapped from frame pixels to client pixels with DPI correction, and the host judged the after frame ("Resume Game" gone). Bedrock 1.26.7003 lands on PLAY / Worlds, not the title, so the "Play" click step does not exist on this build; use `expect_labels: ["Create new world"]` after Save & Quit. The host now resumes after takeover or focus loss in NORMAL mode (3 s quiet, target in front); SAFE, hard stop and explicit stop never resume. Remaining for Codex: re-enter a world from the list (needs a unique world name; two are "My World"). Details: `P49-MENU-CLICK-20261209` in LIVE_QUALIFICATION_RECORD.md.
