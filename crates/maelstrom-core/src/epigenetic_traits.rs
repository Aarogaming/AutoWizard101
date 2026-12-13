//! `epigenetic_traits`: Darwinian Epigenetic Trait Fitness & Pruning, `SemanticSymbolTransducer`
//! grammar-constrained schema compiler, and `< 5 µs` `HdcEmbeddingReflexCache` short-circuit
//! (`PROP-EPIGENETIC-TRAITS-01`).
//!
//! # Key Mechanisms
//! 1. **Epigenetic Fitness & Detent Fallback:** Every synthesized `.si` / `.mpck` [`TraitArtifact`]
//!    declares `detent_required` (`0..=3`), provenance hashes (`model_hash`, `adapter_lineage`,
//!    `prompt_schema_version`), and empirical postcondition survival metrics. When anti-cheat
//!    clamps `max_allowed_detent = 0`, [`TraitArtifact::is_compatible_with_detent`] cleanly skips
//!    higher-detent traits in favor of `0: OffSurfaceOnly` pixel traits without crashing.
//! 2. **Grammar-Constrained Symbol Transducer:** [`SemanticSymbolTransducer`] maps compact `u32`
//!    token IDs `<->` canonical workspace identifiers (`"mc:creeper"`, `"w101:feint"`) and compiles
//!    strict JSON enum schemas so local structured decoders cannot hallucinate unbound labels.
//! 3. **HDC Reflex Short-Circuit:** [`HdcEmbeddingReflexCache`] memoizes solved System-2 episodes
//!    under `128-bit` perceptual hypervector projections, returning verified `u32` action symbols
//!    in microseconds whenever Hamming distance `<= max_hamming_bits`.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

use crate::data_service::{CallSpec, ModuleRegistry};
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

/// Module registry entry stacked into `maelstrom_core::module_registries::STACK`.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "core.traits.epigenetic",
        inputs: &["trait-artifacts", "detent-ceiling", "hdc-projection"],
        outputs: &["surviving-traits", "constrained-json-schema", "reflex-hit"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

/// Versioned `.si` / `.mpck` epigenetic skill artifact with empirical survival fitness.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraitArtifact {
    /// Stable trait identifier (e.g., `"trait.w101.feint_stack_v2"`).
    pub artifact_id: String,
    /// Minimum instrumentation detent required (`0 = OffSurfaceOnly ..= 3 = DeepInterop`).
    pub detent_required: u8,
    /// Verified postcondition successes observed across episodes.
    pub postcondition_hits: u64,
    /// Total invocations attempted.
    pub invocations: u64,
    /// Count of immediate human overrides / takeovers triggered during this trait.
    pub human_overrides: u64,
    /// SHA-256 digest of the model or compiler that synthesized the trait.
    pub model_hash: String,
    /// Adapter manifest revision lineage.
    pub adapter_lineage: String,
    /// Prompt / transducer schema version.
    pub prompt_schema_version: u32,
}

impl TraitArtifact {
    /// Computes human-override-penalized empirical survival fitness in `[0.0, 1.0]`.
    #[must_use]
    pub fn fitness_score(&self) -> f32 {
        let denom = self
            .invocations
            .saturating_add(self.human_overrides.saturating_mul(2));
        if denom == 0 {
            return 0.5;
        }
        (self.postcondition_hits as f32 / denom as f32).clamp(0.0, 1.0)
    }

    /// Returns `true` when this trait can execute legally under `active_max_detent`.
    #[must_use]
    pub const fn is_compatible_with_detent(&self, active_max_detent: u8) -> bool {
        self.detent_required <= active_max_detent
    }
}

/// Prunes traits that have accumulated at least `min_invocations` trials yet fall below
/// `min_fitness`, returning `(surviving_traits, archived_ids)`.
#[must_use]
pub fn prune_low_fitness_traits(
    traits: &[TraitArtifact],
    min_invocations: u64,
    min_fitness: f32,
) -> (Vec<TraitArtifact>, Vec<String>) {
    let mut survivors = Vec::with_capacity(traits.len());
    let mut evicted = Vec::new();
    for t in traits {
        if t.invocations >= min_invocations && t.fitness_score() < min_fitness {
            evicted.push(t.artifact_id.clone());
        } else {
            survivors.push(t.clone());
        }
    }
    (survivors, evicted)
}

/// Bidirectional transducer mapping compact `u32` symbol IDs to canonical native lexicon strings
/// and compiling strict JSON-Schema enum constraints for grammar-locked inference.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SemanticSymbolTransducer {
    id_to_label: BTreeMap<u32, String>,
    label_to_id: BTreeMap<String, u32>,
}

impl SemanticSymbolTransducer {
    /// Registers a canonical `(symbol_id, native_label)` pair, rejecting conflicting collisions.
    pub fn register_symbol(&mut self, symbol_id: u32, native_label: &str) -> Result<(), String> {
        let clean = native_label.trim();
        if clean.is_empty() {
            return Err(String::from("native_label cannot be empty"));
        }
        if let Some(existing) = self.id_to_label.get(&symbol_id) {
            if existing != clean {
                return Err(alloc::format!(
                    "symbol_id {symbol_id} already bound to '{existing}'"
                ));
            }
            return Ok(());
        }
        self.id_to_label.insert(symbol_id, String::from(clean));
        self.label_to_id.insert(String::from(clean), symbol_id);
        Ok(())
    }

    /// Resolves `symbol_id` to its canonical native label.
    #[must_use]
    pub fn decode_id(&self, symbol_id: u32) -> Option<&str> {
        self.id_to_label.get(&symbol_id).map(String::as_str)
    }

    /// Resolves `native_label` to its compact `u32` symbol ID.
    #[must_use]
    pub fn encode_label(&self, native_label: &str) -> Option<u32> {
        self.label_to_id.get(native_label.trim()).copied()
    }

    /// Compiles a deterministic JSON Schema restricting `action_label` exclusively to registered
    /// labels in `allowed_ids` (used for GBNF / `response_format` grammar-constrained decoding).
    #[must_use]
    pub fn compile_constrained_action_enum_schema(&self, allowed_ids: &[u32]) -> String {
        let mut quoted = Vec::new();
        for id in allowed_ids {
            if let Some(lbl) = self.decode_id(*id) {
                let escaped = lbl.replace('\\', "\\\\").replace('"', "\\\"");
                quoted.push(alloc::format!("\"{escaped}\""));
            }
        }
        alloc::format!(
            "{{\"type\":\"object\",\"additionalProperties\":false,\"required\":[\"action_label\"],\"properties\":{{\"action_label\":{{\"type\":\"string\",\"enum\":[{}]}}}}}}",
            quoted.join(",")
        )
    }
}

/// Entry inside [`HdcEmbeddingReflexCache`] memoizing a verified System-2 action under a `128-bit`
/// perceptual hypervector projection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HdcReflexEntry {
    /// `128-bit` folded perceptual hypervector signature.
    pub hv_signature: [u64; 2],
    /// Verified `u32` action symbol returned on a cache hit.
    pub action_symbol_id: u32,
    /// Empirical confidence in permille (`0..=1000`).
    pub confidence_permille: u16,
}

/// Zero-heap-lookup `< 5 µs` perceptual hypervector reflex cache (`PROP-EPIGENETIC-TRAITS-01`)
/// short-circuiting repeated System-2 invocations.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HdcEmbeddingReflexCache {
    entries: Vec<HdcReflexEntry>,
}

impl HdcEmbeddingReflexCache {
    /// Inserts or updates a verified `(hv_signature, action_symbol_id)` reflex mapping.
    pub fn upsert(
        &mut self,
        hv_signature: [u64; 2],
        action_symbol_id: u32,
        confidence_permille: u16,
    ) {
        for e in &mut self.entries {
            if e.hv_signature == hv_signature {
                e.action_symbol_id = action_symbol_id;
                e.confidence_permille = confidence_permille.min(1000);
                return;
            }
        }
        self.entries.push(HdcReflexEntry {
            hv_signature,
            action_symbol_id,
            confidence_permille: confidence_permille.min(1000),
        });
    }

    /// Queries the reflex cache in `O(N)` POPCNT operations without heap allocation, returning the
    /// nearest verified `action_symbol_id` when Hamming distance `<= max_hamming_bits` and
    /// `confidence_permille >= min_confidence_permille`.
    ///
    /// /// hot_path
    #[must_use]
    pub fn lookup_short_circuit(
        &self,
        query_hv: [u64; 2],
        max_hamming_bits: u32,
        min_confidence_permille: u16,
    ) -> Option<(u32, u32)> {
        let mut best: Option<(u32, u32)> = None;
        for e in &self.entries {
            if e.confidence_permille < min_confidence_permille {
                continue;
            }
            let dist = (e.hv_signature[0] ^ query_hv[0]).count_ones()
                + (e.hv_signature[1] ^ query_hv[1]).count_ones();
            if dist <= max_hamming_bits {
                match best {
                    None => best = Some((e.action_symbol_id, dist)),
                    Some((_, best_d)) if dist < best_d => best = Some((e.action_symbol_id, dist)),
                    _ => {}
                }
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epigenetic_pruning_detent_fallback_grammar_schema_and_hdc_short_circuit_hold() {
        let high_pixel_trait = TraitArtifact {
            artifact_id: "trait.pixel.strafe".into(),
            detent_required: 0,
            postcondition_hits: 18,
            invocations: 20,
            human_overrides: 0,
            model_hash: "sha256:aaa".into(),
            adapter_lineage: "mc@0.2.0".into(),
            prompt_schema_version: 1,
        };
        let failing_mem_trait = TraitArtifact {
            artifact_id: "trait.mem.unreliable".into(),
            detent_required: 2,
            postcondition_hits: 2,
            invocations: 12,
            human_overrides: 4,
            model_hash: "sha256:bbb".into(),
            adapter_lineage: "mc@0.2.0".into(),
            prompt_schema_version: 1,
        };

        // Detent clamp to 0 (EAC/BattlEye) keeps detent-0 pixel trait and blocks detent-2 trait.
        assert!(high_pixel_trait.is_compatible_with_detent(0));
        assert!(!failing_mem_trait.is_compatible_with_detent(0));

        // Darwinian pruning evicts the low-fitness override-heavy trait.
        let (survivors, evicted) =
            prune_low_fitness_traits(&[high_pixel_trait, failing_mem_trait], 10, 0.45);
        assert_eq!(survivors.len(), 1);
        assert_eq!(evicted, alloc::vec![String::from("trait.mem.unreliable")]);

        // Grammar-constrained JSON schema includes only registered allowed symbols.
        let mut xducer = SemanticSymbolTransducer::default();
        xducer.register_symbol(10, "mc:walk_forward").unwrap();
        xducer.register_symbol(20, "mc:jump").unwrap();
        let schema = xducer.compile_constrained_action_enum_schema(&[10, 20]);
        assert!(schema.contains("\"enum\":[\"mc:walk_forward\",\"mc:jump\"]"));
        assert_eq!(xducer.encode_label("mc:jump"), Some(20));

        // HDC reflex short-circuit matches within 3 flipped bits in O(1) POPCNT.
        let mut cache = HdcEmbeddingReflexCache::default();
        cache.upsert([0xFFFF_0000_FFFF_0000, 0x1234_5678_9ABC_DEF0], 20, 920);
        let noisy_query = [0xFFFF_0000_FFFF_0003, 0x1234_5678_9ABC_DEF0]; // 2 bits flipped
        assert_eq!(
            cache.lookup_short_circuit(noisy_query, 4, 850),
            Some((20, 2))
        );
        assert_eq!(cache.lookup_short_circuit([0, 0], 4, 850), None);
    }
}
