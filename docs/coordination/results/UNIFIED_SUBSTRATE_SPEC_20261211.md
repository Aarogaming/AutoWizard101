# Unified Substrate & Model-in-Loop Execution Spec (2026-12-11)

Owner architectural re-alignment and the three type corrections to the 2026-12-11 design spec. This supersedes the earlier "advisory-only / AI-out-of-loop" framing in `docs/coordination/results/UNIFIED_HEAD_DUPLICATION_AUDIT_20261205.md`, `EXECUTIVE_STATE_AND_ML_AUDIT_20261208.md` and the prior chat spec. The physical and deterministic envelopes stay; the artificial ban on model executive decisions does not.

This document is a specification, not evidence of implementation. No model was loaded, no GPU trainer ran, no live process was attached, no input was dispatched, and no install occurred.

## 0. Owner architectural re-alignment

The target system is an autonomous player-emulator and desktop operator. A local model is allowed to be in the live control loop, not merely a linter.

### 0.1 Retained hard boundaries

These are non-negotiable and unchanged:

- `maelstrom-core` remains `0/0/0/0`; trainer and inference crates are out-of-kernel `profile = "tools"` / control-layer workers.
- Single-owner input lease; `ll_input_hooks` instant human takeover and `Escape`/`F12` hard stop; focus/detent clamps; epoch fences; cleanup verification.
- Actuation is time-bounded, leased pulses that auto-decay to neutral; no latched raw `KeyDown` without renewal.
- Holdout `replay_scorecard` and `TrainingCorpusManifest` gates still decide promotion; no model grades or promotes its own output.
- `EgressPolicy::LocalOnly`; installed game files and network traffic stay out of scope at every detent.
- Live runs still require coordinator scope and current owner authorization; this spec authorizes architecture, not a live session.

### 0.2 Removed dogma

The following earlier rules are void where they conflict with this directive:

- "Model output is admitted only as `Candidate`; cannot itself mutate state or set `Verified`" — replaced by model-driven `CandidateMotorIntent` in live Play under the arbitrator and envelope. `Verified`/promotion still requires deterministic holdout gates.
- "No actuation authority for SLM/VLM" — replaced by bounded live pilot authority for graduated buckets.
- "No model-driven actuation" in Co-Pilot/Play descriptions — Co-Pilot suppresses dispatch by mode, not because models are inherently forbidden.

### 0.3 Authorized dual role

1. **Live Executive Pilot (top-down).** When Tier 0 Reflex and Tier 1–2 crystallized rungs/cards return `NoMatch` or `DegradedFallback` for a novel state, and the current `CanonicalPrimitiveTag` bucket has crossed its graduated `WorkspaceFluency` holdout floor, the local Policy/World Model emits `CandidateMotorIntent` pulses per tick into the `dispatch_supervisor` arbitrator. Higher-priority spinal reflexes guard survival floors (`MaintainFloor`), takeover and hard stop preempt it.
2. **Compiler Catalyst (bottom-up).** Verified live or Co-Pilot trajectories are distilled via `cratify_verified_card_sequences` and `crystallize_proven_edge_to_rung` into deterministic muscle memory and reflexes, so routine work drops to O(1) cost. The model becomes a compiler input, not a permanent hot-loop dependency for solved buckets.

Arbitrator priority, enforced in one function in `dispatch_supervisor`:

```
SafetyKillSwitch > SpinalReflex > MuscleMemoryChain > ModelPolicyPulse > NeutralDecay
```

## 1. Correction 1 — `UnitRatio` total fixed-point constructor

The prior `from_q16((raw >> 16) as u16)` zeroed every fraction below `1.0`. Replace with saturating conversion and add a total integer-ratio constructor:

```rust
/// [0,1] as unsigned Q16. NaN and out-of-range states are unrepresentable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[repr(transparent)]
pub struct UnitRatio(u16);

impl UnitRatio {
    /// Saturating Q16 conversion: `raw > u16::MAX` maps to `u16::MAX`.
    /// Every sub-1.0 fraction is preserved in its low 16 bits.
    pub const fn from_q16(raw: u32) -> Self {
        Self(if raw > u16::MAX as u32 { u16::MAX } else { raw as u16 })
    }

    /// Total integer ratio: `den == 0` maps cleanly to `0`; overshoots saturate to `u16::MAX`.
    pub const fn from_num_den(num: u32, den: u32) -> Self {
        if den == 0 {
            Self(0)
        } else {
            let scaled = (num as u64 * u16::MAX as u64) / den as u64;
            Self(if scaled > u16::MAX as u64 { u16::MAX } else { scaled as u16 })
        }
    }

    pub const fn bits(self) -> u16 { self.0 }
}
```

Required tests: `from_q16(32768).bits() == 32768`, `from_q16(u32::MAX).bits() == u16::MAX`, `from_num_den(1,4).bits() == 16383`, `from_num_den(9,4).bits() == u16::MAX`, `from_num_den(1,0).bits() == 0`.

## 2. Correction 2 — learnable, locality-preserving `.mshard` record

Training a Decision Transformer/SSM on `state_digest: [u64; 8]` alone fails: cryptographic hashes avalanche and destroy locality. Keep `state_digest` for exact provenance, but carry continuous, topology-preserving canonical features in a 512-byte, cache-aligned record.

```rust
/// Game-agnostic bounded coordinate in Q12; NaN/infinite states are unrepresentable.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoundedCoord { pub x_q12: i32, pub y_q12: i32 }

/// 8-byte instantaneous kinetic pulse descriptor; never a latched raw key state.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MusclePulseView {
    pub code: u16,          // scan code / abstract affordance id
    pub duration_ms: u16,   // bounded TTL, auto-decay
    pub axis_q15: [i16; 2], // stick / cursor vector
}

/// Host -> daemon fixed frame: WorldNowHeader + canonical feature vector.
/// 512-byte ABI chosen so 16 gauges + 8 spatial vectors + 1024-bit Hamming sketch
/// fit without fragmentation; `align(64)` matches the host cache line.
#[repr(C, align(64))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShadowTickFrame {
    pub header: WorldNowHeader,                 // 128 B (includes state_digest[8])
    pub human_action_mask: u64,                 // 8
    pub pred_action_mask: u64,                  // 8
    pub action_divergence_q16: u32,             // 4
    pub dynamics_surprise_q16: u32,             // 4
    pub context_bucket: u16,                    // 2
    pub ontology_tag_mask: u16,                 // 2
    pub flags: u8,                              // 1
    pub outcome_tag: u8,                        // StageOutcome discriminant
    pub executed_engram_id: u32,                // 4
    pub reward_progress_delta_q16: i16,         // signed Q16
    pub gauge_tags: [u8; 16],                   // 16: vital/currency/cooldown/capacity roles
    pub gauges: [UnitRatio; 16],                // 32
    pub spatial_vectors: [BoundedCoord; 8],     // 64: 2D flow, 3D frustum/radial, UI focus, hazard
    pub sensory_sketch: [u64; 16],              // 128: 1024-bit Hamming-preserving projection
    pub executed_kinetic_pulse: MusclePulseView,// 8
    pub _padding: [u8; 96],                     // pad to 512
}

const _: () = {
    assert!(core::mem::size_of::<WorldNowHeader>() == 128);
    assert!(core::mem::size_of::<ShadowTickFrame>() == 512);
    assert!(core::mem::size_of::<ShadowTickFrame>() % 64 == 0);
};
```

Field rationale: `gauges` and `spatial_vectors` are the trainable continuous inputs; `sensory_sketch` is folded from `TernaryHv10k` and the 64×64 AER retina delta so Hamming distance preserves structural similarity across workspaces; `state_digest` stays only for exact replay provenance; `executed_kinetic_pulse` + `outcome_tag` + `reward_progress_delta_q16` form the action/outcome/reward triple for offline RL and DPO pairs. No raw pixel, key name, memory offset or W101 identifier enters this ABI.

`ShadowTickFrame` is emitted from canonical primitives assembled by `WorldNowSnapshot`; producers must populate `gauge_tags` from `CanonicalPrimitiveTag` (vital, currency, cooldown, capacity roles), never from game-specific labels.

## 3. Correction 3 — fast binary live-inference IPC alongside JSONL

Keep `--submit-candidates <PIPE>` JSONL for slow structural promotions and `CompiledIntelligencePromotion`. Add a second, fixed-frame, non-blocking channel:

- **Host → daemon, per tick:** `ShadowTickFrame` over a 4-byte little-endian length-prefixed named pipe (or SPMC shared-memory slot with latest-wins overwrite). No JSON on the hot path.
- **Daemon → host, per tick:** `ShadowInferenceReply`, target < 5 ms on an RTX 5070 Ti, same framing.

```rust
/// Daemon -> host fixed reply; epoch+sequence must match the tick being scored.
#[repr(C, align(64))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShadowInferenceReply {
    pub epoch: u64,                         // 8
    pub sequence: u64,                      // 8
    pub pred_human_action_mask: u64,        // 8
    pub pred_next_gauges: [UnitRatio; 4],   // 8
    pub pred_surprise_q16: u32,             // 4
    pub proposed_kinetic_pulse: MusclePulseView, // 8
    pub proposed_engram_id: u32,            // 4
    pub flags: u8,                          // 1
    pub _padding: [u8; 15],                 // pad to 64
}
const _: () = {
    assert!(core::mem::size_of::<ShadowInferenceReply>() == 64);
};

/// One model proposal admitted to the arbitrator only under the graduated-bucket rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CandidateMotorIntent {
    pub epoch: u64,
    pub sequence: u64,
    pub bucket: CanonicalPrimitiveTag,
    pub pulse: MusclePulseView,
    pub ttl: NonZeroTicks,
    pub source: DecisionSource,
    pub fluency_permille: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecisionSource { SpinalReflex, CrystallizedRung, ModelPolicy }
```

Mode behavior:

- **Observe/Calibrate (Co-Pilot):** dispatch is suppressed by mode. Host scores `ShadowInferenceReply` against the actual `t+1` human action (`ll_input_hooks`) and state delta; the per-bucket `WorkspaceFluency` EMA is updated from fixed-point policy divergence and dynamics surprise. No OS input is emitted.
- **Play (graduated bucket):** if Tier 0–2 return `NoMatch` or `DegradedFallback`, `dispatch_supervisor` arbitrates `proposed_kinetic_pulse` under the single-owner lease, pinned build, fresh frame, cleanup verification, no takeover latch and the pulse TTL. A stale `epoch`/`sequence`, a recheck veto, focus loss or detent clamp drops the reply to `NeutralDecay`.

## 4. Updated execution phases

### Phase A — Store unification and silent-producer wiring

Owned new paths: `crates/maelstrom-core/tests/support/world_now.rs`, `crates/maelstrom-core/tests/world_now_contract_tests.rs`. The file is staged as a test-only fixture because an unregistered `src/*.rs` module fails the shrinking module-accountability lists (`module_accountability.rs:71`, `data_server.rs:1295`). `crates/maelstrom-core/src/lib.rs` is NOT claimed: `FIXED-GAME-CARD-01` already owns it, so module registration waits for that lane's handoff.

Work: kernel canonical types; `CanonicalProducer` trait; startup registry audit; host `_with_delivery` wrapper; all 6 durable topics; retire the throwaway `ResidentDataPlane` at `mcp_host.rs:4612`; publish from the silent modules in `deck_pipe_server.rs:10408-10715`; soft-path W101 `include_str!` and hardcoded keys/stride out of core.

**Execution precondition / blocked boundary:** at the time of writing, another lane has uncommitted edits to `data_server.rs`, `deck_pipe_server.rs`, `mcp_host.rs`, `executive_state.rs`, `mpck_tools.rs`, `runner_main.rs`, `resident_data_plane.rs`, `resident_observations.rs` and the producer modules. I will not edit those paths until that lane commits or hands them off. The unowned kernel types and their offline tests can land independently; the store cutover waits for clean ownership. This is a claimed-lane conflict, not a routine choice.

Verification gate: `cargo test -p maelstrom-core --test world_now_contract_tests`; `data-provider-audit` test proves zero silent declarations; `cargo xtask gate --staged --auto --affected`; offline replay report unchanged.

### Phase B — Canonical `WorldNowSnapshot` cutover

Replace `build_bridge_snapshot_result` (`deck_pipe_server.rs:2679-2794`) with `WorldNowSnapshot`; flip `use_resident_context` call sites (`7033-7075`, `7982-8024`, `8450-8489`); epoch/sequence mismatch fails closed. Gate: A→B→A epoch test, stale-fact rejection, replay equivalence, `verify-glassbox` ratchet unchanged.

### Phase C — Co-Pilot fluency and corpus builder

Fixed-point `WorkspaceFluency`, sealed 512-byte `.mshard` shards, disjoint calibration/holdout, binary shadow stream. Gate: `corpus_shard_contract_tests`, 64-hex digest and build-pin refusal, `maelstrom-replay` fixture equivalence, zero input events.

### Phase D — Out-of-process GPU trainer

`crates/maelstrom-shadow-trainer`, `profile = "tools"`, `burn` CUDA/WGPU admitted; `ort`/sidecar runner admitted; binary reply path plus JSONL candidate path. Gate: mock-trainer offline test, truth-gate rejection of bad checksum/mutable prefix/cycle, sidecar SPDX/SHA rejection, `gate --audit`. Real GPU run only under an authorized task scope.

## 5. Exact three `PROPOSED_CHANGES.md` verdict lines for the coordinator

Do not apply these in a shared dirty file without the coordinator; apply verbatim:

1. `| \`burn\` (CUDA / WGPU) | **ADMITTED** in \`crates/maelstrom-shadow-trainer\` (\`profile = "tools"\`, out-of-process daemon on RTX 5070 Ti); never linked into \`maelstrom-core\`. |`
2. `| \`ort\` native inference runner | **ADMITTED** in \`maelstrom-reflex\` / \`maelstrom-platform\` out-of-kernel inference worker under \`EgressPolicy::LocalOnly\`. |`
3. `| \`.burnpack\` / \`.safetensors\` / \`.onnx\` / \`.gguf\` sidecars + \`models.lock.json\` | **ADMITTED** as hash-pinned external blobs validated by \`mpck_preflight_external_sidecars\` with SHA-256 + SPDX; no weights in git. |`

## 6. What this document does not authorize

A live Play session, a real model run, a GPU training job, driver or package installation, capture of a live window, OS input dispatch, network manipulation, or edits to another lane's uncommitted files. Each still needs its own claim, coordinator scope and deterministic gate.
