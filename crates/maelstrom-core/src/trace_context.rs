//! trace_context — opaque correlation IDs shared across C#/Rust/Python receipts.
//! IDs are not secrets, identity or authority; they only reconstruct a run chain.

use crate::data_service::{Capability, CapabilityProvider, ModuleRegistry};

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.trace.correlation-ids",
        inputs: &["operation-id"],
        outputs: &["trace-span-ids"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TraceId([u8; 16]);
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpanId([u8; 8]);

impl fmt::Display for TraceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}
impl fmt::Display for SpanId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(f, "{byte:02x}")?;
        }
        Ok(())
    }
}

pub fn is_trace_id(value: &str) -> bool {
    value.len() == 32
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
pub fn is_span_id(value: &str) -> bool {
    value.len() == 16
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceContext {
    pub trace_id: TraceId,
    pub span_id: SpanId,
    pub parent_span_id: Option<SpanId>,
    pub operation_id: String,
    pub source: String,
    pub started_ms: u64,
}

fn ids(started_ms: u64) -> (TraceId, SpanId) {
    let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
    let a =
        started_ms.wrapping_mul(0xBF58_476D_1CE4_E5B9) ^ sequence.wrapping_mul(0x9e3779b97f4a7c15);
    let b = a.rotate_left(29) ^ sequence;
    let mut trace = [0u8; 16];
    trace[..8].copy_from_slice(&a.to_le_bytes());
    trace[8..].copy_from_slice(&b.to_le_bytes());
    let mut span = [0u8; 8];
    span.copy_from_slice(&b.to_le_bytes());
    (TraceId(trace), SpanId(span))
}

impl TraceContext {
    pub fn root(operation_id: &str, source: &str, started_ms: u64) -> Result<Self, String> {
        if operation_id.trim().is_empty() || source.trim().is_empty() || started_ms == 0 {
            return Err("a trace root needs an operation, source and clock".into());
        }
        let (trace_id, span_id) = ids(started_ms);
        Ok(Self {
            trace_id,
            span_id,
            parent_span_id: None,
            operation_id: operation_id.to_string(),
            source: source.to_string(),
            started_ms,
        })
    }

    pub fn child(&self, source: &str, started_ms: u64) -> Result<Self, String> {
        if source.trim().is_empty() || started_ms == 0 {
            return Err("a child span needs a source and clock".into());
        }
        let (_, span_id) = ids(started_ms);
        Ok(Self {
            trace_id: self.trace_id,
            span_id,
            parent_span_id: Some(self.span_id),
            operation_id: self.operation_id.clone(),
            source: source.to_string(),
            started_ms,
        })
    }

    pub fn trace_hex(&self) -> String {
        self.trace_id.to_string()
    }
    pub fn span_hex(&self) -> String {
        self.span_id.to_string()
    }
}

/// Contract of `core.trace.correlation-ids`: mint a root context and one child span.
pub struct MintTrace;

/// Inputs for [`MintTrace`]. The clocks are supplied by the caller (no ambient time).
pub struct MintRequest<'a> {
    /// Operation the chain belongs to.
    pub operation_id: &'a str,
    /// Source of the root span.
    pub source: &'a str,
    /// Root start, in milliseconds; must be non-zero.
    pub started_ms: u64,
    /// Source of the child span.
    pub child_source: &'a str,
    /// Child start, in milliseconds; must be non-zero.
    pub child_started_ms: u64,
}

impl Capability for MintTrace {
    const ID: &'static str = "core.trace.correlation-ids";
    type Request<'a> = MintRequest<'a>;
    type Response = Result<(TraceContext, TraceContext), String>;
}

/// Answers [`MintTrace`]. IDs are opaque correlation values, never authority.
pub struct TraceMinter;

impl CapabilityProvider<MintTrace> for TraceMinter {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;
    fn invoke(&self, r: MintRequest<'_>) -> Result<(TraceContext, TraceContext), String> {
        let root = TraceContext::root(r.operation_id, r.source, r.started_ms)?;
        let child = root.child(r.child_source, r.child_started_ms)?;
        Ok((root, child))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_and_child_share_trace() {
        let root = TraceContext::root("job-1", "host", 1000).unwrap();
        assert!(is_trace_id(&root.trace_hex()));
        assert!(is_span_id(&root.span_hex()));
        assert!(root.parent_span_id.is_none());
        let child = root.child("platform", 1100).unwrap();
        assert_eq!(child.trace_id, root.trace_id);
        assert_eq!(child.parent_span_id, Some(root.span_id));
        assert_ne!(child.span_id, root.span_id);
        assert_eq!(child.operation_id, "job-1");
    }

    #[test]
    fn invalid_inputs_fail_closed() {
        assert!(TraceContext::root("", "host", 1).is_err());
        assert!(TraceContext::root("job", "host", 0).is_err());
        let root = TraceContext::root("job", "host", 1).unwrap();
        assert!(root.child("", 2).is_err());
        assert!(!is_span_id("UPPERCASEABCDEF12"));
    }
}
