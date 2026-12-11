#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `card_router`: turns the cards a pack's rung programs ask for into the pack's own input
//! functions. A program in [`crate::rung_library`] energizes a neutral coil
//! (`card.fishing.spend`); the pack's lexicon `card_bindings` says which `requires_functions`
//! or `skeleton_slots` entry of its manifest serves that coil (`CastOrCatch`), or records
//! why none does yet. So the library and this router name no game input, and a game's
//! controls live only in its pack.
//!
//! This is a proposer. [`PackCardRouter::scan`] returns routed cards; the host's input owner
//! (lease, focus, cancellation, cleanup) decides whether any of them is dispatched.
//!
//! Fails closed:
//! - a program coil without a binding entry is a construction error ([`check_bindings`]), as
//!   is a binding that no program energizes, so a pack's gaps are always written down;
//! - an `unbound` coil is reported with its reason and never routed;
//! - a card withheld for missing fill-in tags stays withheld.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::data_service::{CallSpec, DataTopic, ModuleRegistry};
use crate::rung_library::RungProgramUse;
use crate::skeleton_ladder::{CardRequest, SkeletonLadderProgram, WithheldCard, CARD_COIL_PREFIX};
use crate::tag_db::TagDatabase;

/// Module registry entry stacked into [`crate::module_registries::STACK`].
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "core.decide.card-router",
        inputs: &["skeleton-tags", "policy-tags", "card-bindings"],
        outputs: &["routed-cards"],
        subscribes: &[DataTopic::Governance],
        publishes: &[DataTopic::Governance],
    }],
    calls: &["core.decide.rung-library", "core.plc.skeleton-ladder"],
};

/// One `card_bindings` entry: exactly one of `function` or `unbound`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CardBindingSpec {
    /// Manifest `requires_functions` or `skeleton_slots` key that serves the coil.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub function: Option<String>,
    /// Why no function serves the coil yet (or why it needs no input).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unbound: Option<String>,
}

impl CardBindingSpec {
    /// Checks the exactly-one rule and non-empty values.
    pub fn validate(&self, coil: &str) -> Result<(), String> {
        if !coil.starts_with(CARD_COIL_PREFIX) {
            return Err(format!(
                "card_bindings key '{coil}' must start with '{CARD_COIL_PREFIX}'"
            ));
        }
        match (&self.function, &self.unbound) {
            (Some(f), None) if !f.trim().is_empty() => Ok(()),
            (None, Some(r)) if !r.trim().is_empty() => Ok(()),
            _ => Err(format!(
                "card_bindings '{coil}' needs exactly one non-empty 'function' or 'unbound'"
            )),
        }
    }
}

/// Every coil tag the built programs can energize.
pub fn program_coils(programs: &[SkeletonLadderProgram]) -> BTreeSet<String> {
    programs
        .iter()
        .flat_map(|p| p.card_coils.iter().map(|c| c.coil_tag.clone()))
        .collect()
}

/// Checks that `bindings` covers every coil of `programs` and names no other coil.
pub fn check_bindings(
    programs: &[SkeletonLadderProgram],
    bindings: &BTreeMap<String, CardBindingSpec>,
) -> Result<(), String> {
    let coils = program_coils(programs);
    let missing: Vec<&String> = coils
        .iter()
        .filter(|c| !bindings.contains_key(*c))
        .collect();
    if !missing.is_empty() {
        return Err(format!("card_bindings has no entry for {missing:?}"));
    }
    for (coil, spec) in bindings {
        spec.validate(coil)?;
        if !coils.contains(coil) {
            return Err(format!(
                "card_bindings '{coil}' is energized by none of the pack's rung programs"
            ));
        }
    }
    Ok(())
}

/// A card the ladder asked for, with the pack function that serves it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoutedCard {
    /// The ladder's request (card, coil, filled-in parameters).
    pub request: CardRequest,
    /// Manifest function the input owner would dispatch.
    pub function: String,
}

/// A card the ladder asked for that the pack leaves without a function.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnboundCard {
    /// The ladder's request.
    pub request: CardRequest,
    /// The pack's recorded reason.
    pub reason: String,
}

/// Outcome of one routed scan over every program.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RoutedScan {
    /// Cards with a function, in pack program order.
    pub routed: Vec<RoutedCard>,
    /// Cards the pack has no function for.
    pub unbound: Vec<UnboundCard>,
    /// Cards held back for missing fill-in tags.
    pub withheld: Vec<WithheldCard>,
}

/// A pack's rung programs plus its card bindings, scanned together.
#[derive(Debug, Clone)]
pub struct PackCardRouter {
    programs: Vec<SkeletonLadderProgram>,
    bindings: BTreeMap<String, CardBindingSpec>,
}

impl PackCardRouter {
    /// Builds every program `uses` names and checks `bindings` against them.
    pub fn new(
        uses: &[RungProgramUse],
        bindings: BTreeMap<String, CardBindingSpec>,
    ) -> Result<Self, String> {
        let programs = uses
            .iter()
            .map(RungProgramUse::build)
            .collect::<Result<Vec<_>, _>>()?;
        check_bindings(&programs, &bindings)?;
        Ok(Self { programs, bindings })
    }

    /// Scans every program over `tags` and routes each requested card.
    pub fn scan(&mut self, tags: &TagDatabase, delta_time_ms: f64) -> RoutedScan {
        let mut out = RoutedScan::default();
        for program in &mut self.programs {
            let report = program.scan(tags, delta_time_ms);
            out.withheld.extend(report.withheld);
            for request in report.requests {
                // check_bindings ran in `new`, so every coil has an entry; a missing one
                // would be a library change after construction and is reported unbound.
                match self.bindings.get(&request.coil_tag) {
                    Some(CardBindingSpec {
                        function: Some(f), ..
                    }) => out.routed.push(RoutedCard {
                        function: f.clone(),
                        request,
                    }),
                    Some(CardBindingSpec {
                        unbound: Some(r), ..
                    }) => out.unbound.push(UnboundCard {
                        reason: r.clone(),
                        request,
                    }),
                    _ => out.unbound.push(UnboundCard {
                        reason: String::from("no card_bindings entry"),
                        request,
                    }),
                }
            }
        }
        out
    }

    /// Coils the pack serves with a function, and the function for each.
    pub fn bound_functions(&self) -> BTreeMap<&str, &str> {
        self.bindings
            .iter()
            .filter_map(|(c, s)| s.function.as_deref().map(|f| (c.as_str(), f)))
            .collect()
    }
}
