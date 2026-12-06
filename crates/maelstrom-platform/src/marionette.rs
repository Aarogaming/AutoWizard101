//! Marionette: the per-game verb contract for attaching to a game process that is not in the
//! foreground, and the check that every verb has a Rust provider for every supported game.
//!
//! Marionette here is a facade over capabilities the data service already registers (identity
//! probe, background window capture, OCR, UI controls, memory read, build diff, autofill, input
//! lease). It adds no second host, lease or recorder. Each verb has a permission tier: `Observe`
//! is zero-input (capture, read, decode), `Play` needs the single input owner's lease and a scoped,
//! authorized run. A verb with no provider for a game is listed as a gap, never silently skipped.
//!
//! Boundaries (`AGENTS.md`, `docs/W101_CLIENT_SIDE_EXCEPTION_20261110.md`): no packet work, no
//! server contact, no game-file writes; reads and hooks are client-side and owner-scoped.

use maelstrom_core::data_service::{CallSpec, MasterRegistry, ModuleRegistry};
use serde_json::{json, Value};

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.marionette.matrix",
        inputs: &["command-line"],
        outputs: &["verb-coverage"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

/// Whether a verb needs the input lease.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tier {
    /// Zero OS input: capture, read, decode.
    Observe,
    /// Bounded actuation under the single input owner.
    Play,
}

/// How one game covers one verb.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Coverage {
    /// Served by this registered capability.
    By(&'static str),
    /// Not applicable to this game, for the stated reason.
    NotApplicable(&'static str),
    /// Applicable but no Rust provider exists yet; a to-do, not a decision.
    Gap(&'static str),
}

/// One verb and how each supported game covers it.
pub struct Verb {
    /// Verb name.
    pub name: &'static str,
    /// Permission tier.
    pub tier: Tier,
    /// Wizard101 coverage.
    pub w101: Coverage,
    /// Minecraft coverage.
    pub minecraft: Coverage,
}

use Coverage::{By, Gap, NotApplicable};

/// The verb matrix. Generic verbs are served by the same capability for both games: the
/// per-game part is pack data (identity rule, HUD calibration, menu graph), not code.
pub const VERBS: &[Verb] = &[
    Verb {
        name: "attach",
        tier: Tier::Observe,
        w101: By("platform.onboard.attach"),
        minecraft: By("platform.onboard.attach"),
    },
    Verb {
        name: "identity-probe",
        tier: Tier::Observe,
        w101: By("platform.client.identity-probe"),
        minecraft: By("platform.client.identity-probe"),
    },
    Verb {
        name: "build-drift",
        tier: Tier::Observe,
        w101: By("platform.client.build-drift"),
        minecraft: Gap("build drift reads W101 WAD metadata; Bedrock has no equivalent reader"),
    },
    Verb {
        name: "window-capture",
        tier: Tier::Observe,
        w101: By("platform.capture.wgc"),
        minecraft: By("platform.capture.wgc"),
    },
    Verb {
        name: "ocr",
        tier: Tier::Observe,
        w101: By("platform.vision.ocr"),
        minecraft: By("platform.vision.ocr"),
    },
    Verb {
        name: "ui-controls",
        tier: Tier::Observe,
        w101: Gap("desktop_uia has no registered capability"),
        minecraft: Gap("desktop_uia has no registered capability"),
    },
    Verb {
        name: "menu-resolve",
        tier: Tier::Observe,
        w101: By("platform.vision.control-resolve"),
        minecraft: By("platform.vision.control-resolve"),
    },
    Verb {
        name: "menu-transcribe",
        tier: Tier::Observe,
        w101: By("platform.vision.menu-transcribe"),
        minecraft: By("platform.vision.menu-transcribe"),
    },
    Verb {
        name: "hud-sensors",
        tier: Tier::Observe,
        w101: By("platform.sensors.manifest-evaluate"),
        minecraft: By("platform.sensors.manifest-evaluate"),
    },
    Verb {
        name: "frame-state",
        tier: Tier::Observe,
        w101: By("core.state.sensor-adapter"),
        minecraft: By("core.state.sensor-adapter"),
    },
    Verb {
        name: "menu-graph",
        tier: Tier::Observe,
        w101: By("core.ui.modal-transaction"),
        minecraft: By("core.ui.modal-transaction"),
    },
    Verb {
        name: "memory-read",
        tier: Tier::Observe,
        w101: By("platform.client.read-memory"),
        minecraft: NotApplicable(
            "Minecraft is read through HUD and save files, not process memory",
        ),
    },
    Verb {
        name: "world-facts",
        tier: Tier::Observe,
        w101: By("w101.memory.struct-decoders"),
        minecraft: Gap(
            "save decoders (options, stats, advancements, level.dat) live only in xtask",
        ),
    },
    Verb {
        name: "post-patch-realign",
        tier: Tier::Observe,
        w101: By("platform.patch.build-diff"),
        minecraft: NotApplicable(
            "no memory layout to realign; the pack pins a build fingerprint instead",
        ),
    },
    Verb {
        name: "autofill",
        tier: Tier::Observe,
        w101: By("core.autofill.from-demonstration"),
        minecraft: By("core.autofill.from-demonstration"),
    },
    Verb {
        name: "input-lease",
        tier: Tier::Play,
        w101: By("platform.input.os-lease"),
        minecraft: By("platform.input.os-lease"),
    },
];

/// Runs `--marionette-matrix`, or returns `None` when it is not asked for.
pub fn run(args: &[String], registry: &MasterRegistry) -> Option<Result<Value, String>> {
    args.iter()
        .any(|a| a == "--marionette-matrix")
        .then(|| Ok(report(registry)))
}

fn cell(registry: &MasterRegistry, c: Coverage) -> Value {
    match c {
        By(id) => {
            json!({ "status": if registry.resolve(id).is_some() { "provided" } else { "unregistered" }, "capability": id })
        }
        NotApplicable(why) => json!({ "status": "not-applicable", "why": why }),
        Gap(why) => json!({ "status": "gap", "why": why }),
    }
}

fn report(registry: &MasterRegistry) -> Value {
    let rows: Vec<Value> = VERBS
        .iter()
        .map(|v| {
            json!({
                "verb": v.name,
                "tier": if v.tier == Tier::Observe { "observe" } else { "play" },
                "w101": cell(registry, v.w101),
                "minecraft": cell(registry, v.minecraft),
            })
        })
        .collect();
    let count = |game: fn(&Verb) -> Coverage, want: &str| {
        VERBS
            .iter()
            .filter(|v| match (game(v), want) {
                (Gap(_), "gap") | (NotApplicable(_), "na") => true,
                (By(id), "unregistered") => registry.resolve(id).is_none(),
                _ => false,
            })
            .count()
    };
    json!({
        "verbs": rows,
        "gaps": { "w101": count(|v| v.w101, "gap"), "minecraft": count(|v| v.minecraft, "gap") },
        "unregistered": { "w101": count(|v| v.w101, "unregistered"), "minecraft": count(|v| v.minecraft, "unregistered") },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server() -> crate::data_server::MaelstromDataServer {
        crate::data_server::MaelstromDataServer::default()
    }

    #[test]
    fn every_named_capability_is_registered() {
        let server = server();
        let r = server.categorized.modules();
        let missing: Vec<_> = VERBS
            .iter()
            .flat_map(|v| [v.w101, v.minecraft])
            .filter_map(|c| match c {
                // w101.* providers sit behind the `w101-builtin` feature.
                By(id)
                    if r.resolve(id).is_none()
                        && (cfg!(feature = "w101-builtin") || !id.starts_with("w101.")) =>
                {
                    Some(id)
                }
                _ => None,
            })
            .collect();
        assert!(
            missing.is_empty(),
            "verbs name capabilities nobody provides: {missing:?}"
        );
    }

    #[test]
    fn the_gap_list_only_shrinks() {
        // Update this list when a gap closes; adding a gap here needs a reason in the matrix.
        let gaps: Vec<_> = VERBS
            .iter()
            .flat_map(|v| [("w101", v.name, v.w101), ("minecraft", v.name, v.minecraft)])
            .filter(|(_, _, c)| matches!(c, Gap(_)))
            .map(|(g, n, _)| format!("{g}/{n}"))
            .collect();
        assert_eq!(
            gaps,
            [
                "minecraft/build-drift",
                "w101/ui-controls",
                "minecraft/ui-controls",
                "minecraft/world-facts"
            ]
        );
    }

    #[test]
    fn play_verbs_are_only_the_lease() {
        let play: Vec<_> = VERBS
            .iter()
            .filter(|v| v.tier == Tier::Play)
            .map(|v| v.name)
            .collect();
        assert_eq!(play, ["input-lease"]);
    }
}
