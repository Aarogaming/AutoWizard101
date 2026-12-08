#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `engine_profiler`: Read-only 7-family Engine Auto-Profiler, 3-tier `PrimingTier`
//! degradation ladder, and passive-first `MenuGraphSpec` transition plotter
//! (`PROP-ENGINE-AUTOPROFILER-01`).
//!
//! # Safety & Authority Invariants
//! - **Read-Only Directory/Config Inspection:** Classifies engine families and imports user
//!   keybinds purely from caller-provided file lists and `.ini`/`.cfg`/`options.txt` text.
//! - **Passive-First Under `Observe`:** [`TransitionPlotter::next_safe_probe`] unconditionally
//!   returns `None` when `permission == OnboardPermissionMode::Observe`. Active probing requires
//!   explicit `Calibrate` or `Play` permission and emits only reversible navigation/escape tokens.
//! - **Candidate-Only Self-Priming:** Learned screen transitions stage as SHA-256
//!   [`CandidatePatchSet`] overlays (`Pending` review), never silently rewriting `Verified` packs.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::data_service::{CallSpec, Capability, CapabilityProvider, DataTopic, ModuleRegistry};
use crate::external_prior::{
    ExternalPrior, PriorKind, PriorProvenance, PriorSourceKind, TrustLevel,
};
use crate::native_lexicon::{
    GameLexiconPack, NativeLabel, ProcessAdapterMode, ProcessAdapterSpec, SkeletonPreset,
    SurfaceAdapterSpec,
};
use crate::onboard_packet::OnboardPermissionMode;
use crate::ui_transaction::{MenuEdgeSpec, MenuGraphSpec, MenuNodeSpec};
use crate::virtual_patch::{sha256_hex, CandidateHunkSpec, CandidatePatchSet, PatchProvenance};

/// Module registry entry stacked into [`crate::module_registries::STACK`].
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "core.onboard.engine-autoprofiler",
        inputs: &["install-entries", "config-texts"],
        outputs: &["engine-profile-report", "starter-lexicon"],
        subscribes: &[DataTopic::Knowledge, DataTopic::Governance],
        publishes: &[DataTopic::Knowledge],
    }],
    calls: &["core.lexicon.shadow-ecs", "core.epistemic.external-priors"],
};

/// 7 recognized engine families for automated priming.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineFamily {
    /// Unity with Mono runtime (`UnityPlayer.dll` without `GameAssembly.dll`).
    UnityMono,
    /// Unity with IL2CPP (`UnityPlayer.dll` + `GameAssembly.dll`).
    UnityIl2Cpp,
    /// Unreal Engine (`*.pak` + `Saved/Config`).
    UnrealPak,
    /// Godot Engine (`*.pck`).
    GodotPck,
    /// Gamebryo / KingsIsle WAD archive (`*.wad` / `WizardGraphicalClient.exe`).
    GamebryoWad,
    /// Minecraft Bedrock / UWP (`AppxManifest.xml` + `Minecraft.Windows.exe`).
    BedrockUwp,
    /// Generic Win32 / browser / unknown target.
    GenericWin32Web,
}

/// 3-tier onboarding degradation ladder (`Tier1FullPrimed -> Tier2SurfacePrimed -> Tier3ZeroPrimed`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrimingTier {
    /// Engine adapter + memory/save bindings + extracted assets/keybinds.
    Tier1FullPrimed = 1,
    /// Engine family / user keybinds / asset templates extracted, zero memory reads.
    Tier2SurfacePrimed = 2,
    /// Zero prior data; Universal Surface stack (passive mimicry + VLM SoM fallback).
    Tier3ZeroPrimed = 3,
}

/// Output of [`EngineFamilyProfiler::profile_from_entries`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EngineProfileReport {
    /// Workspace identifier.
    pub workspace_id: String,
    /// Detected engine family.
    pub engine_family: EngineFamily,
    /// Selected degradation tier.
    pub priming_tier: PrimingTier,
    /// Extracted normalized keybind pairs (`binding_name -> key_token`).
    pub extracted_keybinds: BTreeMap<String, String>,
    /// Unverified `ExternalPrior` priors seeded from detected engine/config.
    pub seeded_priors: Vec<ExternalPrior>,
    /// Validated starter [`GameLexiconPack`] ready for `ShadowEcsWorld::from_pack`.
    pub starter_lexicon: GameLexiconPack,
}

/// Read-only automated engine-family classifier & keybind profiler.
pub struct EngineFamilyProfiler;

impl EngineFamilyProfiler {
    /// Classifies `entries` (relative file names in install/user dirs) into an [`EngineFamily`].
    #[must_use]
    pub fn classify_engine(entries: &[&str]) -> EngineFamily {
        let mut has_unity_player = false;
        let mut has_game_assembly = false;
        let mut has_pak = false;
        let mut has_pck = false;
        let mut has_wad = false;
        let mut has_bedrock_exe = false;
        let mut has_appx = false;

        for entry in entries {
            let lower = entry.to_ascii_lowercase();
            if lower.ends_with("unityplayer.dll") {
                has_unity_player = true;
            } else if lower.ends_with("gameassembly.dll") {
                has_game_assembly = true;
            } else if lower.ends_with(".pak") {
                has_pak = true;
            } else if lower.ends_with(".pck") {
                has_pck = true;
            } else if lower.ends_with(".wad") || lower.ends_with("wizardgraphicalclient.exe") {
                has_wad = true;
            } else if lower.ends_with("minecraft.windows.exe") {
                has_bedrock_exe = true;
            } else if lower.ends_with("appxmanifest.xml") {
                has_appx = true;
            }
        }

        if has_bedrock_exe && has_appx {
            EngineFamily::BedrockUwp
        } else if has_unity_player && has_game_assembly {
            EngineFamily::UnityIl2Cpp
        } else if has_unity_player {
            EngineFamily::UnityMono
        } else if has_pak {
            EngineFamily::UnrealPak
        } else if has_pck {
            EngineFamily::GodotPck
        } else if has_wad {
            EngineFamily::GamebryoWad
        } else {
            EngineFamily::GenericWin32Web
        }
    }

    /// Parses common `.ini`, `.cfg`, and `options.txt` keybind lines into `binding -> key_token`.
    #[must_use]
    pub fn extract_keybinds(config_texts: &[(&str, &str)]) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        for (_name, body) in config_texts {
            for raw_line in body.lines() {
                let line = raw_line.trim();
                if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                    continue;
                }
                if let Some((k, v)) = line.split_once(':') {
                    if let Some(action) = k.strip_prefix("key_key.") {
                        let clean_val = v.strip_prefix("key.keyboard.").unwrap_or(v).trim();
                        if !action.is_empty() && !clean_val.is_empty() {
                            out.insert(action.to_string(), clean_val.to_ascii_uppercase());
                        }
                    }
                } else if let Some((k, v)) = line.split_once('=') {
                    let key = k.trim();
                    let val = v.trim();
                    if !key.is_empty()
                        && !val.is_empty()
                        && matches!(
                            key.to_ascii_lowercase().as_str(),
                            "moveforward"
                                | "movebackward"
                                | "interact"
                                | "jump"
                                | "openinventory"
                                | "pause"
                        )
                    {
                        out.insert(key.to_string(), val.to_ascii_uppercase());
                    }
                }
            }
        }
        out
    }

    /// Builds an [`EngineProfileReport`] and starter [`GameLexiconPack`] without touching disk or live windows.
    pub fn profile_from_entries(
        workspace_id: &str,
        entries: &[&str],
        config_texts: &[(&str, &str)],
        has_memory_bindings: bool,
        build_sha256: &str,
    ) -> Result<EngineProfileReport, String> {
        let engine_family = Self::classify_engine(entries);
        let extracted_keybinds = Self::extract_keybinds(config_texts);

        let priming_tier = if has_memory_bindings {
            PrimingTier::Tier1FullPrimed
        } else if engine_family != EngineFamily::GenericWin32Web || !extracted_keybinds.is_empty() {
            PrimingTier::Tier2SurfacePrimed
        } else {
            PrimingTier::Tier3ZeroPrimed
        };

        let presets = match engine_family {
            EngineFamily::GenericWin32Web => {
                vec![SkeletonPreset::VitalHud, SkeletonPreset::Reflex2dArena]
            }
            _ => vec![
                SkeletonPreset::VitalHud,
                SkeletonPreset::Spatial3dZone,
                SkeletonPreset::ModalSlotInventory,
            ],
        };

        let process_mode = match priming_tier {
            PrimingTier::Tier1FullPrimed => ProcessAdapterMode::MemoryAndUiTree,
            PrimingTier::Tier2SurfacePrimed | PrimingTier::Tier3ZeroPrimed => {
                ProcessAdapterMode::Unsupported
            }
        };

        let starter_lexicon = GameLexiconPack {
            schema_version: 1,
            workspace_id: workspace_id.to_string(),
            pack_revision: "auto-profile-v1".into(),
            game_build_fingerprint: "auto".into(),
            presets,
            maelstrom_surface: SurfaceAdapterSpec::default(),
            marionette_process: ProcessAdapterSpec {
                mode: process_mode,
                backend_mounts: Vec::new(),
            },
            archetypes: BTreeMap::new(),
            verb_bindings: BTreeMap::new(),
        };
        starter_lexicon.validate()?;

        let mut seeded_priors = Vec::new();
        if !extracted_keybinds.is_empty() {
            seeded_priors.push(ExternalPrior {
                id: 1,
                trust: TrustLevel::ExternalPrior,
                provenance: PriorProvenance {
                    source_id: 0x454E_4701,
                    source_uri: format!("profiler://{workspace_id}/{engine_family:?}"),
                    source_kind: PriorSourceKind::EngineProfiler,
                    app_version_sha256: build_sha256.to_string(),
                    confirmations: 0,
                    contradictions: 0,
                    ingested_at_ms: 0,
                },
                kind: PriorKind::ProceduralStrategy {
                    when_phase: "active_exploration".into(),
                    condition_tag: NativeLabel::parse("obs.ui.prompt_text")?,
                    prefer_action: "interact_target".into(),
                    expected_postcondition: "screen_delta_observed".into(),
                    timeout_ms: 2_500,
                },
            });
        }

        Ok(EngineProfileReport {
            workspace_id: workspace_id.to_string(),
            engine_family,
            priming_tier,
            extracted_keybinds,
            seeded_priors,
            starter_lexicon,
        })
    }
}

/// Reversible probe keys allowed *only* under explicit `Play` permission during Tier-3 self-priming.
const SAFE_REVERSIBLE_PROBE_KEYS: &[&str] = &["W", "A", "S", "D", "Escape", "Tab"];

/// Closed-loop `MenuGraphSpec` transition plotter (`Makes -> Makes Up -> Plots -> Responds -> Consumes`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransitionPlotter {
    /// Workspace identifier.
    pub workspace_id: String,
    nodes: BTreeSet<String>,
    edges: Vec<MenuEdgeSpec>,
}

impl TransitionPlotter {
    /// Creates an empty [`TransitionPlotter`] for `workspace_id`.
    #[must_use]
    pub fn new(workspace_id: impl Into<String>) -> Self {
        Self {
            workspace_id: workspace_id.into(),
            nodes: BTreeSet::new(),
            edges: Vec::new(),
        }
    }

    /// Passive & active transition recording: adds `(from_screen --[trigger_intent]--> to_screen)`.
    /// Works identically in `Observe` (human play) and `Play`.
    pub fn record_observed_transition(
        &mut self,
        from_screen: &str,
        trigger_intent: &str,
        to_screen: &str,
    ) -> bool {
        if from_screen.trim().is_empty()
            || trigger_intent.trim().is_empty()
            || to_screen.trim().is_empty()
        {
            return false;
        }
        self.nodes.insert(from_screen.to_string());
        self.nodes.insert(to_screen.to_string());
        let dup = self.edges.iter().any(|e| {
            e.from_node == from_screen
                && e.to_node == to_screen
                && e.trigger_intent == trigger_intent
        });
        if dup {
            return false;
        }
        self.edges.push(MenuEdgeSpec {
            from_node: from_screen.to_string(),
            to_node: to_screen.to_string(),
            trigger_intent: trigger_intent.to_string(),
            cost_units: 1,
            max_retries: 2,
        });
        true
    }

    /// Returns the next reversible probe key in a mode that actuates (`Calibrate`, whose job
    /// probing is, or `Play`); unconditionally returns `None` in `Observe` (zero OS input).
    #[must_use]
    pub fn next_safe_probe(
        &self,
        permission: OnboardPermissionMode,
        already_probed: &[String],
    ) -> Option<&'static str> {
        if !permission.actuates() {
            return None;
        }
        SAFE_REVERSIBLE_PROBE_KEYS
            .iter()
            .copied()
            .find(|k| !already_probed.iter().any(|p| p == k))
    }

    /// Compiles learned edges into a [`MenuGraphSpec`].
    #[must_use]
    pub fn to_menu_graph(&self) -> MenuGraphSpec {
        MenuGraphSpec {
            nodes: self
                .nodes
                .iter()
                .enumerate()
                .map(|(idx, id)| MenuNodeSpec {
                    node_id: id.clone(),
                    expected_modal_flag: idx as u32,
                    exit_intent: Some("Escape".into()),
                })
                .collect(),
            edges: self.edges.clone(),
        }
    }

    /// Stages the learned [`MenuGraphSpec`] as a SHA-256 [`CandidatePatchSet`] overlay
    /// (`ReviewDisposition::Pending`) rather than mutating `Verified` packs on disk.
    pub fn stage_candidate_overlay(&self) -> Result<CandidatePatchSet, String> {
        let graph = self.to_menu_graph();
        let json = serde_json::to_string_pretty(&graph)
            .map_err(|e| format!("serialize menu graph: {e}"))?;
        let trace_sha = sha256_hex(json.as_bytes());
        CandidatePatchSet::build(
            PatchProvenance {
                generator_id: "engine_profiler:v1".into(),
                source_trace_digest: trace_sha,
                target_workspace_slug: self.workspace_id.clone(),
            },
            vec![CandidateHunkSpec {
                file_path: format!("games/{}/candidate-menu-graph.json", self.workspace_id),
                base_digest: None,
                search_block: String::new(),
                replace_block: json,
                rationale: "TransitionPlotter learned MenuGraphSpec overlay".into(),
            }],
        )
        .map_err(|e| format!("stage candidate overlay: {e:?}"))
    }
}

/// Request envelope for [`ProfileEngineWorkspace`].
pub struct EngineProfileRequest<'a> {
    /// Workspace slug.
    pub workspace_id: &'a str,
    /// Relative filenames discovered in install/user folders.
    pub entries: &'a [&'a str],
    /// `(filename, contents)` config files (`.ini`, `.cfg`, `options.txt`).
    pub config_texts: &'a [(&'a str, &'a str)],
    /// Whether `memory-bindings.json` is present.
    pub has_memory_bindings: bool,
    /// 64-hex build SHA-256.
    pub build_sha256: &'a str,
}

/// Typed `MasterRegistry` capability for automated engine-family profiling.
pub struct ProfileEngineWorkspace;

impl Capability for ProfileEngineWorkspace {
    const ID: &'static str = "core.onboard.engine-autoprofiler";
    type Request<'a> = EngineProfileRequest<'a>;
    type Response = Result<EngineProfileReport, String>;
}

/// Stateless [`CapabilityProvider`] for [`ProfileEngineWorkspace`].
#[derive(Debug, Default, Clone, Copy)]
pub struct WorkspaceEngineProfiler;

impl CapabilityProvider<ProfileEngineWorkspace> for WorkspaceEngineProfiler {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;

    fn invoke(&self, req: EngineProfileRequest<'_>) -> Result<EngineProfileReport, String> {
        EngineFamilyProfiler::profile_from_entries(
            req.workspace_id,
            req.entries,
            req.config_texts,
            req.has_memory_bindings,
            req.build_sha256,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "12fe6958c6b4b993856bdadca1a631263666d57c561d373c748360e43c92b960";

    #[test]
    fn test_seven_engine_families_and_three_tier_degradation() {
        assert_eq!(
            EngineFamilyProfiler::classify_engine(&["UnityPlayer.dll", "GameAssembly.dll"]),
            EngineFamily::UnityIl2Cpp
        );
        assert_eq!(
            EngineFamilyProfiler::classify_engine(&["UnityPlayer.dll", "Managed/Assembly.dll"]),
            EngineFamily::UnityMono
        );
        assert_eq!(
            EngineFamilyProfiler::classify_engine(&["Content/Paks/pakchunk0.pak"]),
            EngineFamily::UnrealPak
        );
        assert_eq!(
            EngineFamilyProfiler::classify_engine(&["game.pck"]),
            EngineFamily::GodotPck
        );
        assert_eq!(
            EngineFamilyProfiler::classify_engine(&["Data/Root.wad"]),
            EngineFamily::GamebryoWad
        );
        assert_eq!(
            EngineFamilyProfiler::classify_engine(&["AppxManifest.xml", "Minecraft.Windows.exe"]),
            EngineFamily::BedrockUwp
        );
        assert_eq!(
            EngineFamilyProfiler::classify_engine(&["index.html", "app.exe"]),
            EngineFamily::GenericWin32Web
        );

        let t1 =
            EngineFamilyProfiler::profile_from_entries("w101", &["Data/Root.wad"], &[], true, SHA)
                .unwrap();
        assert_eq!(t1.priming_tier, PrimingTier::Tier1FullPrimed);

        let t2 = EngineFamilyProfiler::profile_from_entries(
            "mc",
            &["options.txt"],
            &[("options.txt", "key_key.jump:key.keyboard.space\n")],
            false,
            SHA,
        )
        .unwrap();
        assert_eq!(t2.priming_tier, PrimingTier::Tier2SurfacePrimed);
        assert_eq!(t2.extracted_keybinds.get("jump").unwrap(), "SPACE");

        let t3 = EngineFamilyProfiler::profile_from_entries(
            "unknown",
            &["mystery.exe"],
            &[],
            false,
            SHA,
        )
        .unwrap();
        assert_eq!(t3.priming_tier, PrimingTier::Tier3ZeroPrimed);
    }

    #[test]
    fn test_transition_plotter_blocks_probes_under_observe_and_stages_candidate_patch() {
        let mut plotter = TransitionPlotter::new("unknown_game");
        // Zero OS probes permitted under Observe!
        assert_eq!(
            plotter.next_safe_probe(OnboardPermissionMode::Observe, &[]),
            None
        );
        // Reversible probes allowed under Play.
        assert_eq!(
            plotter.next_safe_probe(OnboardPermissionMode::Play, &[]),
            Some("W")
        );
        assert_eq!(
            plotter.next_safe_probe(OnboardPermissionMode::Calibrate, &[]),
            Some("W")
        );

        assert!(plotter.record_observed_transition("hud", "Escape", "pause_menu"));
        assert!(!plotter.record_observed_transition("hud", "Escape", "pause_menu"));
        let patch = plotter.stage_candidate_overlay().expect("stage patch");
        assert_eq!(patch.hunks.len(), 1);
        assert!(patch.hunks[0]
            .file_path
            .ends_with("candidate-menu-graph.json"));
    }
}
