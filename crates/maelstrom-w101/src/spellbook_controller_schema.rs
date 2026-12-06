//! Backwards-compatible re-export shim for [`maelstrom_core::folio`] (Stage 3 of `maelstrom-w101`
//! extraction — decouples `maelstrom-ide` completely from `maelstrom-w101`).

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "w101.folio.compat-reexport",
        inputs: &[],
        outputs: &["core-folio-types"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

pub use maelstrom_core::folio::*;
