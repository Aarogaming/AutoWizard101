# Frontier readiness and bring-forward audit — 2026-12-08

Status: **implementation plus read-only audit**. No driver installation, live daemon call, live window qualification, capture, input dispatch or game action was performed. Tools used were Rust `cargo`, `cargo xtask`, `git` and file reads. Claim: `CORE-FRONTIER-READY-01`.

## 1. Three open frontiers: ready / done / blocked

| # | Frontier | Ready | Done now | Still owner-gated |
|---|---|---|---|---|
| 1 | Live game-window qualification (`Calibrate`/`Play`) | `docs/SQVS.md` Gates A–F, `PROP-HOST-CALIBRATION-RUNNER-01`, `PROP-AUTONOMOUS-COMMISSIONING-01`, `PROP-SQVS-QUALIFICATION-01`; `run-card`, `autocalibrate-step`, `sqcf-generate` in `RustJobDeckHost` | No live action | Deploy to installed runner, open a real Minecraft/W101 window under owner scope, record receipts in `docs/coordination/LIVE_QUALIFICATION_RECORD.md` |
| 2 | Visual egui overlay painting + local Ollama/vLLM transport | `StewardDrawerState`, `crates/maelstrom-platform/src/steward_provider.rs`, `validate_and_clamp_steward_job_card`, `build_job_card_gbnf_grammar`, `crates/maelstrom-platform/src/menu_vlm.rs` loopback HTTP pattern | Added `crates/maelstrom-platform/src/local_inference_transport.rs` (loopback/private-LAN only, bounded 64 KiB, GBNF grammar field, `LocalOnly` egress validation); added `render_steward_drawer_pane` painting chips, ambiguity pins, GambitReceipt, side-quest toasts and monologue tail; added `local-inference-probe` Observe-only pipe command | Point at a real local daemon only with an explicit request; no daemon was installed or called |
| 3 | ViGEmBus virtual controller | `SomaticControlFrame` / `TractionEnvelope` / `WasdSigmaDeltaModulator`, `crates/maelstrom-core/src/focus_mux.rs` `ActuationChannel::VirtualGamepadViGEm`, single lease | Added `crates/maelstrom-platform/src/virtual_gamepad.rs`: `GamepadReport`, pure `XUSB_REPORT` encoder, `VirtualGamepadBackend` trait, fail-closed `UnavailableGamepadBackend`, `DryRunGamepadBackend`, `VigemTargetSpec` egress validation; added Observe-only `virtual-gamepad-report` pipe command | Installing ViGEmBus driver, loading `ViGEmClient.dll`, opening a device and any virtual actuation |

Item 1 was deliberately **not executed**: live tests require coordinator scope and current user authorization.

## 2. What was built in this lane

- `crates/maelstrom-platform/src/virtual_gamepad.rs`
  - 20-byte `XUSB_REPORT` encoding with no driver, device or OS handle.
  - Backend abstraction with default fail-closed unavailability.
  - Dry-run backend records reports for Observe/Calibrate fixtures without dispatch.
  - `VigemTargetSpec` rejects public-WAN endpoints under `EgressPolicy::LocalOnly`.
- `crates/maelstrom-platform/src/local_inference_transport.rs`
  - Literal-IP-only endpoint validation; no domain resolution to WAN.
  - Bounded HTTP/1.0 POST to loopback/private LAN, 64 KiB body cap, timeouts, GBNF `response_format`, refusal status handling, OpenAI-compatible `choices[0].message.content` extraction.
  - Tests use a temporary loopback `TcpListener`; no external service is contacted.
- `crates/maelstrom-platform/src/deck_pipe_server.rs`
  - `virtual-gamepad-report` and `local-inference-probe` Observe-only commands. These encode/validate only; they never dispatch input or send HTTP.
- `crates/maelstrom-ide/src/studio_shell.rs`
  - `render_steward_drawer_pane` paints the previously state-only chips/toasts into egui; called from `render_studio_shell`.

## 3. Bring-forward audit of parked/optional proposals

Source: `docs/coordination/PROPOSED_CHANGES.md`. The best candidates already backed by Rust code:

| Proposal | Current status | Bring forward | Gate / limit |
|---|---|---|---|
| `PROP-GAMEPAD-01` (lines 707–712) | parked; "no provider exists" | **Yes, to implementing**. The fail-closed backend/report seam now exists; remaining work is a reviewed driver provider behind the single lease. | Driver install and virtual actuation remain owner-scoped; no new dependency without 4-vector verdict. |
| `PROP-STUDIO-STEWARD-01` (1103–1112) | built offline; Phase-2 STT push-to-talk parked | **Yes, to implementing** for the local HTTP + egui painting slice. | All inference results stay `Candidate` through `validate_and_clamp_steward_job_card`; no actuation authority. STT remains parked. |
| `PROP-CLASSIC-ML-01` (504–515) | implementing; external sweeps parked | **Yes, selectively**. `crates/maelstrom-core/src/classic_ml.rs` and `crates/maelstrom-core/src/ternary_hdc.rs` are zero-dep; add offline sweeps only. | No new runtime dependency; replay-scorecard holdout required. |
| `PROP-ORGANELLE-01` (517–529) | implementing; external crates/weights parked | **Only as offline candidate-fact providers**. `crates/maelstrom-core/src/intelligence_ladder.rs` and `ort` exist. | Weights via SHA-256 + SPDX sidecars; never in kernel/hot path. |
| `PROP-PLUGIN-WASM-01` (462–467) | implementing; full `.wit` ABI parked | **Staged**. `crates/maelstrom-platform/src/wasm_adapter.rs` already has digest-checked hot reload. | Full WASI 0.3 `.wit` remains a separate verified increment. |
| `PROP-SENSOR-DEFAULT-01` (217–222) | implementing; PP-OCRv5 weights parked | **Staged**. `ort` exists; admit weights as offline candidate facts only. | `mpck_preflight_external_sidecars`; no live hot path. |

Keep parked: `PROP-KILLSWITCH-01` (hardware boundary), `PROP-VAULT-ENC-01` / `PROP-SINK-MATURE-01` (opt-in mature sinks), `PROP-ORACLE-01` (no Bedrock integration), `PROP-WHOLEGAME-01` (contracts pending), audio/video `MCAP`+`LeRobot` (no Rust crates yet).

The coordinator owns lifecycle-state changes in `docs/coordination/PROPOSED_CHANGES.md`; this section is a recommendation, not a self-promotion.

## 4. Designated frontier edges — answer to the owner

There is **no single current doc literally titled "Frontier Edges"**, and the exact phrase "video processing" does not occur. The recurring frontiers are defined across three authoritative layers:

| Frontier edge | Authoritative definition | Supporting docs |
|---|---|---|
| **Player Emulation** (`EmbodiedAvatar` / `DiegeticInterface`) | `docs/SQVS.md` §1.1, lines 11–20: "closed-loop, egocentric inhabitation ... through human-equivalent sensory and kinetic channels" | `docs/coordination/PROPOSED_CHANGES.md` line 1281; `docs/architecture/PLAYER_EMULATION_PRIMITIVES_AND_PREDECESSORS.md` lines 9–29; `docs/coordination/results/EXECUTIVE_STATE_AND_ML_AUDIT_20261208.md` §5 |
| **Desktop Use** (`DesktopMetaSpace`) | `docs/SQVS.md` §1.2, lines 22–29: "deterministic, focus-multiplexed operation of non-embodied 2D operating-system environments" | `docs/DESKTOP_GAME_PLAYER_PLAN.md`; `docs/PRODUCT.md` line 3 |
| **Audio / audio-video** | No canonical qualifying doc; component scope in `docs/GAME_AUDIO_CUES.md` lines 1–12 | `docs/PROCESS_AUDIO_CAPTURE.md`; `docs/GAME_AUDIO_VALIDATION_20261109.md`; `docs/SQVS.md` line 17 lists audio as percept |
| **Gate A–F engineering qualification** | `docs/SQVS.md` §2, lines 33–70: OS envelope, onboarding, perception, actuation, twin, reentrant cognition | `docs/coordination/PROPOSED_CHANGES.md` lines 1282–1286 |
| **Wave / Tier / Build Ring sequencing** | `docs/coordination/PROPOSED_CHANGES.md` C0 lines 72–88 (4 waves), 517–529 (5-tier intelligence), 1413–1427 (Rings 0–4) | `docs/coordination/WAVE1_BUILD_PLAN.md` |
| **Frontier progress matrices** | Dated evidence only: `docs/FULL_PROJECT_AUDIT_20261205.md` lines 77–99; `docs/coordination/results/FULL_SPEC_PROGRESS_AUDIT_20261205.md` §2 | `docs/INDEX.md` line 12 says dated reports are historical evidence |

Caveats: `docs/INDEX.md` does not currently link `docs/SQVS.md`; `docs/SQVS.md` Gate A–F letters collide with unrelated W101 gameplay Gate A–D in `docs/coordination/LIVE_QUALIFICATION_PLAYBOOK.md` lines 36–45; and all SQVS `[x]` checkboxes currently certify offline bindings, not live qualification.

## What this evidence does not prove

No driver, daemon, live window, capture, input dispatch or game action was used. The new transport was exercised only against a temporary loopback mock; the virtual gamepad was exercised only against in-memory backends and byte fixtures. Bring-forward recommendations are not lifecycle changes, and no live frontier is qualified by this report.
