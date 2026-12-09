//! `virtual_gamepad`: fail-closed ViGEmBus-shaped gamepad backend seam (`PROP-GAMEPAD-01`).
//!
//! Owns the translation from a [`SomaticControlFrame`] and [`TractionEnvelope`] into a
//! platform-neutral [`GamepadReport`] and its 20-byte `XUSB_REPORT` wire shape. This module
//! does **not** install a driver, load `ViGEmClient.dll`, open a device, or dispatch input.
//! A concrete backend must be injected; the default [`UnavailableGamepadBackend`] fails closed.
//! No game goal is pursued here; reports are candidate control frames only.

use maelstrom_core::data_service::{CallSpec, ModuleRegistry};
use maelstrom_core::privacy_gate::EgressPolicy;
use maelstrom_core::wasd_modulator::{SomaticControlFrame, TractionEnvelope};

/// This module's registry, stacked into the platform data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.input.virtual-gamepad-report",
        inputs: &["somatic-frame", "traction-envelope"],
        outputs: &["gamepad-report", "xusb-report-bytes"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

/// XInput-standard `XUSB_REPORT` byte count used by ViGEmBus virtual Xbox controllers.
pub const XUSB_REPORT_BYTES: usize = 20;

/// Platform-neutral gamepad report. Stick axes are `Q0.15`; triggers are `0..=255`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct GamepadReport {
    pub buttons: u16,
    pub left_stick_x: i16,
    pub left_stick_y: i16,
    pub right_stick_x: i16,
    pub right_stick_y: i16,
    pub left_trigger: u8,
    pub right_trigger: u8,
}

impl GamepadReport {
    /// Converts a somatic frame into a virtual gamepad report. Traction is consulted only for
    /// trigger scaling; it never invents stick motion that the caller did not supply.
    /// Marked hot-path: pure arithmetic, no heap, no locks, no unwrap.
    /// /// hot_path
    #[must_use]
    pub const fn from_somatic(frame: SomaticControlFrame, traction: TractionEnvelope) -> Self {
        let grip = traction.surface_grip_q16;
        let grip_u32 = grip as u32;
        let scaled_throttle = ((frame.throttle_rt_u8 as u32 * grip_u32) / u16::MAX as u32) as u8;
        let scaled_brake = ((frame.brake_lt_u8 as u32 * grip_u32) / u16::MAX as u32) as u8;
        Self {
            buttons: frame.action_buttons_mask,
            left_stick_x: frame.steer_or_strafe_q15,
            left_stick_y: frame.longitudinal_stick_q15,
            right_stick_x: frame.gaze_yaw_rate_q15,
            right_stick_y: frame.gaze_pitch_rate_q15,
            left_trigger: scaled_brake,
            right_trigger: scaled_throttle,
        }
    }

    /// Encodes the canonical 20-byte `XUSB_REPORT`: button flags LE u16, triggers, sticks LE i16,
    /// and two reserved trailing bytes. No driver, device or OS handle is involved.
    /// /// hot_path
    #[must_use]
    pub const fn encode_xusb(self) -> [u8; XUSB_REPORT_BYTES] {
        let mut out = [0u8; XUSB_REPORT_BYTES];
        let b = self.buttons.to_le_bytes();
        out[0] = b[0];
        out[1] = b[1];
        out[2] = self.left_trigger;
        out[3] = self.right_trigger;
        let lx = self.left_stick_x.to_le_bytes();
        out[4] = lx[0];
        out[5] = lx[1];
        let ly = self.left_stick_y.to_le_bytes();
        out[6] = ly[0];
        out[7] = ly[1];
        let rx = self.right_stick_x.to_le_bytes();
        out[8] = rx[0];
        out[9] = rx[1];
        let ry = self.right_stick_y.to_le_bytes();
        out[10] = ry[0];
        out[11] = ry[1];
        out
    }
}

/// Driver-independent backend contract. Implementations are injected by bootstrap code.
pub trait VirtualGamepadBackend: Send + Sync {
    /// Stable kind label for receipts and Studio telemetry.
    fn kind(&self) -> &'static str;
    /// Whether a reviewed driver/device is actually available. Default: unavailable.
    fn is_available(&self) -> bool {
        false
    }
    /// Submits one report. Implementations must fail closed when `is_available()` is false.
    fn submit(&self, _report: GamepadReport) -> Result<(), String> {
        Err(format!("{} virtual gamepad unavailable", self.kind()))
    }
    /// Releases any held virtual buttons. Fail-closed default is a no-op only when nothing was sent.
    fn reset(&self) -> Result<(), String> {
        Ok(())
    }
}

/// Default backend: always unavailable, always fails closed on submit.
#[derive(Debug, Default, Clone, Copy)]
pub struct UnavailableGamepadBackend;

impl VirtualGamepadBackend for UnavailableGamepadBackend {
    fn kind(&self) -> &'static str {
        "unavailable"
    }
}

/// In-memory dry-run backend for Observe/Calibrate fixtures. It never touches a device.
#[derive(Debug, Default)]
pub struct DryRunGamepadBackend {
    last: std::sync::Mutex<Option<GamepadReport>>,
}

impl VirtualGamepadBackend for DryRunGamepadBackend {
    fn kind(&self) -> &'static str {
        "dry-run"
    }
    fn is_available(&self) -> bool {
        true
    }
    fn submit(&self, report: GamepadReport) -> Result<(), String> {
        *self
            .last
            .lock()
            .map_err(|_| "dry-run lock poisoned".to_string())? = Some(report);
        Ok(())
    }
    fn reset(&self) -> Result<(), String> {
        *self.lock_last()? = None;
        Ok(())
    }
}

impl DryRunGamepadBackend {
    fn lock_last(&self) -> Result<std::sync::MutexGuard<'_, Option<GamepadReport>>, String> {
        self.last
            .lock()
            .map_err(|_| "dry-run lock poisoned".to_string())
    }
    /// Returns the last dry-run report without mutating it.
    pub fn last_report(&self) -> Result<Option<GamepadReport>, String> {
        Ok(*self.lock_last()?)
    }
}

/// Explicit driver-endpoint descriptor. No endpoint is contacted by this module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VigemTargetSpec {
    pub endpoint_id: String,
    pub locality_ip: String,
    pub egress_policy: EgressPolicy,
}

impl VigemTargetSpec {
    /// Validates that a future driver endpoint is loopback/private-LAN under `LocalOnly`.
    pub fn validate(&self) -> Result<(), String> {
        if self.endpoint_id.trim().is_empty() {
            return Err("vigem endpoint id required".into());
        }
        if !maelstrom_core::privacy_gate::is_egress_permitted(self.egress_policy, &self.locality_ip)
        {
            return Err("vigem endpoint violates egress policy".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unavailable_backend_fails_closed() {
        let backend = UnavailableGamepadBackend;
        assert!(!backend.is_available());
        assert!(backend
            .submit(GamepadReport::from_somatic(
                SomaticControlFrame::default(),
                TractionEnvelope::default()
            ))
            .is_err());
    }

    #[test]
    fn encodes_xusb_report_without_driver() {
        let report = GamepadReport {
            buttons: 0x0102,
            left_stick_x: -1,
            left_stick_y: 2,
            right_stick_x: 3,
            right_stick_y: -4,
            left_trigger: 9,
            right_trigger: 8,
        };
        let bytes = report.encode_xusb();
        assert_eq!(bytes.len(), XUSB_REPORT_BYTES);
        assert_eq!(bytes[0], 0x02);
        assert_eq!(bytes[1], 0x01);
        assert_eq!(bytes[2], 9);
        assert_eq!(bytes[3], 8);
        assert_eq!(i16::from_le_bytes([bytes[4], bytes[5]]), -1);
        assert_eq!(i16::from_le_bytes([bytes[10], bytes[11]]), -4);
    }

    #[test]
    fn dry_run_backend_records_without_dispatch() {
        let backend = DryRunGamepadBackend::default();
        let report = GamepadReport::from_somatic(
            SomaticControlFrame::default(),
            TractionEnvelope::default(),
        );
        backend.submit(report).expect("dry-run submit");
        assert_eq!(backend.last_report().expect("last"), Some(report));
        backend.reset().expect("reset");
        assert_eq!(backend.last_report().expect("last"), None);
    }

    #[test]
    fn vigem_spec_rejects_public_endpoint() {
        let bad = VigemTargetSpec {
            endpoint_id: "cloud".into(),
            locality_ip: "8.8.8.8".into(),
            egress_policy: EgressPolicy::LocalOnly,
        };
        assert!(bad.validate().is_err());
        let ok = VigemTargetSpec {
            endpoint_id: "local".into(),
            locality_ip: "127.0.0.1".into(),
            egress_policy: EgressPolicy::LocalOnly,
        };
        assert!(ok.validate().is_ok());
    }
}
