#![deny(missing_docs)]
//! `hardware_probe`: Read-only Windows hardware introspection (`K32GetPerformanceInfo` RAM +
//! DXGI `IDXGIAdapter1` dedicated VRAM + CPU logical cores & `AVX2`/`AVX-512` detection) feeding
//! [`maelstrom_core::hardware_profile::compute_autoscale_plan`].
//!
//! Zero external crates; read-only OS queries only; fails closed to safe `Eco` defaults if any
//! OS query is unavailable.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.hardware.probe",
        inputs: &["host"],
        outputs: &["hardware-profile"],
        subscribes: &[maelstrom_core::data_service::DataTopic::Resources],
        publishes: &[],
    }],
    calls: &[],
};

use maelstrom_core::hardware_profile::{compute_autoscale_plan, AutoScalePlan, HardwareProfile};

/// Probes the current host machine's CPU cores, SIMD flags, physical RAM, and highest-VRAM DXGI
/// hardware adapter (read-only; fails closed to conservative defaults on error).
#[must_use]
pub fn probe_host_hardware() -> HardwareProfile {
    let logical_cores = std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(2);

    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    let (has_avx2, has_avx512) = (
        std::is_x86_feature_detected!("avx2"),
        std::is_x86_feature_detected!("avx512f"),
    );
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    let (has_avx2, has_avx512) = (false, false);

    let (total_ram_mib, available_ram_mib) = probe_ram_mib();
    let (dedicated_vram_mib, gpu_name) = probe_best_dxgi_adapter();

    HardwareProfile {
        logical_cores,
        total_ram_mib,
        available_ram_mib,
        dedicated_vram_mib,
        gpu_name,
        has_avx2,
        has_avx512,
    }
}

/// Probes host hardware and computes its game-first [`AutoScalePlan`].
#[must_use]
pub fn probe_host_autoscale_plan() -> (HardwareProfile, AutoScalePlan) {
    let profile = probe_host_hardware();
    let plan = compute_autoscale_plan(&profile);
    (profile, plan)
}

fn probe_ram_mib() -> (u64, u64) {
    #[cfg(windows)]
    {
        use windows::Win32::System::ProcessStatus::{
            K32GetPerformanceInfo, PERFORMANCE_INFORMATION,
        };

        let mut info = PERFORMANCE_INFORMATION::default();
        let cb = std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32;
        info.cb = cb;
        // SAFETY: `info` is stack-allocated and initialized with exact byte size `cb` for
        // read-only `K32GetPerformanceInfo`.
        let ok = unsafe { K32GetPerformanceInfo(&mut info, cb) }.as_bool();
        if ok && info.PageSize > 0 {
            let page = info.PageSize as u64;
            let total_mib = (info.PhysicalTotal as u64).saturating_mul(page) / (1024 * 1024);
            let avail_mib = (info.PhysicalAvailable as u64).saturating_mul(page) / (1024 * 1024);
            return (total_mib, avail_mib);
        }
        (0, 0)
    }
    #[cfg(not(windows))]
    {
        (0, 0)
    }
}

fn probe_best_dxgi_adapter() -> (u64, String) {
    #[cfg(windows)]
    {
        use windows::Win32::Graphics::Dxgi::{
            CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE,
        };

        // SAFETY: `CreateDXGIFactory1` creates a read-only DXGI factory COM object managed by
        // `windows::core::Result` RAII wrapper.
        let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
            return (0, String::from("Unknown"));
        };

        let mut best_vram_mib = 0u64;
        let mut best_name = String::from("Software/Integrated");
        for idx in 0..8u32 {
            // SAFETY: `EnumAdapters1` returns `Err(DXGI_ERROR_NOT_FOUND)` past the last adapter.
            let Ok(adapter) = (unsafe { factory.EnumAdapters1(idx) }) else {
                break;
            };
            // SAFETY: `GetDesc1` fills a value-type `DXGI_ADAPTER_DESC1` on a valid COM adapter.
            let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
                continue;
            };
            if (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0 {
                continue;
            }
            let vram_mib = (desc.DedicatedVideoMemory as u64) / (1024 * 1024);
            let nul_pos = desc
                .Description
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(desc.Description.len());
            let name = String::from_utf16_lossy(&desc.Description[..nul_pos])
                .trim()
                .to_string();
            if vram_mib >= best_vram_mib {
                best_vram_mib = vram_mib;
                if !name.is_empty() {
                    best_name = name;
                }
            }
        }
        (best_vram_mib, best_name)
    }
    #[cfg(not(windows))]
    {
        (0, String::from("Non-Windows"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_hardware_probe_produces_sane_profile_and_autoscale_plan() {
        let (profile, plan) = probe_host_autoscale_plan();
        assert!(profile.logical_cores >= 1);
        assert!(plan.frame_pool_slots >= 2 && plan.frame_pool_slots <= 6);
        assert!(plan.target_capture_hz >= 15 && plan.target_capture_hz <= 60);
        assert!(plan.tick_budget_us >= 16_600 && plan.tick_budget_us <= 66_600);
        assert!(plan.max_worker_threads >= 1 && plan.max_worker_threads <= 4);
    }
}
