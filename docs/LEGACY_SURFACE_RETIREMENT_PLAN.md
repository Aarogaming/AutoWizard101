# Legacy Surface Retirement Plan (Single-Rust-Host Cutover)

**Scope:** Staged retirement of transitional C# WinForms, C# named-pipe host, C# installer, and Python worker surfaces in favor of the canonical pure-Rust runtime (`crates/maelstrom-*`).
**Baseline:** Branch `maelstrom/rust-architecture-v1` (`HEAD` `36a84009`), **94** `RustJobDeckHost` named-pipe commands, **44** native `rmcp` MCP tools (`25` `Observe`, `18` `Propose`, `1` `Actuate`), **56/56** C# `DllImport` parity, and **0** `unwrap_expect` / **0** `undocumented_unsafe` across all 8 Rust crates (`tools/glassbox_baseline.json`).

---

## 1. Transitional Surface Inventory

| Surface | Files | Size | Canonical Rust Replacement | Current Parity & Blocker |
| --- | --- | ---: | --- | --- |
| **Python MCP Server** | `tools/maelstrom_mcp_server.py` | 1,632 lines | `crates/maelstrom-platform/src/mcp_host.rs` (**44** `rmcp` tools, `McpToolPrivilege` + `PermissionPolicy`) | Exceeds legacy parity (`44` vs `31`). Blocked only on 1 live `Observe` session smoke-check (`Bundle 3D-1`). |
| **Python Autofill Worker** | `tools/skeleton_autofill.py` | 452 lines | `crates/maelstrom-core/src/skeleton_autofill.rs` (`--autofill-skeleton`, pipe + MCP) | **Removed 2026-12-02** (owner decision, ahead of Stage R1): field-level parity recorded in `crates/maelstrom-core/tests/autofill_python_parity.rs`. |
| **C# Named-Pipe Host** | `ProjectMaelstrom/ProjectMaelstrom/Utilities/JobDeckHost.cs` | 1,374 lines | `crates/maelstrom-platform/src/deck_pipe_server.rs` (`RustJobDeckHost`, **94** commands, 4-byte LE framing) | Exceeds 50-command parity. Blocked on live `Observe` + bounded `Play` soak (`Bundle 3D-1/3D-2`). |
| **C# WinForms UI & Tray** | `MaelstromHomeForm.cs` (442), `MaelstromTrayHost.cs` (294), `Program.cs` (73), `MaelstromCli.cs` (953) | 1,762 lines | `crates/maelstrom-ide` (`StudioShellState`, `Win32TrayIcon`, `TrayHostController`, `maelstrom-runner`) | Offline E2E complete. Blocked on live W101 Gap 4 + Minecraft `Bundle 3D-2` soak. |
| **C# Installer (`MaelstromSetup.exe`)** | `Installer/` (`InstallEngine.cs`, `SetupForm.cs`, `Installer.csproj`, etc.) + `scripts/build_installer.ps1` | ~38 KB | `crates/maelstrom-platform/src/rust_installer.rs` + `scripts/build_desktop_rust.ps1` | Offline install/uninstall verified. Blocked on first live per-user Rust bundle smoke test (`Bundle 3D-2`). |
| **C# FFI Bridge & Adapter Shell** | `MaelstromRustBridge.cs` (1,259), `GameAdapterSkeleton.cs` (699), `GameAdapterRegistry.cs` (300) | 2,258 lines | Direct in-process Rust calls (`maelstrom-core` + `maelstrom-platform` + `maelstrom-reflex`) | Retire together with WinForms / `JobDeckHost.cs` at Stage R3. |

---

## 2. Staged Cutover Gates (R0 → R3)

No shipped surface is deleted before its Rust replacement passes the corresponding live gate.

### Stage R0 — Freeze & Deprecate *(Available Immediately, Zero Live Risk)*
- **Policy:** Feature-freeze `tools/maelstrom_mcp_server.py`, `JobDeckHost.cs`, `MaelstromHomeForm.cs`, and `Installer/`. Only bug/security fixes or parity-test updates are allowed.
- **Signals:** Keep `docs/RUST_MIGRATION_PROGRESS.md` and `docs/coordination/PROPOSED_CHANGES.md` explicitly marking C#/Python hosts as transitional.
- **Gate:** `python tools/local_gate.py --head --full` stays green with zero new dual-host drift.

### Stage R1 — Retire Python Runtime Workers *(After `Bundle 3D-1` Live `Observe` Qualification)*
- **Prerequisite:** 1 owner-authorized `Observe`-only live session against Minecraft or Wizard101 verifying `maelstrom-runner --serve-mcp` (`44` tools), `adapter-pin-fingerprint`, `preflight-window`, `WGC` + `WASAPI`, and `shadow-record`.
- **Actions:**
  1. Switch MCP launch documentation/configs from `tools/maelstrom_mcp_server.py` to native `rmcp` (`maelstrom-runner --serve-mcp`).
  2. Archive/remove `tools/maelstrom_mcp_server.py` and migrate any remaining Python-only contract tests to Rust `mcp_host.rs` tests.
  3. Freeze `tools/skeleton_autofill.py` as a golden-fixture generator or remove it once `skeleton_autofill.rs` parity fixtures are permanently checked in. (Fixtures checked in 2026-12-02: `crates/maelstrom-core/tests/fixtures/autofill-python-oracle.jsonl`, zero field differences apart from two deliberate Rust changes; see `PROP-AUTOFILL-RUST-01`. Removed 2026-12-02 together with its test and the corpus generator.)
- **Retained Python Tools:** Governance and offline analysis scripts (`tools/local_gate.py`, `tools/check_glassbox.py`, `tools/check_project_board.py`, `tools/check_response_format.py`, `tools/replay_scorecard.py`, `tools/adapter_manifest.py`) remain — they are tooling, not runtime hosts.

### Stage R2 — Switch Packaging & Retire `MaelstromSetup.exe` *(After `Bundle 3D-2` Live Bounded `Play`)*
- **Prerequisite:** Live bounded `Play` qualification passes on Minecraft (`Sprint`/`Sneak`, `CursorLockGuard`, verified cleanup) and Wizard101 (Gap 4 `ScopedHookTransaction`, Pet Dance / Fairgrounds under `docs/W101_CLIENT_SIDE_EXCEPTION_20261110.md`), plus 1 clean install/uninstall cycle via `scripts/build_desktop_rust.ps1`.
- **Actions:**
  1. Promote `scripts/build_desktop_rust.ps1` as the primary release packager in `PACKAGING.md`.
  2. Remove `Installer/`, `Installer.Tests/`, and `scripts/build_installer.ps1`, and drop the `Installer.Tests` job from `.github/workflows/ci.yml`.

### Stage R3 — Final Single-Rust-Host Cutover *(Retire WinForms, `JobDeckHost.cs` & C# Bridge)*
- **Prerequisite:** Stage R2 complete + 1 full operator cycle run end-to-end from `crates/maelstrom-ide` Studio + `Win32TrayIcon` with zero fallback to WinForms.
- **Actions:**
  1. Remove `MaelstromHomeForm.cs`, `MaelstromTrayHost.cs`, `JobDeckHost.cs`, `MaelstromCli.cs`, `GameAdapterSkeleton.cs`, `GameAdapterRegistry.cs`, and `MaelstromRustBridge.cs` (or archive `ProjectMaelstrom/` if kept as historical reference).
  2. Update `tools/local_gate.py` to remove the `MaelstromRustBridge.cs` `DllImport` parity check and `dotnet` build/test step once no C# runtime target remains.
  3. Slim or retire `crates/maelstrom-ffi` if no external C-ABI consumer remains.

---

## 3. Rollback & Safety Invariants
- Never bypass `tools/local_gate.py` during any retirement commit.
- Never remove a live-qualified C# path until the corresponding Rust path has recorded `Bundle 3D` evidence in `docs/coordination/PROPOSED_CHANGES.md` and `docs/RUST_MIGRATION_PROGRESS.md`.
- Preserve `AGENTS.md` single-input-owner, hard-stop, and verified-cleanup guarantees across every transition.
