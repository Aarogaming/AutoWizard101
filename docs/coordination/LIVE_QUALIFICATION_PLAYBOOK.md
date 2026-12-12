# Wizard101 Live Qualification Playbook (Step 3 Preparation)

This playbook prepares bounded, operator-authorized live runs against `WizardGraphicalClient.exe` once offline integration & calibration checks pass.

> **Safety Boundary:** Every live trial requires an explicit foreground/window identity pin (`WizardGraphicalClient`), stop-file / hard-stop hotkey readiness, single input lease ownership, and clean post-run verification of native Idle. Crown Shop and Elixir purchase prompts are unconditionally blocked via `ESCAPE`.

## 1. Pre-Flight Checklist (Run Offline First)

1. Validate calibration and runtime binaries:
   ```powershell
   python tools/prepare_live_qualification.py
   python tools/perception_calibrator.py show w101
   ```
2. Verify native Rust FFI & .NET builds:
   ```powershell
   cargo build --release --locked --offline -p maelstrom-ffi
   $env:DOTNET_PROCESSOR_COUNT='2'; dotnet build ProjectMaelstrom/ProjectMaelstrom/ProjectMaelstrom.csproj -c Release --no-restore -m:1 -p:UseSharedCompilation=false -warnaserror
   ```
3. Confirm Windows audio loopback is active on the Wizard101 output device (for Acoustic Fishing `W101AcousticSplashListener`).

## 2. Calibrating HUD Coordinates (`games/w101/hud-calib.json`)

- Capture a reference 16:9 Wizard101 window frame (`--cli ui-tree-watch` or Workshop capture).
- Verify normalized `[0..1]` ROIs in `games/w101/hud-calib.json` for:
  - `fishing`: `energyOrb`, `lureHotbarSlot0`, `pondScanArea`, `rewardDismissArea`
  - `silverChest`: `board`, `catchPlayfield`, `rewardArea`
  - `petGames`: `board`, `skipSnackButton`, `feedSnackButton`
  - `characterSelect`: `footer`, `slotCenters`, `playButton`
  - `spellbook` & `backpack`: `deckGrid`, `archmasteryStrip`, `itemListArea`, `bazaarSellButton`
  - `gardenCanary`: `progressBarRoi`, `needBadgeStripRoi`

## 3. Bounded Live Qualification Sequence

**Naming disambiguation:** the `Gate A–D` identifiers below are Wizard101 gameplay qualification suites. They are distinct from the SQVS engineering `Gate A–F` in [SQVS.md](../SQVS.md) §2.

Run suites in ascending blast radius; stop immediately and log evidence under `.local/` if any cleanup check fails:

1. **Gate A — Pet Dance Visit (`W101-DANCE-VISIT-02`)**
   - Stand outside Pet Pavilion Dance sigil (`snacks=none` no-feed exit only).
   - Verify round completion, no-snack exit, reward dismissal, and verified native Idle.
2. **Gate B — Acoustic WASAPI Fishing + Silver Chest (`W101-FISHING-LIVE-01`)**
   - Stand facing Commons pond; confirm `W101AcousticSplashListener` triggers `<150 ms` on splash and presses `SPACE` cleanly.
   - Open a Silver Chest (`ShockALock` / `CatchAKey`) and confirm solver convergence or clean bounded bailout + Crown prompt `ESCAPE` guard.
3. **Gate C — Gardening Canary Vision & Multi-Wizard Circuit (`W101-GARDENING-LIVE-01`)**
   - Stand at house garden center anchor facing synced canary plot.
   - Verify `W101GardenCanaryVision` confidence `>= 0.90` and Wilt-Revive `>= 0.80` Elder freeze guard before dispatching `TendNeeds` / `HarvestAll` / `SwitchWizardSlot`.
4. **Gate D — Overworld Navigation & Combat/Quest Autopilot (`W101-NAVIGATION-01`, `W101-COMBAT-QUALIFY-11`)**
   - Verify pose progression via calibrated `w101_pose_reader.read_pose_calibrated`.
   - Enter solo Unicorn Way encounter -> verify live hand vision (`combat.inspect-hand`), card/enchant/utility play (`Aura`/`Global`/`Cleanse`/`Pierce`/`Reshuffle`), normal Victory exit, and Quest objective increment via `W101AutopilotOperation`.
