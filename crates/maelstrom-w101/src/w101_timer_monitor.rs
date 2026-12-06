//! `w101_timer_monitor`: Wizard101 timer, regen-rate, teleport-cooldown, and sigil monitor.
//!
//! Lives inside `maelstrom-w101` (the W101 domain adapter) and feeds Maelstrom's
//! `MaelstromDataServer` `broadcast_facts`, `TriggerBus`, FFI, and C# `JobFactCatalog`.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.timers.monitor",
        inputs: &["vitals", "energy", "clock"],
        outputs: &["timer-snapshot", "broadcast-facts"],
        subscribes: &[maelstrom_core::data_service::DataTopic::Resources],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use serde::{Deserialize, Serialize};

/// Configurable baselines for Wizard101 timers and cooldown windows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct W101TimerConfig {
    /// Baseline energy regen in energy/minute when no positive tick has been observed yet (W101 base: 1 per 10 min = 0.1/min).
    pub default_energy_regen_per_min: f64,
    /// Standard Home recall cooldown in seconds (default 120s).
    pub home_teleport_cooldown_sec: f64,
    /// Standard Commons recall cooldown in seconds (default 120s).
    pub commons_teleport_cooldown_sec: f64,
    /// Minimum sample interval (ms) before updating EMA regen rates (avoids divide-by-zero noise).
    pub min_sample_dt_ms: f64,
}

impl Default for W101TimerConfig {
    fn default() -> Self {
        Self {
            default_energy_regen_per_min: 0.10,
            home_teleport_cooldown_sec: 120.0,
            commons_teleport_cooldown_sec: 120.0,
            min_sample_dt_ms: 500.0,
        }
    }
}

/// Serializable snapshot of all W101 timers, regen rates, and activity capacities.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct W101TimerSnapshot {
    pub timestamp_ms: f64,
    pub health_ratio: Option<f64>,
    pub mana_ratio: Option<f64>,
    pub health_regen_ratio_per_sec: f64,
    pub mana_regen_ratio_per_sec: f64,
    pub health_eta_full_sec: f64,
    pub mana_eta_full_sec: f64,
    pub energy_current: Option<f64>,
    pub energy_max: Option<f64>,
    pub energy_regen_per_min: f64,
    pub energy_eta_full_sec: f64,
    pub home_teleport_ready: bool,
    pub home_cooldown_remaining_sec: f64,
    pub commons_teleport_ready: bool,
    pub commons_cooldown_remaining_sec: f64,
    pub sigil_active: bool,
    pub sigil_remaining_sec: f64,
}

/// Tracks out-of-combat Health/Mana regen, Energy regen & ETA, Home/Commons teleport cooldowns,
/// and Sigil countdowns for maximum-efficiency fishing, farming, and pet dances.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct W101TimerAndRegenMonitor {
    pub config: W101TimerConfig,
    last_vitals_ms: Option<f64>,
    last_health_ratio: Option<f64>,
    last_mana_ratio: Option<f64>,
    health_regen_ratio_per_sec: f64,
    mana_regen_ratio_per_sec: f64,
    last_energy_ms: Option<f64>,
    energy_current: Option<f64>,
    energy_max: Option<f64>,
    energy_regen_per_min: f64,
    home_ready_at_ms: f64,
    commons_ready_at_ms: f64,
    sigil_end_ms: Option<f64>,
}

impl Default for W101TimerAndRegenMonitor {
    fn default() -> Self {
        Self::new(W101TimerConfig::default())
    }
}

impl W101TimerAndRegenMonitor {
    pub fn new(config: W101TimerConfig) -> Self {
        let base_energy = config.default_energy_regen_per_min.max(0.01);
        Self {
            config,
            last_vitals_ms: None,
            last_health_ratio: None,
            last_mana_ratio: None,
            health_regen_ratio_per_sec: 0.0,
            mana_regen_ratio_per_sec: 0.0,
            last_energy_ms: None,
            energy_current: None,
            energy_max: None,
            energy_regen_per_min: base_energy,
            home_ready_at_ms: 0.0,
            commons_ready_at_ms: 0.0,
            sigil_end_ms: None,
        }
    }

    /// Updates health & mana regen estimators from out-of-combat observations.
    pub fn record_vitals(
        &mut self,
        now_ms: f64,
        health_ratio: Option<f64>,
        mana_ratio: Option<f64>,
        in_combat: bool,
    ) {
        if !now_ms.is_finite() || now_ms < 0.0 {
            return;
        }
        if let Some(prev_ms) = self.last_vitals_ms {
            let dt_ms = now_ms - prev_ms;
            if !in_combat && dt_ms >= self.config.min_sample_dt_ms {
                let dt_sec = dt_ms / 1000.0;
                if let (Some(prev_h), Some(curr_h)) = (self.last_health_ratio, health_ratio) {
                    if curr_h.is_finite() && curr_h > prev_h && curr_h <= 1.0 {
                        let inst = (curr_h - prev_h) / dt_sec;
                        self.health_regen_ratio_per_sec = if self.health_regen_ratio_per_sec <= 0.0
                        {
                            inst
                        } else {
                            0.35 * inst + 0.65 * self.health_regen_ratio_per_sec
                        };
                    }
                }
                if let (Some(prev_m), Some(curr_m)) = (self.last_mana_ratio, mana_ratio) {
                    if curr_m.is_finite() && curr_m > prev_m && curr_m <= 1.0 {
                        let inst = (curr_m - prev_m) / dt_sec;
                        self.mana_regen_ratio_per_sec = if self.mana_regen_ratio_per_sec <= 0.0 {
                            inst
                        } else {
                            0.35 * inst + 0.65 * self.mana_regen_ratio_per_sec
                        };
                    }
                }
            }
        }
        if let Some(h) = health_ratio.filter(|v| v.is_finite()) {
            self.last_health_ratio = Some(h.clamp(0.0, 1.0));
        }
        if let Some(m) = mana_ratio.filter(|v| v.is_finite()) {
            self.last_mana_ratio = Some(m.clamp(0.0, 1.0));
        }
        self.last_vitals_ms = Some(now_ms);
    }

    /// Updates observed current/max Energy and calibrates observed energy/minute regen rate.
    pub fn record_energy(&mut self, now_ms: f64, current: f64, max: f64) {
        if !now_ms.is_finite()
            || now_ms < 0.0
            || !current.is_finite()
            || !max.is_finite()
            || max <= 0.0
        {
            return;
        }
        let clamped_curr = current.clamp(0.0, max);
        if let (Some(prev_ms), Some(prev_e)) = (self.last_energy_ms, self.energy_current) {
            let dt_ms = now_ms - prev_ms;
            if dt_ms >= self.config.min_sample_dt_ms && clamped_curr > prev_e {
                let inst_per_min = (clamped_curr - prev_e) / (dt_ms / 60_000.0);
                // Guard against instant potion/elixir refills (< 2s huge jump) distorting passive regen
                if inst_per_min <= 20.0 {
                    self.energy_regen_per_min =
                        0.4 * inst_per_min + 0.6 * self.energy_regen_per_min;
                }
            }
        }
        self.last_energy_ms = Some(now_ms);
        self.energy_current = Some(clamped_curr);
        self.energy_max = Some(max);
    }

    pub fn mark_home_teleport_used(&mut self, now_ms: f64) {
        if now_ms.is_finite() && now_ms >= 0.0 {
            self.home_ready_at_ms = now_ms + self.config.home_teleport_cooldown_sec * 1000.0;
        }
    }

    pub fn mark_commons_teleport_used(&mut self, now_ms: f64) {
        if now_ms.is_finite() && now_ms >= 0.0 {
            self.commons_ready_at_ms = now_ms + self.config.commons_teleport_cooldown_sec * 1000.0;
        }
    }

    pub fn start_sigil_countdown(&mut self, now_ms: f64, duration_sec: f64) {
        if now_ms.is_finite() && now_ms >= 0.0 && duration_sec.is_finite() && duration_sec > 0.0 {
            self.sigil_end_ms = Some(now_ms + duration_sec * 1000.0);
        }
    }

    pub fn clear_sigil(&mut self) {
        self.sigil_end_ms = None;
    }

    pub fn snapshot(&self, now_ms: f64) -> W101TimerSnapshot {
        let now = if now_ms.is_finite() && now_ms >= 0.0 {
            now_ms
        } else {
            0.0
        };
        let health_eta_full_sec = match (self.last_health_ratio, self.health_regen_ratio_per_sec) {
            (Some(h), _) if h >= 0.999 => 0.0,
            (Some(h), r) if r > 1e-6 => ((1.0 - h) / r).max(0.0),
            _ => 0.0,
        };
        let mana_eta_full_sec = match (self.last_mana_ratio, self.mana_regen_ratio_per_sec) {
            (Some(m), _) if m >= 0.999 => 0.0,
            (Some(m), r) if r > 1e-6 => ((1.0 - m) / r).max(0.0),
            _ => 0.0,
        };
        let energy_eta_full_sec = match (self.energy_current, self.energy_max) {
            (Some(c), Some(m)) if c >= m => 0.0,
            (Some(c), Some(m)) if self.energy_regen_per_min > 1e-6 => {
                ((m - c) / self.energy_regen_per_min) * 60.0
            }
            _ => 0.0,
        };
        let home_rem = ((self.home_ready_at_ms - now) / 1000.0).max(0.0);
        let commons_rem = ((self.commons_ready_at_ms - now) / 1000.0).max(0.0);
        let sigil_rem = self
            .sigil_end_ms
            .map_or(0.0, |end| ((end - now) / 1000.0).max(0.0));

        W101TimerSnapshot {
            timestamp_ms: now,
            health_ratio: self.last_health_ratio,
            mana_ratio: self.last_mana_ratio,
            health_regen_ratio_per_sec: self.health_regen_ratio_per_sec,
            mana_regen_ratio_per_sec: self.mana_regen_ratio_per_sec,
            health_eta_full_sec,
            mana_eta_full_sec,
            energy_current: self.energy_current,
            energy_max: self.energy_max,
            energy_regen_per_min: self.energy_regen_per_min,
            energy_eta_full_sec,
            home_teleport_ready: home_rem <= 0.0,
            home_cooldown_remaining_sec: home_rem,
            commons_teleport_ready: commons_rem <= 0.0,
            commons_cooldown_remaining_sec: commons_rem,
            sigil_active: sigil_rem > 0.0,
            sigil_remaining_sec: sigil_rem,
        }
    }

    /// Exports flat key-value facts ready for `MaelstromDataServer` `broadcast_facts`.
    pub fn to_broadcast_kv(&self, now_ms: f64) -> BTreeMap<String, String> {
        let s = self.snapshot(now_ms);
        let mut kv = BTreeMap::new();
        kv.insert(
            "timers.health_regen_per_sec".to_string(),
            format!("{:.4}", s.health_regen_ratio_per_sec),
        );
        kv.insert(
            "timers.health_eta_full_sec".to_string(),
            format!("{:.1}", s.health_eta_full_sec),
        );
        kv.insert(
            "timers.mana_regen_per_sec".to_string(),
            format!("{:.4}", s.mana_regen_ratio_per_sec),
        );
        kv.insert(
            "timers.mana_eta_full_sec".to_string(),
            format!("{:.1}", s.mana_eta_full_sec),
        );
        kv.insert(
            "timers.energy_regen_per_min".to_string(),
            format!("{:.3}", s.energy_regen_per_min),
        );
        kv.insert(
            "timers.energy_eta_full_sec".to_string(),
            format!("{:.1}", s.energy_eta_full_sec),
        );
        kv.insert(
            "timers.home_teleport_ready".to_string(),
            s.home_teleport_ready.to_string(),
        );
        kv.insert(
            "timers.home_cooldown_sec".to_string(),
            format!("{:.1}", s.home_cooldown_remaining_sec),
        );
        kv.insert(
            "timers.commons_teleport_ready".to_string(),
            s.commons_teleport_ready.to_string(),
        );
        kv.insert(
            "timers.commons_cooldown_sec".to_string(),
            format!("{:.1}", s.commons_cooldown_remaining_sec),
        );
        kv.insert(
            "timers.sigil_active".to_string(),
            s.sigil_active.to_string(),
        );
        kv.insert(
            "timers.sigil_remaining_sec".to_string(),
            format!("{:.1}", s.sigil_remaining_sec),
        );
        kv
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_vitals_energy_regen_teleport_cooldowns_and_sigil_countdown() {
        let mut mon = W101TimerAndRegenMonitor::default();
        assert!(mon.snapshot(0.0).home_teleport_ready);
        assert!(mon.snapshot(0.0).commons_teleport_ready);

        // Out-of-combat health regen: 0.50 -> 0.70 over 4s = 0.05/sec -> ETA ~6s
        mon.record_vitals(0.0, Some(0.50), Some(0.40), false);
        mon.record_vitals(4_000.0, Some(0.70), Some(0.60), false);
        let snap1 = mon.snapshot(4_000.0);
        assert!((snap1.health_regen_ratio_per_sec - 0.05).abs() < 1e-6);
        assert!((snap1.health_eta_full_sec - 6.0).abs() < 0.1);

        // Energy regen: +1 energy in 5 minutes (300_000 ms) -> blended > default 0.10/min
        mon.record_energy(0.0, 50.0, 100.0);
        mon.record_energy(300_000.0, 51.0, 100.0);
        let snap2 = mon.snapshot(300_000.0);
        assert!(snap2.energy_regen_per_min > 0.10);
        assert!(snap2.energy_eta_full_sec > 0.0);

        // Home & Commons teleport cooldowns + Sigil 10s countdown
        mon.mark_home_teleport_used(10_000.0);
        mon.mark_commons_teleport_used(10_000.0);
        mon.start_sigil_countdown(10_000.0, 10.0);
        let mid = mon.snapshot(15_000.0);
        assert!(!mid.home_teleport_ready);
        assert!((mid.home_cooldown_remaining_sec - 115.0).abs() < 1e-6);
        assert!(mid.sigil_active);
        assert!((mid.sigil_remaining_sec - 5.0).abs() < 1e-6);

        let done = mon.snapshot(140_000.0);
        assert!(done.home_teleport_ready);
        assert!(done.commons_teleport_ready);
        assert!(!done.sigil_active);
        assert_eq!(done.sigil_remaining_sec, 0.0);
    }
}
