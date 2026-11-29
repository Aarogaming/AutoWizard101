# Codex Live Testing Handoff — 2026-11-28

## 1. Current State & Why This Handoff Exists
- **Offline stages 1–5 complete & gate-verified**: Clean working tree with all 172 previously dirty/untracked files reconciled and committed (`5b5af286`, `0390f37f`, `a5c093e7`, `e047a4e1`), `PoseReaderSha256` & `WorkerSha256` pins synchronized, `MaelstromSessionRecorder` + `DecisionRecord` FFI bindings wired (`34a13e82`), `JobDeckHost` wired to `MaelstromHostLifecycle` / `W101LifecycleAdapter` / `SchedulerActuationSeam` / `OnboardingRegistry.ImportAdapterManifest` / `W101LiveQualificationHarness` (`ac692646`), CI parity & security hygiene landed (`8794678b`), and offline counterfactual weight tuning wired into `tools/replay_decision_tuner.py` + `tools/replay_scorecard.py`.
- **Offline live-qualification pre-flight passes**: `python tools/prepare_live_qualification.py` reports `"readyForLiveQualification": true` (`calib.json`, `hud-calib.json`, `target/release/maelstrom_ffi.dll`, `ProjectMaelstrom.dll`).
- **Why live execution is handed off to Codex**: The Gemini agent shell runs on isolated sandbox desktop `WinSta0\exebox-EXLMCS5IZUAAMT354TNIK7K2JA` (`EnumWindows` returns `0` windows, and `--deck-api` fails with `PipeOptions.CurrentUserOnly`: `"Could not connect to the pipe because it was not owned by the current user."`). Codex runs in the signed-in interactive desktop session (`Session 1`) where both `WizardGraphicalClient` and `--deck-host` are directly reachable.

## 2. Observed Live Session Targets (2026-11-28)
- **Wizard101 Client**: `WizardGraphicalClient.exe`
  - `PID`: `45312`
  - `HWND`: `79631084`
  - `startedUtcTicks`: `639314904274092250`
  - Observed state: Character selection screen; `wizwalker-check` exited `0` (`"Client reports not loading. This does not prove the wizard is ready to play."`).
- **Maelstrom Deck Host**: `ProjectMaelstrom.exe`
  - `PID`: `42136` (`SessionId 1`)
  - `DataRoot`: `C:\Users\aarog\AppData\Local\Maelstrom`
  - `StopFile`: `C:\Users\aarog\.codex\worktrees\quest-potion-integration\AutoWizard101\.local\windows-environment-host\stop-host`

## 3. Recommended Live Testing Sequence for Codex

### Step 0 — Disposable App Lifecycle Qualification (`DisposableWindowLifecycleAdapter`)
Before touching W101 live inputs, qualify `MaelstromHostLifecycle` (`start → discover → attach read-only → lose client → reattach`) against a disposable desktop app (e.g. `notepad.exe`) in `WinSta0\Default`:
1. Confirm zero-input read-only attach (`InputLeaseHeld == false`), 2-window target picker (`TargetPickerRequired`), and `Pause` preservation across client restart with zero stale facts crossing sessions.
2. Only after qualifying this lifecycle cleanly, wire `MaelstromSignInStartup` (non-WTS per-user Startup folder shortcut) against a stable installed build.

### Step A — Verify Live Host, Lifecycle & Start Read-Only Analysis Recording (Zero Gameplay Input)
Run from the interactive desktop session (`WinSta0\Default`):
```powershell
$exe = "ProjectMaelstrom\ProjectMaelstrom\bin\Release\net9.0-windows10.0.22621.0\ProjectMaelstrom.exe"
$dataRoot = if ($env:MAELSTROM_DATA_ROOT) { $env:MAELSTROM_DATA_ROOT } else { Join-Path $env:LOCALAPPDATA "Maelstrom" }

# 1. Confirm window identity & lifecycle state via --deck-api
Set-Content -Path ".local\codex_life_req.json" -Value '{"command":"lifecycle","arguments":{}}' -Encoding Ascii
& $exe --deck-api $dataRoot ".local\codex_life_req.json" ".local\codex_life_res.json"

# 2. Enable bounded, sanitized JSONL session & DecisionRecord logging
Set-Content -Path ".local\codex_rec_req.json" -Value '{"command":"record-session","arguments":{"path":".local/live-analysis-session.jsonl"}}' -Encoding Ascii
& $exe --deck-api $dataRoot ".local\codex_rec_req.json" ".local\codex_rec_res.json"

# 3. After playing normally, score & tune offline (zero live input):
python tools/replay_decision_tuner.py .local/live-analysis-session.jsonl --output .local/live-scorecard.json
python tools/replay_scorecard.py .local/live-scorecard.json
```

### Step B — Character Selection (`character-roster` / `character-enter` / `character-verify`)
Use `MaelstromCli` against the pinned window (`--window 79631084 --process-id 45312 --started-utc-ticks 639314904274092250`) with `--enable-client-observation --enable-ui-tree --enable-module-actions --workspace games\w101` and a `--selection` JSON for the target wizard slot:
1. Run `character-roster` to inspect available wizard slots on the character-select screen.
2. Run `character-enter` with the chosen wizard slot `--selection` file.
3. Run `character-verify` to confirm the wizard entered the world and is in verified native Idle (`not loading`).

### Step C — Bounded Qualification Gates (Ascending Blast Radius)
Follow [LIVE_QUALIFICATION_PLAYBOOK.md](LIVE_QUALIFICATION_PLAYBOOK.md) in order, stopping immediately and logging evidence under `.local/` if any cleanup or native Idle check fails:
1. **Gate A (`W101-DANCE-VISIT-02`)**: Pet Pavilion Dance sigil (`snacks=none`, no-feed exit, reward dismissal, verified native Idle).
2. **Gate B (`W101-FISHING-LIVE-01`)**: Commons pond WASAPI acoustic splash (`<150ms` `SPACE` catch) + Silver Chest (`ESCAPE` guard on Crown prompt).
3. **Gate C (`W101-GARDENING-LIVE-01`)**: Garden center anchor canary vision (`>=0.90` conf, Wilt-Revive `>=0.80` Elder guard, `SwitchWizardSlot`).
4. **Gate D (`W101-NAVIGATION-01` & `W101-COMBAT-QUALIFY-11`)**: Commons pose progression (`w101_pose_reader.read_pose_calibrated`) + solo Unicorn Way encounter (`combat.inspect-hand`, card/enchant/utility play, normal Victory exit, quest increment).

## 4. Safety & Coordinator Notes
- **No Windows Task Scheduler**: Do **not** use Windows Task Scheduler (`schtasks`, `Register-ScheduledTask`, or Task Scheduler COM APIs) to start `--deck-host`, cross desktop boundaries, or schedule recurring Maelstrom runs. Launch `--deck-host` / `--deck-api` directly from an explicit user-authorized interactive session (`WinSta0\Default`), and keep any recurring scheduling inside Maelstrom's own in-process `OperationScheduler` / `W101AccountScheduleRunner`.
- **Safety boundaries**: Keep exact window pin (`WizardGraphicalClient` PID `45312` / HWND `79631084`), stop-file readiness, single input owner, and `ESCAPE` guard on Crown Shop / Elixir prompts.
- **Shared checkout / board note**: `python tools/check_project_board.py` currently reports 5 overlapping active claims in the shared checkout (`JobDeckHost.cs`, `W101MenuRecognition.cs`, `JobDeck.cs`, `crates/maelstrom-platform/Cargo.toml`, `crates/maelstrom-platform/src/combat_fusion.rs`). Leave other workers' dirty/claimed files untouched; coordinate integration of those shared files separately.
