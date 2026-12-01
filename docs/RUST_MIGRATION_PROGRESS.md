# Pure-Rust Live Host & Adapter Readiness Progress

Living tracker on branch `maelstrom/rust-architecture-v1` (updated as slices land and pass `python tools/local_gate.py --head --full`).

## 1. Pure-Rust Live Host Gaps (C# / Python Phase-Out)

| # | Gap | Status | Landed in Rust (`crates/*`) | Remaining Work |
| --- | --- | --- | --- | --- |
| **1** | **WGC Capture + WASAPI Per-PID Audio + Adapter Sensors** | `in_progress` | `wgc_capture.rs` (`5d2c0a90`), `wasapi_loopback.rs` (`WasapiLoopbackPump` + `ProcessAudioRing` + `goertzel_cue_energy`), `winrt_ocr.rs` (`ab4e729c`), `adapter_sensors.rs` (`91979bbd`), all wired into `RustJobDeckHost` (`capture-*`, `audio-loopback-start/stop/status`, `audio-ring-push`, `audio-cue-probe`, `evaluate-sensors`, `host-tick`) | Live-window WGC + WASAPI soak qualification. |
| **2** | **Durable `OperationScheduler`, OS Lease & LL Hooks** | `in_progress` | OS byte-0 `input_lease.rs` (`519ee0a3`), `SendInputScanCodeBackend` + relative mouse (`519ee0a3`, `91979bbd`), `HardStopHotkeyGuard` (`5bbc83fc`, wired into `--run-host`), `DurableOperationScheduler` (`2bebef21`), `LlHookThreadGuard` (`bf7d558b`), `--serve-pipe` + `--run-host` (`--slug`, `--hwnd`, `--with-ll-hooks`, `verify_os_cleanup`) | Live game target soak qualification. |
| **3** | **50-Command `JobDeckHost` Named-Pipe Parity** | `in_progress` | `DeckPipeServer` 4-byte LE framing (`f898567c`), persistent `serve_named_pipe_loop` (`bf7d558b`), stateful `RustJobDeckHost` (**55 commands** committed at `b368f752`; +4 `w101-decode-*`/`w101-pet-dance-exit-eval` in working tree) | Live W101 session soak & remaining minigame commands. |
| **4** | **Live W101 / Pet Dance / Fairgrounds Loops & `w101_ui_tree`** | `in_progress` | `ScopedHookTransaction` (`7a3e7736`), `Win32ReadOnlyMemoryReader` (`ReadProcessMemory`), `decode_actor_pose`/`zone`/`duel_struct`/`client_registry_identity`, `evaluate_dance_game_exit` (pipe wiring staged in working tree alongside `CORE-ADAPTER-QUAL-01`) | Port full live W101/Pet Dance/Fairgrounds execution loops and complete live re-qualification under `W101_CLIENT_SIDE_EXCEPTION_20261110.md`. |
| **5** | **Production Rust Studio UI, Tray & Installer** | `in_progress` | `StudioShellState` (`519ee0a3`), pack validator + load/save UI, `Win32TrayIcon` + `TrayHostController` + Studio tray badge, `StudioShellState` pipe controls + install/verify/uninstall UI, default pipe wired in `MaelstromIdeApp`, `rust_installer.rs` (`--install-user`, `--verify-install`, `--uninstall-user`) | Retire remaining WinForms forms & `MaelstromSetup.exe` after Gap 4. |

## 2. Adapter Readiness (`PROP-ATTACH-01`, `PROP-FACTS-01`, `PROP-KEYMAP-01`, `PROP-LOOK-01`, `PROP-ACTUATION-01`)

- **`PROP-ATTACH-01`** (`implementing`): `AdapterManifest::validate_live_qualification_ready` (`91979bbd`) + `TargetIdentityRule` / `verify_target_identity` + `preflight-window` pipe command. Next: pinned fingerprint in `games/minecraft/manifest.json`.
- **`PROP-FACTS-01`** (`implementing`): `build_fact_definitions`, `resolve_inherited_skills` (`e3e5f2a1`), and `adapter_sensors::evaluate_manifest_sensors` (`91979bbd`). Next: live WGC frame feed + `minecraft-gui` scale verification.
- **`PROP-KEYMAP-01`** (`implementing`): `normalize_input_token`, 23-intent `3d-action` defaults, `detect_3d_action_keymap_anomalies` (surfaced in `adapter-validate` and Studio), and `dispatch_verified_manifest_action` (`e3e5f2a1`). Next: verify/fix `Sprint` (`162`) vs `Sneak` (`160`) in `games/minecraft/manifest.json` against pinned edition.
- **`PROP-LOOK-01`** (`implementing`): `CanonicalInputTrigger::RelativeMouseDelta`, `SendInput` relative `MOUSEEVENTF_MOVE` (`91979bbd`), `CursorLockGuard` + `dispatch_guarded_relative_look` + `actuate-relative-look`. Next: steering wiring.
- **`PROP-ACTUATION-01`** (`implementing`): `dispatch_verified_manifest_action` + `RustJobDeckHost` `actuate-manifest-action` (lease + fingerprint + LL-hook gated) + GlassBox `leaf_executor.rs` (`execute_leaf_intent`, `execute_verified_leaf_step`, `execute_verified_leaf_sequence`, `--leaf-dry-run`). Next: continuous live execution loop.
