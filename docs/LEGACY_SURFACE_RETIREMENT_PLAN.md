# Legacy Surface Retirement Plan & Cutover Ledger (Single-Rust-Host)

**Scope:** Retirement ledger for the transitional C# WinForms application, C# named-pipe host, C# installer, C-ABI FFI crate, Node-RED package, and Python worker/launcher surfaces in favor of the pure-Rust workspace (`crates/maelstrom-*` + `MaelstromNavigation`).
**Current Baseline (`2026-12-06`):** **8** Rust workspace crates, **0** tracked C# files, **0** Node-RED files, **0** FFI bridge crates, **85** privilege-gated native `rmcp` MCP tools (`51` `Observe`, `33` `Propose`, `1` `Actuate`), **16/16** Marionette per-game verbs with **0** open gaps (`marionette.rs`), and **0** `unwrap_expect` / **0** `undocumented_unsafe` / **0** `missing_module_header` (`cargo xtask check`).

---

## 1. Completed Retirements

| Retired Surface | Commit | Canonical Rust Replacement | Notes |
| --- | --- | --- | --- |
| **Python Autofill Worker (`tools/skeleton_autofill.py`)** | `2026-12-02` | `crates/maelstrom-core/src/skeleton_autofill.rs` (`--autofill-skeleton`, pipe + MCP) | Parity pinned against `autofill-python-oracle.jsonl` (`autofill_python_parity.rs`). |
| **Python Commit Gate & Governance Checkers (`local_gate.py`, `check_claim_evidence.py`, `check_ffi_abi.py`, `check_capability_inventory.py`, `check_w101_integration_map.py`, `check_project_board.py`, `adapter_manifest.py`)** | `c8d0e29c`..`25b0a0cf` | `crates/xtask` (`cargo xtask gate`, `verify-board`, `verify-claims`, `verify-packs`, `check`) + `maelstrom-core::adapter_manifest` | Enforced via `.githooks/pre-commit` and CI `rust-tests`. |
| **C# WinForms App, `JobDeckHost.cs`, `Installer/`, `DevTools/*`, `MaelstromBot.Server/` (1,117 `.cs` files)** | `ad62e004` -> `2026-12-05` | `crates/maelstrom-platform` (`RustJobDeckHost`, `rust_installer.rs`, `tray_host.rs`) + `crates/maelstrom-ide` (`maelstrom-rust-preview`) | Owner-directed immediate source cutover ([CSHARP_RETIREMENT_20261205.md](CSHARP_RETIREMENT_20261205.md)). Installed copies outside git were not modified; C#-only cards remain unimplemented until written in Rust. |
| **Node-RED Integration (`integrations/node-red/`, 16 files + CI `node-tests`)** | `6cf04b8e` | Native `rmcp` MCP server (`mcp_host.rs`) + `StudioShellState` (`crates/maelstrom-ide`) | Zero remaining JS/Node runtime dependencies in CI. |
| **Python MCP Server (`tools/maelstrom_mcp_server.py`) & `Launch Maelstrom MCP.cmd`** | `b0764ecc` | `maelstrom-runner --serve-mcp` (`crates/maelstrom-platform/src/mcp_host.rs`) | Privilege-tiered (`Observe` default ceiling). |
| **C-ABI Bridge Crate (`crates/maelstrom-ffi`)** | `f895bfdf`, `797766e6` | Direct in-process Rust crate calls + `MasterRegistry` (`maelstrom-core`) | Retired after `MaelstromRustBridge.cs` removal; `Cargo.lock` synced. |
| **Headless Diego, Game-Pack, Knowledge DB & Live-Prep Python CLIs (27 files incl. `diego_observer.py`, `diego_report.py`, `create_game_pack.py`, `game_knowledge_*.py`, `prepare_live_qualification.py`)** | `55314a2a`..`25b0a0cf` | `offline_diego_tools.rs`, `offline_game_pack.rs`, `knowledge_db.rs`, `client_preflight.rs`, and `crates/maelstrom-ide/src/studio_shell.rs` | `Launch Game Pack Workshop.cmd` and `Launch Diego Observer.cmd` now launch `maelstrom-rust-preview.exe`; CI runs the Rust scorecard directly (`cargo xtask check`). |

Every retired path is recorded in [retired_paths.txt](../crates/xtask/retired_paths.txt) so historical claim and board evidence checks continue validating cleanly.

---

## 2. Remaining Python Footprint & Drain Rules

- **Current `tools/` scope:** Offline Dodge curriculum/study scripts, legacy W101 offline trace/calibration analyzers, and shared fixture helpers (`game_packs.py`, `game_session.py`, `diego_vision.py`, `replay_scorecard.py`) still imported by remaining `tools/tests/test_*.py` suites.
- **No new Python or C#:** All new runtime, UI, inspection, and verification code is written exclusively in Rust (`AGENTS.md`).
- **Retirement gate for remaining `tools/*.py`:** Before deleting any remaining Python module, verify zero remaining `import` callers in `tools/`, preserve or port any `test_*` function name cited by `docs/coordination/results/*.md`, map the path in `crates/xtask/retired_paths.txt`, and pass `cargo xtask gate --head --full`.

---

## 3. Runtime Safety & Live-Qualification Invariants
- Source retirement never implies live gameplay qualification; live `Observe` and bounded `Play` remain gated by [PIPELINE.md](coordination/PIPELINE.md) and [LIVE_QUALIFICATION_RECORD.md](coordination/LIVE_QUALIFICATION_RECORD.md).
- `RustJobDeckHost` and `maelstrom-runner` interlock both `%LOCALAPPDATA%\Maelstrom\session-locks\game-input.lock` (`UserInputLease`) and `<data_root>/operations/scheduler.lock` (`DurableOperationScheduler`), preserving single-input-owner, hard-stop, and verified-cleanup guarantees across any already-installed legacy binary on the same machine.
