//! host_telemetry — read-only ingestion of a C# host snapshot into the Rust runner.
//!
//! Uses maelstrom-fallback's reviewed host-state qualification and pure autonomy bridge.
//! No pipe connection is opened here; the runner stays a consumer of saved, fresh snapshots.
//! Wizard school is engine configuration and is NOT inferred from telemetry.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.telemetry.host-ingest",
        inputs: &["host-snapshot-file"],
        outputs: &["qualified-observation"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use std::path::Path;

use crate::platform_runner::PlatformRuntimeRunner;

#[derive(Debug, Clone, PartialEq)]
pub struct HostTelemetry {
    pub connected: bool,
    pub bt_status: String,
    pub zone: Option<String>,
    /// World position [x, y, z] from `position.*` aliases; no yaw is invented.
    pub position: Option<[f64; 3]>,
    pub potions: Option<u32>,
    pub native_idle: Option<bool>,
    pub in_combat: Option<bool>,
    pub health_pct: Option<f64>,
    pub mana_pct: Option<f64>,
    pub proposed_intent: Option<String>,
}

/// Parse and qualify a saved snapshot file; returns None-valued fields for unknown readings.
pub fn from_snapshot_file(data_root: &Path, snapshot: &Path) -> Result<HostTelemetry, String> {
    let result = maelstrom_fallback::maelstrom_bridge::ingest_snapshot_file(data_root, snapshot)
        .map_err(|error| format!("host snapshot rejected: {error}"))?;
    Ok(HostTelemetry {
        connected: result.cycle.connected,
        bt_status: result.cycle.bt_status,
        zone: result.cycle.current_zone,
        position: result.state.position,
        potions: result
            .state
            .potions_current
            .and_then(|value| (value.is_finite() && value >= 0.0).then_some(value as u32)),
        native_idle: result.state.native_idle,
        in_combat: result.cycle.in_combat,
        health_pct: result.cycle.health_pct,
        mana_pct: result.cycle.mana_pct,
        proposed_intent: result.cycle.proposed_intent,
    })
}

impl HostTelemetry {
    /// Apply only qualified readings the runner has setters for; never fabricate a value.
    pub fn apply(&self, runner: &mut PlatformRuntimeRunner) {
        if let Some(zone) = &self.zone {
            runner.set_current_zone(zone.clone());
        }
        if let Some(potions) = self.potions {
            runner.set_available_potions(potions);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use maelstrom_core::dispatch_supervisor::OperatingMode;
    use maelstrom_core::normalized_interaction::{
        InteractionViewport, NormalizedInteractionScaler,
    };
    use maelstrom_w101::combat_turn_evaluator::{CombatTurnEvaluator, MagicSchool};
    use std::sync::Arc;

    fn fresh_snapshot() -> String {
        let now = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ");
        let alias = |id: &str, data_type: &str, value: &str| -> String {
            format!(
                r#"{{"id":"{id}","dataType":"{data_type}","value":{value},"quality":"fresh","targetId":"12345/67890","observedUtc":"{now}","source":"reviewed-w101-ui-tree","gameId":"wizard101"}}"#
            )
        };
        let aliases = [
            alias("zone.name", "STRING", r#""TheCommons""#),
            alias("position.x", "REAL", "10.0"),
            alias("position.y", "REAL", "20.0"),
            alias("position.z", "REAL", "30.0"),
            alias("potions", "REAL", "3.0"),
            alias("nativeIdle", "BOOL", "true"),
            alias("combat.active", "BOOL", "false"),
            alias("health", "REAL", "50.0"),
            alias("health.max", "DINT", "100"),
        ]
        .join(",");
        format!(
            r#"{{"schemaVersion":1,"connected":true,"facts":{{"targetId":"12345/67890","source":"reviewed-w101-ui-tree","observedUtc":"{now}","gameId":"wizard101"}},"aliases":[{aliases}],"unavailable":[]}}"#
        )
    }

    #[test]
    fn ingests_qualified_snapshot_without_live_contact() {
        let dir = std::env::temp_dir().join(format!("maelstrom-telemetry-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("snapshot.json");
        let raw = fresh_snapshot();
        std::fs::write(&path, &raw).unwrap();
        let telemetry = from_snapshot_file(&dir, &path).expect("snapshot");
        assert!(telemetry.connected);
        assert_eq!(telemetry.zone.as_deref(), Some("TheCommons"));
        assert_eq!(telemetry.position, Some([10.0, 20.0, 30.0]));
        assert_eq!(telemetry.potions, Some(3));
        assert_eq!(telemetry.native_idle, Some(true));
        assert_eq!(telemetry.in_combat, Some(false));
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn apply_sets_only_qualified_runner_fields() {
        use crate::platform_runner::{MockScreenCapturer, MockWindowTracker, PlatformRunnerConfig};
        use crate::safe_input_actuator::{FailSafeInputActuator, SafeActuatorConfig};

        let telemetry = HostTelemetry {
            connected: true,
            bt_status: "Running".into(),
            zone: Some("Ravenwood".into()),
            position: Some([1.0, 2.0, 3.0]),
            potions: Some(2),
            native_idle: Some(true),
            in_combat: Some(false),
            health_pct: Some(0.5),
            mana_pct: Some(0.5),
            proposed_intent: None,
        };
        let (actuator, _) = FailSafeInputActuator::new_mock(SafeActuatorConfig::default());
        let mut runner = PlatformRuntimeRunner::new(
            PlatformRunnerConfig {
                target_title: "WizardGraphicalClient".into(),
                auto_attach: true,
                fallback_dimensions: (1280, 720),
            },
            Arc::new(MockWindowTracker::new()),
            Arc::new(MockScreenCapturer::new()),
            Arc::new(actuator),
            Default::default(),
            CombatTurnEvaluator::new(MagicSchool::Fire, 1.0),
            NormalizedInteractionScaler::new(InteractionViewport::new(1280, 720)),
            OperatingMode::Normal,
            1,
        );
        telemetry.apply(&mut runner);
        let report = runner.tick(0.0, None, &[], None, None, None, None, false, true);
        assert_eq!(report.current_zone, "WizardCity_Ravenwood");
        assert_eq!(runner.available_potions(), 2);
    }
}
