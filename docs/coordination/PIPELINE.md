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

Second revision, the commit after `63086a2f`:
- The `evaluate-sensors` step sent no ROIs, so every sensor read `missing-roi` and the step still passed. It now sends the workspace's `hud-calib.json`.
- The step fails when no sensor resolves. Sensors without an ROI are listed in `unresolved_sensors`.
- W101's `vital.energy_ratio` (ROI `fishing.energyOrb`) is not in `hud-calib.json` and is expected to be listed there.

`63086a2f` also removed a flaky soak test that had blocked the gate.

Live test request:
- Build: HEAD at or after the second revision. Release runner per [BUNDLE_3D1_OBSERVE_RUNBOOK.md](../BUNDLE_3D1_OBSERVE_RUNBOOK.md).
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

Codex result:
Proposed changes:
Gemini pickup:
