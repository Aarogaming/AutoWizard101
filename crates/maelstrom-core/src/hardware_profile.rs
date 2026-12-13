#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `hardware_profile`: LM Studio–inspired host hardware introspection & game-first self-scaling
//! planner (`PROP-SOAK-01`, `PROP-RUST-ECOSYSTEM-01`).
//!
//! # Why This Exists
//! Maelstrom must be as friendly to the host machine and the running game as it is to the user.
//! Instead of hardcoding `60 Hz` capture, `8` frame slots, or GPU inference regardless of the PC,
//! [`compute_autoscale_plan`] classifies the host into an explicit [`ResourceTier`] and reserves
//! `>= 50%` of GPU VRAM and CPU headroom for the running game—stepping down automatically via
//! [`AutoScalePlan::step_down_on_pressure`] if `AnytimeTickBudget::late_discards` or OS memory
//! pressure rises.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.hardware.autoscale",
        inputs: &["host-hardware"],
        outputs: &["autoscale-plan"],
        subscribes: &[crate::data_service::DataTopic::Resources],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::string::{String, ToString};
use serde::{Deserialize, Serialize};

/// Coarse hardware capability tier derived deterministically from [`HardwareProfile`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ResourceTier {
    /// Low-RAM / integrated-GPU / low-core laptop (`15 Hz`, `2` frame slots, CPU-only, no VLM).
    Eco,
    /// Typical gaming laptop / mid-range desktop (`30 Hz`, `3` frame slots, CPU/DirectML OCR).
    Balanced,
    /// Dedicated GPU (`>= 6 GiB` VRAM, `>= 16 GiB` RAM, `>= 8` cores): `60 Hz`, `4` slots, DirectML ONNX.
    Performance,
    /// High-end workstation (`>= 12 GiB` VRAM, `>= 32 GiB` RAM, `>= 12` cores): `60 Hz`, `6` slots, DirectML + optional local quantized VLM.
    Workstation,
}

/// Selected inference execution provider for optional ONNX/ML heads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InferenceBackendPolicy {
    /// Pure CPU (`WinRT OCR` + scalar/`AVX2` `TernaryHv10k`); zero GPU VRAM footprint.
    CpuOnly,
    /// Windows-native DirectML GPU execution provider (vendor-agnostic: NVIDIA/AMD/Intel).
    DirectMlGpu,
}

/// Measured host hardware snapshot (constructed by `maelstrom-platform::hardware_probe` or tests).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HardwareProfile {
    /// Logical CPU core count (`available_parallelism`).
    pub logical_cores: u32,
    /// Total physical system RAM in MiB.
    pub total_ram_mib: u64,
    /// Currently available physical RAM in MiB.
    pub available_ram_mib: u64,
    /// Dedicated GPU VRAM in MiB (`0` when integrated/unknown).
    pub dedicated_vram_mib: u64,
    /// Detected GPU adapter description (e.g., `"NVIDIA GeForce RTX 4080"` or `"Software/Unknown"`).
    pub gpu_name: String,
    /// Whether the CPU supports `AVX2` SIMD (enables `simd_hdc` fast path).
    pub has_avx2: bool,
    /// Whether the CPU supports `AVX-512F`.
    pub has_avx512: bool,
}

/// Concrete, inspectable self-scaling plan applied to `RustJobDeckHost`, `LoanedFramePool`,
/// `AnytimeTickBudget`, and optional Tier-4 perception/VLM utilities.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoScalePlan {
    /// Selected hardware resource tier.
    pub tier: ResourceTier,
    /// Target capture/tick cadence in Hz (`15`, `30`, or `60`).
    pub target_capture_hz: u32,
    /// Hard per-tick `AnytimeTickBudget` in microseconds (`66_600`, `33_300`, or `16_600`).
    pub tick_budget_us: u32,
    /// Pre-allocated `LoanedFramePool` slot count (`2..=6`).
    pub frame_pool_slots: usize,
    /// Maximum active ROIs/facts evaluated per tick (`ContextBudget`).
    pub max_rois_per_tick: usize,
    /// Maximum worker threads Maelstrom may spawn for background/ONNX work (leaves headroom for game).
    pub max_worker_threads: u32,
    /// Whether `simd_hdc` AVX2 acceleration should be used.
    pub use_avx2_simd: bool,
    /// Selected execution provider for optional ONNX models.
    pub inference_backend: InferenceBackendPolicy,
    /// Maximum VRAM (MiB) Maelstrom is permitted to claim (always `<= 40%` of dedicated VRAM so
    /// the game retains `>= 60%`).
    pub vram_budget_mib: u64,
    /// Whether an event-gated local quantized `Utility::Diagnose` SLM/VLM (`Q4_K_M`) is permitted.
    pub allow_local_diagnose_vlm: bool,
    /// Seconds of idle/nominal play before optional ONNX/VLM sessions are evicted from RAM/VRAM.
    pub idle_model_evict_secs: u64,
    /// Human-readable GlassBox rationale for this tier selection.
    pub rationale: String,
}

/// Deterministically derives a game-first [`AutoScalePlan`] from a [`HardwareProfile`].
#[must_use]
pub fn compute_autoscale_plan(profile: &HardwareProfile) -> AutoScalePlan {
    let cores = profile.logical_cores.max(1);
    let ram = profile.total_ram_mib;
    let avail_ram = profile.available_ram_mib;
    let vram = profile.dedicated_vram_mib;

    let tier = if vram >= 12_288 && ram >= 30_000 && avail_ram >= 8_192 && cores >= 12 {
        ResourceTier::Workstation
    } else if vram >= 6_144 && ram >= 15_000 && avail_ram >= 4_096 && cores >= 8 {
        ResourceTier::Performance
    } else if ram >= 12_000 && avail_ram >= 2_048 && cores >= 4 {
        ResourceTier::Balanced
    } else {
        ResourceTier::Eco
    };

    // Reserve at least 60% of dedicated VRAM for the game itself.
    let vram_budget_mib = if vram >= 6_144 { (vram * 40) / 100 } else { 0 };
    // Cap worker threads to <= 25% of logical cores (min 1, max 4) so game FPS never starves.
    let max_worker_threads = (cores / 4).clamp(1, 4);

    match tier {
        ResourceTier::Eco => AutoScalePlan {
            tier,
            target_capture_hz: 15,
            tick_budget_us: 66_600,
            frame_pool_slots: 2,
            max_rois_per_tick: 6,
            max_worker_threads: 1,
            use_avx2_simd: profile.has_avx2,
            inference_backend: InferenceBackendPolicy::CpuOnly,
            vram_budget_mib: 0,
            allow_local_diagnose_vlm: false,
            idle_model_evict_secs: 60,
            rationale: "Eco tier: low RAM/VRAM/cores detected; 15 Hz CPU-only mode preserves game responsiveness".to_string(),
        },
        ResourceTier::Balanced => AutoScalePlan {
            tier,
            target_capture_hz: 30,
            tick_budget_us: 33_300,
            frame_pool_slots: 3,
            max_rois_per_tick: 12,
            max_worker_threads: max_worker_threads.min(2),
            use_avx2_simd: profile.has_avx2,
            inference_backend: if vram >= 4_096 {
                InferenceBackendPolicy::DirectMlGpu
            } else {
                InferenceBackendPolicy::CpuOnly
            },
            vram_budget_mib: if vram >= 4_096 { (vram * 30) / 100 } else { 0 },
            allow_local_diagnose_vlm: false,
            idle_model_evict_secs: 120,
            rationale: "Balanced tier: 30 Hz capture + 3 loaned slots; reserves GPU/CPU headroom for the game".to_string(),
        },
        ResourceTier::Performance => AutoScalePlan {
            tier,
            target_capture_hz: 60,
            tick_budget_us: 16_600,
            frame_pool_slots: 4,
            max_rois_per_tick: 24,
            max_worker_threads,
            use_avx2_simd: profile.has_avx2,
            inference_backend: InferenceBackendPolicy::DirectMlGpu,
            vram_budget_mib,
            allow_local_diagnose_vlm: false,
            idle_model_evict_secs: 180,
            rationale: "Performance tier: 60 Hz capture + 4 loaned slots + DirectML ONNX (<=40% VRAM cap); VLM stays off to protect game VRAM".to_string(),
        },
        ResourceTier::Workstation => AutoScalePlan {
            tier,
            target_capture_hz: 60,
            tick_budget_us: 16_600,
            frame_pool_slots: 6,
            max_rois_per_tick: 32,
            max_worker_threads,
            use_avx2_simd: profile.has_avx2,
            inference_backend: InferenceBackendPolicy::DirectMlGpu,
            vram_budget_mib,
            allow_local_diagnose_vlm: true,
            idle_model_evict_secs: 300,
            rationale: "Workstation tier: 60 Hz capture + 6 loaned slots + DirectML ONNX + event-gated local quantized VLM with 5-min idle VRAM eviction".to_string(),
        },
    }
}

impl AutoScalePlan {
    /// Steps down one [`ResourceTier`] under sustained thermal/CPU/late-discard pressure so the
    /// host self-stabilizes instead of cascading into watchdog trips.
    #[must_use]
    pub fn step_down_on_pressure(&self, reason: &str) -> Self {
        let next_tier = match self.tier {
            ResourceTier::Workstation => ResourceTier::Performance,
            ResourceTier::Performance => ResourceTier::Balanced,
            ResourceTier::Balanced | ResourceTier::Eco => ResourceTier::Eco,
        };
        let mut stepped = match next_tier {
            ResourceTier::Workstation => self.clone(),
            ResourceTier::Performance => Self {
                tier: ResourceTier::Performance,
                target_capture_hz: 60,
                tick_budget_us: 16_600,
                frame_pool_slots: 4,
                max_rois_per_tick: 24,
                max_worker_threads: self.max_worker_threads.min(3),
                use_avx2_simd: self.use_avx2_simd,
                inference_backend: self.inference_backend,
                vram_budget_mib: self.vram_budget_mib.min(3_072),
                allow_local_diagnose_vlm: false,
                idle_model_evict_secs: 120,
                rationale: alloc::format!("Stepped down to Performance due to pressure: {reason}"),
            },
            ResourceTier::Balanced => Self {
                tier: ResourceTier::Balanced,
                target_capture_hz: 30,
                tick_budget_us: 33_300,
                frame_pool_slots: 3,
                max_rois_per_tick: 12,
                max_worker_threads: self.max_worker_threads.min(2),
                use_avx2_simd: self.use_avx2_simd,
                inference_backend: InferenceBackendPolicy::CpuOnly,
                vram_budget_mib: 0,
                allow_local_diagnose_vlm: false,
                idle_model_evict_secs: 60,
                rationale: alloc::format!("Stepped down to Balanced due to pressure: {reason}"),
            },
            ResourceTier::Eco => Self {
                tier: ResourceTier::Eco,
                target_capture_hz: 15,
                tick_budget_us: 66_600,
                frame_pool_slots: 2,
                max_rois_per_tick: 6,
                max_worker_threads: 1,
                use_avx2_simd: self.use_avx2_simd,
                inference_backend: InferenceBackendPolicy::CpuOnly,
                vram_budget_mib: 0,
                allow_local_diagnose_vlm: false,
                idle_model_evict_secs: 30,
                rationale: alloc::format!("Stepped down to Eco due to pressure: {reason}"),
            },
        };
        stepped.use_avx2_simd = self.use_avx2_simd;
        stepped
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autoscale_plan_adapts_from_eco_laptop_to_workstation_and_steps_down_under_pressure() {
        let eco = compute_autoscale_plan(&HardwareProfile {
            logical_cores: 4,
            total_ram_mib: 8_192,
            available_ram_mib: 2_048,
            dedicated_vram_mib: 0,
            gpu_name: "Intel UHD".into(),
            has_avx2: true,
            has_avx512: false,
        });
        assert_eq!(eco.tier, ResourceTier::Eco);
        assert_eq!(eco.target_capture_hz, 15);
        assert_eq!(eco.frame_pool_slots, 2);
        assert!(!eco.allow_local_diagnose_vlm);
        assert_eq!(eco.vram_budget_mib, 0);

        let ws = compute_autoscale_plan(&HardwareProfile {
            logical_cores: 16,
            total_ram_mib: 65_536,
            available_ram_mib: 32_768,
            dedicated_vram_mib: 16_384,
            gpu_name: "RTX 4080".into(),
            has_avx2: true,
            has_avx512: false,
        });
        assert_eq!(ws.tier, ResourceTier::Workstation);
        assert_eq!(ws.target_capture_hz, 60);
        assert_eq!(ws.frame_pool_slots, 6);
        assert!(ws.allow_local_diagnose_vlm);
        assert!(ws.vram_budget_mib <= (16_384 * 40) / 100);

        let stepped = ws.step_down_on_pressure("late_discards >= 3");
        assert_eq!(stepped.tier, ResourceTier::Performance);
        assert!(!stepped.allow_local_diagnose_vlm);
        let stepped2 = stepped.step_down_on_pressure("sustained CPU pressure");
        assert_eq!(stepped2.tier, ResourceTier::Balanced);
        assert_eq!(stepped2.target_capture_hz, 30);
    }
}
