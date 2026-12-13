//! `interaction_policy`: Wizard101 adapter admission gate (`tools/w101_interaction_policy.py`
//! counterpart).
//!
//! Only trusted code classifies an adapter identity. Imported manifests and generic live-control
//! permission cannot authorize process-memory observation, client hooks, injection, game traffic,
//! or unreviewed legacy executables.
//!
//! Unlike the transitional Python module's process-global flag, [`W101InteractionPolicy`] carries
//! `process_observation_allowed` explicitly by value (constructor injection, fail-closed `false` by
//! default, `no_std` + `alloc` compatible, zero ambient state).

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.adapter.admission-policy",
        inputs: &["adapter-identity", "tool-name"],
        outputs: &["tool-class", "block-reason"],
        subscribes: &[maelstrom_core::data_service::DataTopic::Governance],
        publishes: &[],
    }],
    calls: &[],
};

use core::fmt;
use serde::{Deserialize, Serialize};

/// Fixed offline-only review tools admitted without a live-client exception.
pub const OFFLINE_ADAPTER_TOOLS: &[&str] = &["companion", "moonlight", "wizdiff"];

/// Read-only process-memory observation tools admitted only under an explicit exception scope.
pub const PROCESS_OBSERVATION_TOOLS: &[&str] = &["wiztype"];

/// Client-internal hook/injection tools blocked by default under the UI-only boundary.
pub const CLIENT_INTERNAL_TOOLS: &[&str] = &["deimos", "wizwalker", "wizsdk"];

/// Refusal message for process-memory observation tools when disabled.
pub const REASON_PROCESS_OBSERVATION_DISABLED: &str =
    "Wizard101 UI-only mode: process-memory observation is not enabled. It requires separate evidence and a scope decision; use screen observation meanwhile.";

/// Refusal message for client-internal hook/injection tools.
pub const REASON_CLIENT_INTERNAL_BLOCKED: &str =
    "Wizard101 UI-only mode: client hooks, injection and memory modification are not enabled. Use visible screens and ordinary game controls.";

/// Refusal message for any unreviewed or unknown tool identifier.
pub const REASON_UNREVIEWED_TOOL_BLOCKED: &str =
    "Wizard101 UI-only mode: unreviewed legacy executables cannot run. Use a native screen-based routine or keep this source for offline review.";

/// Classification assigned to a fixed Wizard101 adapter tool identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AdapterToolClass {
    /// Offline file/capture decoders (`companion`, `moonlight`, `wizdiff`).
    OfflineOnly,
    /// Read-only process-memory observer (`wiztype`), gated by explicit exception scope.
    ProcessObservation,
    /// Client-internal hook/injection launchers (`deimos`, `wizwalker`, `wizsdk`).
    ClientInternal,
    /// Any unrecognized or unreviewed identifier; always fails closed.
    Unreviewed,
}

/// Error returned when [`W101InteractionPolicy::require_tool_execution`] refuses an adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InteractionPolicyError {
    /// Classification that triggered the refusal.
    pub class: AdapterToolClass,
    /// Canonical user-facing refusal reason matching `tools/w101_interaction_policy.py`.
    pub reason: &'static str,
}

impl fmt::Display for InteractionPolicyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.reason)
    }
}

#[cfg(feature = "std")]
impl std::error::Error for InteractionPolicyError {}

/// Immutable Wizard101 adapter admission policy (defaults fail-closed: UI-only, zero memory reads).
///
/// Deliberately not `Deserialize`: only trusted code may enable process observation, so no
/// manifest or settings file can be read straight into a permissive policy.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct W101InteractionPolicy {
    process_observation_allowed: bool,
}

impl W101InteractionPolicy {
    /// Constructs the default UI-only policy (`process_observation_allowed = false`).
    pub const fn ui_only() -> Self {
        Self {
            process_observation_allowed: false,
        }
    }

    /// Constructs a policy with an explicit process-observation authorization bit.
    pub const fn with_process_observation_allowed(allowed: bool) -> Self {
        Self {
            process_observation_allowed: allowed,
        }
    }

    /// Returns whether read-only process observation (`wiztype`) is enabled in this policy.
    pub const fn is_process_observation_allowed(&self) -> bool {
        self.process_observation_allowed
    }

    /// Classifies a fixed tool identifier (`Moonlight` here decodes saved files only).
    pub fn classify_tool(tool: &str) -> AdapterToolClass {
        if OFFLINE_ADAPTER_TOOLS.contains(&tool) {
            AdapterToolClass::OfflineOnly
        } else if PROCESS_OBSERVATION_TOOLS.contains(&tool) {
            AdapterToolClass::ProcessObservation
        } else if CLIENT_INTERNAL_TOOLS.contains(&tool) {
            AdapterToolClass::ClientInternal
        } else {
            AdapterToolClass::Unreviewed
        }
    }

    /// Returns `None` when `tool` is permitted under this policy, or `Some(reason)` explaining
    /// why execution is refused (`tools/w101_interaction_policy.py::execution_block_reason` parity).
    pub fn execution_block_reason(&self, tool: &str) -> Option<&'static str> {
        match Self::classify_tool(tool) {
            AdapterToolClass::OfflineOnly => None,
            AdapterToolClass::ProcessObservation => {
                if self.process_observation_allowed {
                    None
                } else {
                    Some(REASON_PROCESS_OBSERVATION_DISABLED)
                }
            }
            AdapterToolClass::ClientInternal => Some(REASON_CLIENT_INTERNAL_BLOCKED),
            AdapterToolClass::Unreviewed => Some(REASON_UNREVIEWED_TOOL_BLOCKED),
        }
    }

    /// Enforces adapter admission, returning `Ok(())` only for permitted tools and failing closed
    /// with [`InteractionPolicyError`] otherwise (`require_tool_execution` parity).
    pub fn require_tool_execution(&self, tool: &str) -> Result<(), InteractionPolicyError> {
        match self.execution_block_reason(tool) {
            None => Ok(()),
            Some(reason) => Err(InteractionPolicyError {
                class: Self::classify_tool(tool),
                reason,
            }),
        }
    }
}

/// Contract of `w101.adapter.admission-policy`: why a tool may not run, or `None` when it may.
pub struct AdmitAdapter;

impl maelstrom_core::data_service::Capability for AdmitAdapter {
    const ID: &'static str = "w101.adapter.admission-policy";
    type Request<'a> = &'a str;
    type Response = Option<&'static str>;
}

impl maelstrom_core::data_service::CapabilityProvider<AdmitAdapter> for W101InteractionPolicy {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;
    fn invoke(&self, tool: &str) -> Option<&'static str> {
        self.execution_block_reason(tool)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::marker::PhantomData;
    use serde::de::DeserializeOwned;

    /// The inherent method wins only when `T` can be deserialized; otherwise the trait answers.
    struct Probe<T>(PhantomData<T>);

    trait Unreadable {
        fn readable_from_data(&self) -> bool {
            false
        }
    }

    impl<T> Unreadable for Probe<T> {}

    impl<T: DeserializeOwned> Probe<T> {
        fn readable_from_data(&self) -> bool {
            true
        }
    }

    #[test]
    fn policy_cannot_be_enabled_from_data() {
        // The enum is the control: it is `Deserialize`, so the probe can say yes.
        assert!(Probe::<AdapterToolClass>(PhantomData).readable_from_data());
        assert!(!Probe::<W101InteractionPolicy>(PhantomData).readable_from_data());
    }

    #[test]
    fn ui_only_default_blocks_memory_observation_and_client_internals_while_allowing_offline() {
        let policy = W101InteractionPolicy::ui_only();
        assert!(!policy.is_process_observation_allowed());
        assert_eq!(policy, W101InteractionPolicy::default());

        let wiztype_reason = policy.execution_block_reason("wiztype").unwrap();
        assert!(wiztype_reason.contains("process-memory observation is not enabled"));

        for client_tool in ["deimos", "wizwalker", "wizsdk"] {
            let reason = policy.execution_block_reason(client_tool).unwrap();
            assert!(
                reason.contains("hooks"),
                "unexpected reason for {client_tool}: {reason}"
            );
        }

        for offline_tool in ["companion", "moonlight", "wizdiff"] {
            assert_eq!(policy.execution_block_reason(offline_tool), None);
            assert!(policy.require_tool_execution(offline_tool).is_ok());
        }
    }

    #[test]
    fn process_observation_exception_admits_only_wiztype_and_keeps_hooks_and_unknown_blocked() {
        let policy = W101InteractionPolicy::with_process_observation_allowed(true);
        assert!(policy.is_process_observation_allowed());

        assert_eq!(policy.execution_block_reason("wiztype"), None);
        assert!(policy.require_tool_execution("wiztype").is_ok());

        // Client internals and unreviewed tools remain blocked even under the observation exception.
        let deimos = policy.require_tool_execution("deimos").unwrap_err();
        assert_eq!(deimos.class, AdapterToolClass::ClientInternal);
        assert!(deimos.reason.contains("hooks"));

        for unknown in ["unknown-tool", "native", "dance", "WIZTYPE", ""] {
            let err = policy.require_tool_execution(unknown).unwrap_err();
            assert_eq!(err.class, AdapterToolClass::Unreviewed);
            assert!(err.reason.contains("unreviewed"));
        }
    }
}
