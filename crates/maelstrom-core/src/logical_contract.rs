#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `logical_contract`: Capability-addressed logical-key seam uniting Maelstrom (Surface / UI plane)
//! and Marionette (Process / Memory plane) under one target lifecycle and blackboard (`PROP-M2M-BUS-01`).
//!
//! # Purpose & Safety Invariants
//! - Providers speak in validated [`LogicalKey`] names (`"world.player.hp"`, `"ui.login.submit"`)
//!   instead of hardcoded pixel coordinates or raw virtual addresses.
//! - [`TargetDescriptor`] pins a verified process epoch (`pid`, `image_sha256`, `build_fingerprint`,
//!   `epoch_generation`). [`LogicalBlackboard`] refuses observations from stale epochs, non-finite
//!   floats, oversize byte blobs, or backward per-source timestamps, and wipes all cached state
//!   atomically on target detach or crash.
//! - [`Command`] separates zero-input [`CommandAction::InspectOnly`] (`Observe`) from lease-gated UI
//!   actuation (`Play`), and explicitly rejects memory-write / freeze verbs (`AGENTS.md` boundary).

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt;
use serde::{de, Deserialize, Deserializer, Serialize, Serializer};

use crate::data_service::{CallSpec, Capability, CapabilityProviderMut, DataTopic, ModuleRegistry};

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "core.contract.logical-blackboard",
        inputs: &["target-descriptor", "observations", "commands"],
        outputs: &["blackboard-snapshot", "command-admissibility"],
        subscribes: &[DataTopic::Context, DataTopic::Governance],
        publishes: &[DataTopic::Context],
    }],
    calls: &[],
};

/// Maximum character length of a [`LogicalKey`] (`"domain.subsystem.field"`).
pub const MAX_LOGICAL_KEY_LEN: usize = 128;

/// Maximum byte payload carried inside [`LogicalValue::Bytes`] (`4 KiB`, matching read-memory page cap).
pub const MAX_LOGICAL_BYTES_LEN: usize = 4096;

/// Maximum UTF-8 text length carried inside [`LogicalValue::Text`] or [`CommandAction::TypeText`].
pub const MAX_LOGICAL_TEXT_LEN: usize = 1024;

/// Maximum bounded key-hold duration (`5_000 ms`) permitted in [`CommandAction::HoldKey`].
pub const MAX_COMMAND_HOLD_MS: u32 = 5_000;

/// Maximum distinct logical keys retained concurrently in [`LogicalBlackboard`].
pub const MAX_BLACKBOARD_KEYS: usize = 1024;

/// Attachment plane separating foreground UI surface providers from background process providers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentPlane {
    /// Maelstrom plane: window capture, OCR, UIA control trees, and lease-gated UI input.
    Surface,
    /// Marionette plane: read-only process memory chains, build-drift checks, and save inspection.
    Process,
}

/// Validated dotted ASCII identifier (`"world.player.hp"`, `"ui.login.submit"`).
///
/// Invariants: `1..=MAX_LOGICAL_KEY_LEN` bytes, at least two dot-separated non-empty segments,
/// each character in `[a-zA-Z0-9_-]`. Validated on construction and deserialization.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LogicalKey(String);

impl LogicalKey {
    /// Validates and constructs a [`LogicalKey`], failing closed on empty, malformed, or unsegmented keys.
    pub fn new(raw: impl AsRef<str>) -> Result<Self, String> {
        let s = raw.as_ref();
        if s.is_empty() || s.len() > MAX_LOGICAL_KEY_LEN {
            return Err(format!(
                "invalid logical key length {} (expected 1..={MAX_LOGICAL_KEY_LEN})",
                s.len()
            ));
        }
        let mut segment_count = 0usize;
        for seg in s.split('.') {
            if seg.is_empty() {
                return Err(format!("logical key '{s}' contains an empty segment"));
            }
            if !seg
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            {
                return Err(format!(
                    "logical key '{s}' contains disallowed characters (allowed: ASCII alphanumeric, '_', '-')"
                ));
            }
            segment_count += 1;
        }
        if segment_count < 2 {
            return Err(format!(
                "logical key '{s}' must have at least 2 dot-separated segments (e.g. 'world.player.hp')"
            ));
        }
        Ok(Self(s.to_string()))
    }

    /// Borrows the validated canonical key string.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for LogicalKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for LogicalKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for LogicalKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::new(raw).map_err(de::Error::custom)
    }
}

/// Verified external process identity owned exclusively by the Host for one attach epoch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetDescriptor {
    /// Canonical lowercase workspace/game slug (`"w101"`, `"minecraft"`, `"dodge"`).
    pub game_id: String,
    /// Verified non-zero OS process identifier.
    pub pid: u32,
    /// Optional OS window handle (`HWND` on Windows; `None` for headless/save-only inspection).
    pub window_handle: Option<u64>,
    /// Executable image basename (`"WizardGraphicalClient.exe"`, `"Minecraft.Windows.exe"`).
    pub process_name: String,
    /// Verified 64-character lowercase SHA-256 hex digest of the executable image.
    pub image_sha256: String,
    /// Pinned build fingerprint from the active game pack (`<edition>-sha256:<64hex>` or `<64hex>`).
    pub build_fingerprint: String,
    /// Monotonically increasing host attach generation (`>= 1`). Increments on every attach.
    pub epoch_generation: u64,
}

impl TargetDescriptor {
    /// Validates that all identity fields are non-empty, `pid > 0`, `epoch_generation > 0`,
    /// `image_sha256` is 64 hex chars, and `build_fingerprint` is pinned (never `"auto"`).
    pub fn validate(&self) -> Result<(), String> {
        if self.game_id.trim().is_empty() {
            return Err("target.game_id must not be empty".into());
        }
        if self.pid == 0 {
            return Err("target.pid must be non-zero".into());
        }
        if self.window_handle == Some(0) {
            return Err("target.window_handle cannot be Some(0)".into());
        }
        if self.process_name.trim().is_empty() {
            return Err("target.process_name must not be empty".into());
        }
        if self.epoch_generation == 0 {
            return Err("target.epoch_generation must be >= 1".into());
        }
        if self.image_sha256.len() != 64
            || !self.image_sha256.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err("target.image_sha256 must be 64 hexadecimal characters".into());
        }
        let fp = self.build_fingerprint.trim();
        if fp.is_empty() || fp.eq_ignore_ascii_case("auto") {
            return Err("target.build_fingerprint must be pinned (not empty or 'auto')".into());
        }
        Ok(())
    }
}

/// Typed, bounded value carried by an [`Observation`] or [`Command`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "data", rename_all = "snake_case")]
pub enum LogicalValue {
    /// Boolean state flag.
    Bool(bool),
    /// Signed 64-bit integer reading.
    Int(i64),
    /// Finite IEEE-754 double reading (`NaN`/`Infinity` rejected by [`Self::validate`]).
    Float(f64),
    /// Bounded UTF-8 text (`<= MAX_LOGICAL_TEXT_LEN` bytes).
    Text(String),
    /// Finite 3D vector (`[x, y, z]`, e.g. world pose).
    Vec3([f64; 3]),
    /// Bounded raw byte slice (`<= MAX_LOGICAL_BYTES_LEN` bytes).
    Bytes(Vec<u8>),
    /// Client-relative or screen rectangle (`w >= 0`, `h >= 0`).
    Rect {
        /// Left X coordinate in pixels.
        x: i32,
        /// Top Y coordinate in pixels.
        y: i32,
        /// Non-negative width in pixels.
        w: i32,
        /// Non-negative height in pixels.
        h: i32,
    },
}

impl LogicalValue {
    /// Validates numeric finiteness, non-negative rectangle dimensions, and payload size caps.
    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::Bool(_) | Self::Int(_) => Ok(()),
            Self::Float(v) => {
                if !v.is_finite() {
                    return Err("logical float value must be finite".into());
                }
                Ok(())
            }
            Self::Text(s) => {
                if s.len() > MAX_LOGICAL_TEXT_LEN {
                    return Err(format!(
                        "logical text length {} exceeds {MAX_LOGICAL_TEXT_LEN}",
                        s.len()
                    ));
                }
                Ok(())
            }
            Self::Vec3(coords) => {
                if !coords.iter().all(|c| c.is_finite()) {
                    return Err("logical vec3 coordinates must all be finite".into());
                }
                Ok(())
            }
            Self::Bytes(buf) => {
                if buf.len() > MAX_LOGICAL_BYTES_LEN {
                    return Err(format!(
                        "logical byte slice length {} exceeds {MAX_LOGICAL_BYTES_LEN}",
                        buf.len()
                    ));
                }
                Ok(())
            }
            Self::Rect { w, h, .. } => {
                if *w < 0 || *h < 0 {
                    return Err(format!("logical rect dimensions must be >= 0, got {w}x{h}"));
                }
                Ok(())
            }
        }
    }
}

/// Timestamped, plane-attributed reading emitted by Maelstrom or Marionette into [`LogicalBlackboard`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Observation {
    /// Canonical logical destination key.
    pub key: LogicalKey,
    /// Validated value payload.
    pub value: LogicalValue,
    /// Monotonic capture timestamp in nanoseconds.
    pub timestamp_ns: u64,
    /// Originating plane (`Surface` vs. `Process`).
    pub plane: AttachmentPlane,
    /// Non-empty provider identifier (`"maelstrom.uia"`, `"marionette.mem"`, `"minecraft.save"`).
    pub source: String,
    /// Host attach epoch generation under which this reading was captured.
    pub epoch_generation: u64,
}

impl Observation {
    /// Validates value bounds, non-empty provider source, and positive epoch generation.
    pub fn validate(&self) -> Result<(), String> {
        if self.source.trim().is_empty() {
            return Err("observation.source must not be empty".into());
        }
        if self.epoch_generation == 0 {
            return Err("observation.epoch_generation must be >= 1".into());
        }
        self.value.validate()
    }
}

/// Bounded interaction verbs permitted across the logical seam.
///
/// Memory-write (`write_value`, `mem.write`) and process-freeze verbs are intentionally absent and
/// rejected by [`Command::from_verb`] to enforce `AGENTS.md` and `W101_CLIENT_SIDE_EXCEPTION_20261110.md`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "verb", rename_all = "snake_case")]
pub enum CommandAction {
    /// Zero-input read/query against a logical key (`Observe` tier; no input lease needed).
    InspectOnly,
    /// Single UI point activation resolved via the target profile (`Play` tier; requires lease).
    Click,
    /// Discrete logical key tap (`Play` tier; requires lease).
    TapKey {
        /// Canonical key token (`"W"`, `"Space"`, `"X"`, `"Escape"`).
        key_token: String,
    },
    /// Bounded key hold (`1..=MAX_COMMAND_HOLD_MS`, `Play` tier; requires lease).
    HoldKey {
        /// Canonical key token (`"W"`, `"A"`, `"S"`, `"D"`).
        key_token: String,
        /// Bounded hold duration in milliseconds (`1..=5_000`).
        duration_ms: u32,
    },
    /// Bounded UI text entry (`Play` tier; requires lease).
    TypeText {
        /// UTF-8 text to enter (`1..=MAX_LOGICAL_TEXT_LEN` bytes).
        text: String,
    },
}

/// Logical command routed by the Host to the owning provider.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Command {
    /// Logical UI control or intent key (`"ui.login.submit"`, `"intent.move.forward"`).
    pub target: LogicalKey,
    /// Bounded action verb.
    pub action: CommandAction,
    /// Optional structured parameter payload.
    pub payload: Option<LogicalValue>,
}

impl Command {
    /// Constructs a [`Command`] from a string verb name, explicitly rejecting memory-write,
    /// process-freeze, packet-injection, and unknown verbs fail-closed.
    pub fn from_verb(
        target: LogicalKey,
        verb: &str,
        payload: Option<LogicalValue>,
    ) -> Result<Self, String> {
        let action = match verb.trim() {
            "inspect" | "observe" => CommandAction::InspectOnly,
            "click" => CommandAction::Click,
            "tap_key" => {
                let Some(LogicalValue::Text(ref k)) = payload else {
                    return Err("tap_key requires LogicalValue::Text key_token payload".into());
                };
                CommandAction::TapKey {
                    key_token: k.clone(),
                }
            }
            "hold_key" => {
                return Err(
                    "use CommandAction::HoldKey with explicit bounded duration_ms (1..=5000)"
                        .into(),
                );
            }
            "type_text" => {
                let Some(LogicalValue::Text(ref t)) = payload else {
                    return Err("type_text requires LogicalValue::Text payload".into());
                };
                CommandAction::TypeText { text: t.clone() }
            }
            "write_value" | "mem.write" | "freeze" | "inject_packet" => {
                return Err(format!(
                    "prohibited command verb '{verb}': process memory writes/freezes and packet injection violate AGENTS.md"
                ));
            }
            other => return Err(format!("unknown command verb '{other}'")),
        };
        let cmd = Self {
            target,
            action,
            payload,
        };
        cmd.validate()?;
        Ok(cmd)
    }

    /// Returns `true` when executing this command requires the single `platform.input.os-lease`.
    pub const fn requires_input_lease(&self) -> bool {
        !matches!(self.action, CommandAction::InspectOnly)
    }

    /// Validates action bounds (`duration_ms`, non-empty tokens, and optional payload validity).
    pub fn validate(&self) -> Result<(), String> {
        match &self.action {
            CommandAction::InspectOnly | CommandAction::Click => {}
            CommandAction::TapKey { key_token } => {
                if key_token.trim().is_empty() || key_token.len() > 32 {
                    return Err("tap_key key_token must be 1..=32 non-blank chars".into());
                }
            }
            CommandAction::HoldKey {
                key_token,
                duration_ms,
            } => {
                if key_token.trim().is_empty() || key_token.len() > 32 {
                    return Err("hold_key key_token must be 1..=32 non-blank chars".into());
                }
                if *duration_ms == 0 || *duration_ms > MAX_COMMAND_HOLD_MS {
                    return Err(format!(
                        "hold_key duration_ms {duration_ms} outside 1..={MAX_COMMAND_HOLD_MS}"
                    ));
                }
            }
            CommandAction::TypeText { text } => {
                if text.is_empty() || text.len() > MAX_LOGICAL_TEXT_LEN {
                    return Err(format!(
                        "type_text length {} outside 1..={MAX_LOGICAL_TEXT_LEN}",
                        text.len()
                    ));
                }
            }
        }
        if let Some(ref p) = self.payload {
            p.validate()?;
        }
        Ok(())
    }
}

/// Epoch-fenced fusion blackboard merging Maelstrom (`Surface`) and Marionette (`Process`) observations.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LogicalBlackboard {
    target: Option<TargetDescriptor>,
    entries: BTreeMap<LogicalKey, Observation>,
    source_watermarks_ns: BTreeMap<(LogicalKey, String), u64>,
}

impl LogicalBlackboard {
    /// Creates an empty, detached [`LogicalBlackboard`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Binds a freshly verified [`TargetDescriptor`], clearing any prior epoch's observations and watermarks.
    pub fn bind_target(&mut self, descriptor: TargetDescriptor) -> Result<(), String> {
        descriptor.validate()?;
        if let Some(ref prev) = self.target {
            if descriptor.epoch_generation <= prev.epoch_generation {
                return Err(format!(
                    "new target epoch_generation {} must exceed previous {}",
                    descriptor.epoch_generation, prev.epoch_generation
                ));
            }
        }
        self.entries.clear();
        self.source_watermarks_ns.clear();
        self.target = Some(descriptor);
        Ok(())
    }

    /// Detaches the current target (on process exit, crash, or explicit disconnect) and wipes all state.
    pub fn detach_and_clear(&mut self) {
        self.target = None;
        self.entries.clear();
        self.source_watermarks_ns.clear();
    }

    /// Borrows the currently bound [`TargetDescriptor`], if attached.
    pub fn target(&self) -> Option<&TargetDescriptor> {
        self.target.as_ref()
    }

    /// Ingests one [`Observation`], failing closed if detached, epoch-mismatched, invalid, full, or stale.
    pub fn ingest(&mut self, obs: Observation) -> Result<(), String> {
        let Some(ref target) = self.target else {
            return Err("blackboard is detached; refuse observation".into());
        };
        obs.validate()?;
        if obs.epoch_generation != target.epoch_generation {
            return Err(format!(
                "observation epoch_generation {} does not match attached target generation {}",
                obs.epoch_generation, target.epoch_generation
            ));
        }
        if !self.entries.contains_key(&obs.key) && self.entries.len() >= MAX_BLACKBOARD_KEYS {
            return Err(format!(
                "blackboard key capacity ({MAX_BLACKBOARD_KEYS}) reached"
            ));
        }
        let wm_key = (obs.key.clone(), obs.source.clone());
        if let Some(&prev_ns) = self.source_watermarks_ns.get(&wm_key) {
            if obs.timestamp_ns < prev_ns {
                return Err(format!(
                    "stale observation for '{}' from '{}': {} < {}",
                    obs.key, obs.source, obs.timestamp_ns, prev_ns
                ));
            }
        }
        self.source_watermarks_ns.insert(wm_key, obs.timestamp_ns);
        self.entries.insert(obs.key.clone(), obs);
        Ok(())
    }

    /// Looks up the latest [`Observation`] for `key`.
    pub fn get(&self, key: &LogicalKey) -> Option<&Observation> {
        self.entries.get(key)
    }

    /// Returns the number of active logical keys stored on the blackboard.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if the blackboard holds zero observations.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Exports all observations originating from `plane` in deterministic key order.
    pub fn observations_for_plane(&self, plane: AttachmentPlane) -> Vec<Observation> {
        self.entries
            .values()
            .filter(|o| o.plane == plane)
            .cloned()
            .collect()
    }
}

/// Request envelope for [`IngestLogicalObservations`].
pub struct LogicalIngestRequest<'a> {
    /// Batch of observations to validate and merge atomically in order.
    pub observations: &'a [Observation],
}

/// Typed `MasterRegistry` capability contract for `"core.contract.logical-blackboard"`.
pub struct IngestLogicalObservations;

impl Capability for IngestLogicalObservations {
    const ID: &'static str = "core.contract.logical-blackboard";
    type Request<'a> = LogicalIngestRequest<'a>;
    type Response = Result<usize, String>;
}

impl CapabilityProviderMut<IngestLogicalObservations> for LogicalBlackboard {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;

    fn invoke_mut(&mut self, req: LogicalIngestRequest<'_>) -> Result<usize, String> {
        let mut accepted = 0usize;
        for obs in req.observations {
            self.ingest(obs.clone())?;
            accepted += 1;
        }
        Ok(accepted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_service::MasterRegistry;

    fn sample_target(gen: u64) -> TargetDescriptor {
        TargetDescriptor {
            game_id: "w101".into(),
            pid: 4242,
            window_handle: Some(0x10020),
            process_name: "WizardGraphicalClient.exe".into(),
            image_sha256: "12fe6958c6b4b993856bdadca1a631263666d57c561d373c748360e43c92b960".into(),
            build_fingerprint:
                "w101-live-sha256:12fe6958c6b4b993856bdadca1a631263666d57c561d373c748360e43c92b960"
                    .into(),
            epoch_generation: gen,
        }
    }

    #[test]
    fn logical_key_rejects_malformed_names_and_roundtrips_serde() {
        for bad in [
            "",
            "single",
            ".leading.dot",
            "trailing.dot.",
            "double..dot",
            "space in.key",
            "slash/in.key",
        ] {
            assert!(LogicalKey::new(bad).is_err(), "expected error for '{bad}'");
        }
        let key = LogicalKey::new("world.player.hp").unwrap();
        let json = serde_json::to_string(&key).unwrap();
        assert_eq!(json, "\"world.player.hp\"");
        let parsed: LogicalKey = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, key);
        assert!(serde_json::from_str::<LogicalKey>("\"bad..key\"").is_err());
    }

    #[test]
    fn blackboard_fuses_surface_and_process_planes_rejects_stale_epochs_and_wipes_on_detach() {
        let mut reg = MasterRegistry::default();
        reg.register(&[&REGISTRY]).unwrap();

        let mut bb = LogicalBlackboard::new();
        let hp_key = LogicalKey::new("world.player.hp").unwrap();
        let btn_key = LogicalKey::new("ui.play.button").unwrap();

        // Detached blackboard rejects observations fail-closed.
        let obs_hp = Observation {
            key: hp_key.clone(),
            value: LogicalValue::Int(1450),
            timestamp_ns: 1_000,
            plane: AttachmentPlane::Process,
            source: "marionette.mem".into(),
            epoch_generation: 1,
        };
        assert!(bb.ingest(obs_hp.clone()).is_err());

        bb.bind_target(sample_target(1)).unwrap();
        let obs_btn = Observation {
            key: btn_key.clone(),
            value: LogicalValue::Rect {
                x: 400,
                y: 300,
                w: 120,
                h: 40,
            },
            timestamp_ns: 1_050,
            plane: AttachmentPlane::Surface,
            source: "maelstrom.uia".into(),
            epoch_generation: 1,
        };
        let count = reg
            .call_mut::<IngestLogicalObservations, _>(
                &mut bb,
                LogicalIngestRequest {
                    observations: &[obs_hp, obs_btn],
                },
            )
            .unwrap()
            .unwrap();
        assert_eq!(count, 2);
        assert_eq!(bb.observations_for_plane(AttachmentPlane::Process).len(), 1);
        assert_eq!(bb.observations_for_plane(AttachmentPlane::Surface).len(), 1);

        // Wrong epoch, backward timestamp, and NaN float all fail closed.
        let wrong_epoch = Observation {
            key: hp_key.clone(),
            value: LogicalValue::Int(999),
            timestamp_ns: 2_000,
            plane: AttachmentPlane::Process,
            source: "marionette.mem".into(),
            epoch_generation: 2,
        };
        assert!(bb.ingest(wrong_epoch).is_err());

        let backward_ts = Observation {
            key: hp_key.clone(),
            value: LogicalValue::Int(999),
            timestamp_ns: 999,
            plane: AttachmentPlane::Process,
            source: "marionette.mem".into(),
            epoch_generation: 1,
        };
        assert!(bb.ingest(backward_ts).is_err());

        let nan_obs = Observation {
            key: hp_key.clone(),
            value: LogicalValue::Float(f64::NAN),
            timestamp_ns: 3_000,
            plane: AttachmentPlane::Process,
            source: "marionette.mem".into(),
            epoch_generation: 1,
        };
        assert!(bb.ingest(nan_obs).is_err());

        // Detach wipes target, observations, and watermarks completely.
        bb.detach_and_clear();
        assert!(bb.is_empty());
        assert!(bb.target().is_none());
    }

    #[test]
    fn command_forbids_memory_writes_and_gates_play_verbs_on_lease() {
        let key = LogicalKey::new("world.player.hp").unwrap();
        for forbidden in ["write_value", "mem.write", "freeze", "inject_packet"] {
            let err = Command::from_verb(key.clone(), forbidden, Some(LogicalValue::Int(9999)))
                .unwrap_err();
            assert!(err.contains("prohibited"), "{forbidden}: {err}");
        }

        let inspect = Command::from_verb(key.clone(), "inspect", None).unwrap();
        assert!(!inspect.requires_input_lease());

        let click =
            Command::from_verb(LogicalKey::new("ui.login.submit").unwrap(), "click", None).unwrap();
        assert!(click.requires_input_lease());

        let over_hold = Command {
            target: LogicalKey::new("intent.move.forward").unwrap(),
            action: CommandAction::HoldKey {
                key_token: "W".into(),
                duration_ms: MAX_COMMAND_HOLD_MS + 1,
            },
            payload: None,
        };
        assert!(over_hold.validate().is_err());
    }
}
