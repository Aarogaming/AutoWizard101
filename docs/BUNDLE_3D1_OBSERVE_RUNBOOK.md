# Bundle 3D-1 — Live `Observe`-Only Qualification Runbook

**Who runs this:** The owner/operator in an interactive Windows `WinSta0\Default` PowerShell terminal (never from an isolated/headless agent session, never via Windows Task Scheduler).
**Safety mode:** Strictly **`Observe`** (zero keyboard/mouse actuation, zero hooks, zero game file modification).
**Goal:** Collect real-world DPI, HDR, UIPI, PE fingerprint, WGC capture, WASAPI per-PID audio, and `Shadow Mode` telemetry from **1** live target window (**Minecraft** or **Wizard101**) to qualify the 15 offline-ready Rust proposals and unlock Stage `R1` of [LEGACY_SURFACE_RETIREMENT_PLAN.md](LEGACY_SURFACE_RETIREMENT_PLAN.md).

---

## 1. Pre-Flight Checklist (Before Starting)
1. Launch **Minecraft** or **Wizard101** normally and sit in a safe, non-combat lobby/world screen.
2. Open a standard (non-elevated, unless the game itself is elevated) PowerShell window in `WinSta0\Default` at the repository root:
   ```powershell
   Set-Location F:\Modlists\AutoWizard101
   ```
3. Build `maelstrom-runner` once if not already built:
   ```powershell
   cargo build --release -p maelstrom-platform --bin maelstrom-runner
   ```

---

## 2. Step-by-Step `Observe`-Only Commands (~2 Minutes)

### Quick 1-Command Path (Recommended)
Run the offline checks (adapter select, knowledge load, `.mpck` pack + routine inspect, Observe `onboard-start`/`onboard-stop`, `cleanup-verify`) across every workspace in one shot. An offline receipt is not a live qualification: the live step is listed under `skipped_steps`, and a workspace without knowledge tables also reports that step as skipped.
```powershell
.\target\release\maelstrom-runner.exe --qualify-pack --slug all --out logs\qualify
```
Then, on `WinSta0\Default` with the target game window running, pass `--live-observe --hwnd <HWND>` to add `preflight-window` (UIPI/DPI/HDR), `capture-open`, `capture-frame-meta`, `evaluate-sensors` and `capture-close`; the receipt is written to `logs\qualify\qualification_receipt_<slug>.json`. `--live-observe` without `--hwnd` fails the receipt, because no frame can be captured:
```powershell
.\target\release\maelstrom-runner.exe --qualify-pack --slug w101 --live-observe --hwnd <HWND> --out logs\qualify
```

### Step A — Enumerate & Preflight Target Window (Zero Input)
Start `maelstrom-runner` in `Observe`-only named-pipe mode in terminal 1 (or use its CLI subcommands directly):
```powershell
.\target\release\maelstrom-runner.exe --onboard --workspace minecraft --profile dry_run
```
*(Swap `minecraft` for `w101` if qualifying Wizard101.)*

Record the emitted `AttachPacket` and verify:
- Process image path matches the expected game executable (never title-only).
- Elevation/UIPI matches (`same_integrity == true`).
- DPI scaling and DXGI HDR status are reported cleanly.

### Step B — Pin Live Executable Fingerprint (`PROP-ATTACH-01`)
For Minecraft (replaces `"game_build_fingerprint": "auto"` in `games/minecraft/manifest.json` with the live PE SHA-256 without touching the game binary):
```powershell
.\target\release\maelstrom-runner.exe --serve-pipe --pipe-name maelstrom-3d1-observe
```
In a second PowerShell window, send `preflight-window`, `adapter-pin-fingerprint`, and `shadow-record` (or launch `crates/maelstrom-ide` Studio pointed at `\\.\pipe\maelstrom-3d1-observe` in **Observe** mode):
- Verify `preflight-window` reports `ok: true` with actual client rect, DPI, and HDR tonemap state.
- Verify `adapter-pin-fingerprint` outputs the 64-hex PE SHA-256.
- Run 30–60 seconds of `Observe` / `Shadow Mode` while you play manually so `WGC` + `WASAPI` + `evaluate-sensors` + `shadow-record` log real frames, audio band energy, and disagreement bookmarks.

### Step C — Verify Native `rmcp` MCP Server (`Stage R1` Gate)
Verify the native 46-tool Rust MCP server responds cleanly in `Observe` ceiling:
```powershell
.\target\release\maelstrom-runner.exe --serve-mcp
```
*(Press `Ctrl+C` after verifying startup or run 1 `list_tools` / `host_status` probe from your MCP client.)*

---

## 3. Evidence to Hand Back to the Agent (Offline Analysis)
Drop or paste the generated **redacted** artifacts into the conversation (never paste raw credentials or account emails; run `repro-redact-text` if unsure):
1. The `AttachPacket` / `preflight-window` JSON output (DPI, HDR, UIPI, client rect).
2. The `adapter-pin-fingerprint` SHA-256 output (for `games/minecraft/manifest.json`).
3. The `.audit.jsonl` / `shadow-record` summary or any `Unknown` / sensor-miss screenshots.

Once those receipts are reviewed and any DPI/HDR/timing deltas are patched offline, **Stage `R1`** (retiring `tools/maelstrom_mcp_server.py`; `tools/skeleton_autofill.py` was already removed on 2026-12-02) can be executed cleanly.
