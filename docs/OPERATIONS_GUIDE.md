# Maelstrom Operations Guide

This guide covers day-to-day operation of Maelstrom on Windows: starting the single-owner host/tray service, running CLI checks, capturing read-only live-analysis logs, tuning decision weights offline, and troubleshooting.

> **Hard Policy — No Windows Task Scheduler:** Never use `schtasks`, `Register-ScheduledTask`, or Task Scheduler COM APIs to launch `--deck-host`, `--deck-tray`, or recurring runs. Always launch interactively in `WinSta0\Default` (or via Maelstrom's in-process scheduler / per-user Startup folder shortcut once qualified).

---

## 1. Desktop UI & Taskbar Tray Service

- **Full Desktop Window (`Maelstrom.exe`)**: Opens `MaelstromHomeForm` with:
  - **Open game workspace · Observe** / **Game Pack Workshop** / **Card collection & Routine Deck (`JobDeckForm`)**
  - **Check Host Lifecycle**: refreshes `MaelstromHostLifecycle` status (`Waiting`, `AttachedReadOnly`, `PlanningHandActive`, `Paused`, `Stopped`).
  - **Start / Stop Analysis Recording**: attaches/detaches `MaelstromSessionRecorder` to `MaelstromDataHub` for sanitized JSONL logging.
- **Taskbar Tray Host (`--deck-tray`)** *(single-owner background host in `WinSta0\Default`)*:
  ```powershell
  $exe = "ProjectMaelstrom\ProjectMaelstrom\bin\Release\net9.0-windows10.0.22621.0\ProjectMaelstrom.exe"
  $dataRoot = "$env:LOCALAPPDATA\Maelstrom"
  $stopFile = "$dataRoot\stop-host"
  if (Test-Path $stopFile) { Remove-Item $stopFile }
  Start-Process -FilePath $exe -ArgumentList @("--deck-tray", $dataRoot, $stopFile)
  ```
  - Enforces single-instance ownership (`Local\MaelstromDeckHostSingleOwner` mutex + `JobDeckWire` pipe).
  - Right-click the tray icon for **Start/Stop Analysis Recording**, **Open Spellbook**, **Open Maelstrom Home**, **Stop Active Operations**, or **Exit Maelstrom Host**.

---

## 2. Ergonomic CLI Quick Reference

```powershell
# Print quick usage to stdout (no --output file required)
& $exe --help
& $exe --cli help

# Run offline live-qualification preflight (calib.json, hud-calib.json, FFI DLL, OCR)
& $exe --cli preflight --workspace .

# Query running --deck-host / --deck-tray lifecycle & attached client
& $exe --cli lifecycle --data-root $dataRoot

# Start / stop sanitized JSONL live-analysis recording on the running host
& $exe --cli record-start --data-root $dataRoot --record-path .local\live-analysis.jsonl
& $exe --cli record-stop --data-root $dataRoot
```

For bounded observation and card execution commands (`windows`, `wizwalker-check`, `ui-tree-watch`, `character-roster`, `character-enter`, `quest-journal`, `fairgrounds-visit`), pass `--output <new-report.json>`.

---

## 3. Read-Only Live Analysis → Offline Tuning Loop

1. **Record read-only live analysis** while playing normally (zero gameplay input sent by Maelstrom):
   - Start `--deck-tray` (or `--deck-host`) in `WinSta0\Default` and enable **Start Analysis Recording** (or `--cli record-start`).
   - `MaelstromSessionRecorder` writes sanitized, log-rotated JSONL (`domain_event` + `decision_record`) without stalling `MaelstromDataHub`.
2. **Evaluate & tune offline** (zero live client required):
   ```powershell
   python tools/replay_decision_tuner.py .local\live-analysis.jsonl --output .local\live-scorecard.json
   python tools/replay_scorecard.py .local\live-scorecard.json
   ```
   - Unlabeled decisions remain `unscored`; counterfactual weight comparisons never fabricate `verified` outcomes.

---

## 4. Verification & Troubleshooting

- **Pre-commit / repo-wide gate**:
  ```powershell
  python tools/local_gate.py --head --full
  python tools/check_project_board.py --allow-missing-local --strict-claims
  powershell -NoProfile -ExecutionPolicy Bypass -File scripts/scan_for_secrets.ps1
  ```
- **Common blockers**:
  - `"Could not connect to the pipe because it was not owned by the current user"`: `--deck-api` / `--cli lifecycle` must run in the same signed-in `WinSta0\Default` user session and integrity level as `--deck-host` / `--deck-tray`.
  - `"Reviewed pose reader changed"`: Re-run `python -m unittest tools.tests.test_w101_ui_tree` to verify SHA-256 pins across `tools/w101_pose_reader.py`, `tools/w101_ui_tree.py`, `tools/fixtures/w101_ui_tree_review.json`, and `W101UiTreeOperation.cs`.
  - **Emergency stop**: Create the `<stop-file>` (`New-Item $stopFile -ItemType File`) or use the tray menu **Stop Active Operations** / **Exit Maelstrom Host**.
