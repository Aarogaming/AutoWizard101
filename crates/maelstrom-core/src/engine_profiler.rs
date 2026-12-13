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
                collection_mounts: Vec::new(),
            },
            archetypes: BTreeMap::new(),
            verb_bindings: BTreeMap::new(),
            deferred_mounts: BTreeMap::new(),
            knowledge_mounts: Vec::new(),
            activity_mounts: Vec::new(),
            policy_mounts: Vec::new(),
            condition_mounts: Vec::new(),
            rung_programs: Vec::new(),
            card_bindings: Default::default(),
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

/// Anti-cheat / integrity driver classification discovered during Stage-0 Cold-Disk Recon
/// (`PROP-AUTONOMOUS-COMMISSIONING-01`, `SQVS Gate A4`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AntiCheatClassification {
    /// No known kernel or client anti-cheat module detected in install or loaded module list.
    NoneDetected,
    /// User-mode client integrity check detected; defaults to `Detent 0` unless owner-exempted.
    ClientIntegrityCheck {
        /// Matched signature token.
        provider: String,
    },
    /// Kernel-level anti-cheat driver/launcher detected; hard-clamps `max_allowed_detent = 0`
    /// (`OffSurfaceOnly`) unconditionally prior to opening any process handle.
    KernelAntiCheat {
        /// Matched anti-cheat provider (`EasyAntiCheat`, `BattlEye`, `Vanguard`, `RICOCHET`, etc.).
        provider: String,
    },
}

/// Stage-0 anti-cheat pre-check result pairing [`AntiCheatClassification`] with the enforced
/// `max_allowed_detent` ceiling (`0` = `OffSurfaceOnly`, `2` = reviewed client-side read-only,
/// `3` = full client interop, allowed only when no anti-cheat is detected).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AntiCheatDetentVerdict {
    /// Detected anti-cheat tier.
    pub classification: AntiCheatClassification,
    /// Hard-clamped maximum Marionette detent (`0` whenever any anti-cheat signature is present).
    pub max_allowed_detent: u8,
}

/// Scans install file paths and/or loaded module names for known kernel and client anti-cheat
/// signatures, hard-clamping `max_allowed_detent = 0` (`OffSurfaceOnly`) before `OpenProcess`.
#[must_use]
pub fn detect_anticheat_and_clamp_detent(
    entries: &[&str],
    requested_detent: u8,
) -> AntiCheatDetentVerdict {
    const KERNEL_AC_SIGNATURES: &[(&str, &str)] = &[
        ("easyanticheat", "EasyAntiCheat"),
        ("eaclauncher", "EasyAntiCheat"),
        ("battleye", "BattlEye"),
        ("beservice", "BattlEye"),
        ("beclient", "BattlEye"),
        ("vgk.sys", "RiotVanguard"),
        ("vgc.exe", "RiotVanguard"),
        ("ricochet", "RICOCHET"),
        ("randgrid.sys", "Randgrid"),
        ("xigncode", "Xigncode3"),
        ("gameguard", "nProtectGameGuard"),
        ("npgg", "nProtectGameGuard"),
    ];
    const CLIENT_AC_SIGNATURES: &[(&str, &str)] = &[
        ("vac", "ValveAntiCheat"),
        ("punkbuster", "PunkBuster"),
        ("fairfight", "FairFight"),
    ];

    for raw in entries {
        let lower = raw.to_ascii_lowercase();
        for &(needle, provider) in KERNEL_AC_SIGNATURES {
            if lower.contains(needle) {
                return AntiCheatDetentVerdict {
                    classification: AntiCheatClassification::KernelAntiCheat {
                        provider: provider.to_string(),
                    },
                    max_allowed_detent: 0,
                };
            }
        }
        for &(needle, provider) in CLIENT_AC_SIGNATURES {
            if lower.contains(needle) {
                return AntiCheatDetentVerdict {
                    classification: AntiCheatClassification::ClientIntegrityCheck {
                        provider: provider.to_string(),
                    },
                    max_allowed_detent: 0,
                };
            }
        }
    }

    AntiCheatDetentVerdict {
        classification: AntiCheatClassification::NoneDetected,
        // Owner, 2026-12-09: "Marionette full permissions allowed for Minecraft, and any game
        // that doesn't have an active anti-cheat in place that would be triggered by it." With
        // no signature found the ceiling is the top detent (3, DeepInterop); servers and network
        // traffic stay out of scope at every detent (AGENTS.md runtime boundaries).
        max_allowed_detent: requested_detent.min(3),
    }
}

/// 5-stage autonomous commissioning state machine (`PROP-AUTONOMOUS-COMMISSIONING-01`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OnboardingStage {
    /// Stage 0: Read-only install/config scan, anti-cheat detent clamp, & static archive priming.
    ColdDiskRecon,
    /// Stage 1: HWND geometry, UIPI check, WGC fresh-frame lock, WASAPI floor, & cursor regime.
    EnvelopeHandshake,
    /// Stage 2: Read/adapt-first HUD scale, Auto-Font-Atlas glyph bootstrap, & hover menu probe.
    PassiveSurfaceDiscovery,
    /// Stage 3: Stepped gaze impulse + zero-motion HUD extraction + Box-Step keymap/slip ID.
    SomaticCalibration,
    /// Stages 4 & 5: Tethered visual-inertial breadcrumb SLAM & figure-8 steering calibration.
    SpatialSelfPlay {
        /// Safe tether radius around spawn in centimeters (`e.g. 1600 = 16.0 m`).
        tether_radius_cm: u32,
    },
    /// Workspace fully commissioned for standard `Play` / `CO-PILOT` execution.
    CommissionedReady,
}

/// Discovered camera and movement control topology from Stage-3 somatic impulses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ControlTopology {
    /// Pointer-locked FPS/TPS free-look (`Minecraft`, `Skyrim`).
    FirstOrThirdPersonGazeLock,
    /// Right-mouse-held camera orbit (`Wizard101`, `WoW`).
    RmbOrbit3D,
    /// Unlocked cursor click-to-move isometric/ARPG.
    IsometricClickToMove,
    /// `A`/`D` rotates camera yaw uniformly across sky and ground (`Wizard101` keyboard turn).
    TankTurnKeyboard,
    /// 2D side-scroller or top-down viewport (`Dodge`, *Tetris*).
    TwoDimensionalSideOrTop,
    /// Pure 2D desktop or menu cursor interface (`DesktopMetaSpace` / `DiegeticInterface`).
    PureCursorInterface,
}

/// Empirically measured somatic kinematics profile written upon Stage-3 graduation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SelfCalibratedKinematics {
    /// Identified camera/locomotion archetype.
    pub detected_topology: ControlTopology,
    /// Horizontal rotational gain in radians per mouse count (`> 0.0` for 3D cameras).
    pub rad_per_mouse_count_x: f64,
    /// Vertical rotational gain in radians per mouse count.
    pub rad_per_mouse_count_y: f64,
    /// Whether positive vertical mouse delta pitches the camera upward (`invert_y`).
    pub invert_y: bool,
    /// Observed camera settling lag in milliseconds.
    pub camera_smoothing_lag_ms: f64,
    /// Minimum key hold duration reliably sampled across frames (`ms`).
    pub min_reliable_tap_ms: u64,
    /// Post-release optical-flow slip ratio (`0.0` = instant stop, high on ice/boats).
    pub stopping_slip_ratio: f64,
}

/// Deterministic `OnboardingFSM` enforcing **Read/Adapt-First** and **Ask-Before-Moving**
/// (`Observe` cannot enter actuating `SomaticCalibration`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OnboardingFsm {
    /// Target workspace slug.
    pub workspace_slug: String,
    /// Current commissioning stage.
    pub stage: OnboardingStage,
    /// Enforced Marionette detent ceiling from Stage 0.
    pub max_allowed_detent: u8,
    /// Require explicit operator `Calibrate` approval before Stage-3 movement (`default = true`).
    pub ask_before_moving: bool,
    /// Populated once Stage 3 completes.
    pub calibrated_kinematics: Option<SelfCalibratedKinematics>,
}

impl OnboardingFsm {
    /// Creates a new `OnboardingFsm` starting at [`OnboardingStage::ColdDiskRecon`] with
    /// `ask_before_moving = true` and `max_allowed_detent = 0` until Stage 0 completes.
    #[must_use]
    pub fn new(workspace_slug: impl Into<String>) -> Self {
        Self {
            workspace_slug: workspace_slug.into(),
            stage: OnboardingStage::ColdDiskRecon,
            max_allowed_detent: 0,
            ask_before_moving: true,
            calibrated_kinematics: None,
        }
    }

    /// Completes Stage 0 (`ColdDiskRecon`), clamping `max_allowed_detent` against detected anti-cheat.
    pub fn complete_cold_disk_recon(
        &mut self,
        entries: &[&str],
        requested_detent: u8,
    ) -> AntiCheatDetentVerdict {
        let verdict = detect_anticheat_and_clamp_detent(entries, requested_detent);
        self.max_allowed_detent = verdict.max_allowed_detent;
        if self.stage == OnboardingStage::ColdDiskRecon {
            self.stage = OnboardingStage::EnvelopeHandshake;
        }
        verdict
    }

    /// Completes Stage 1 (`EnvelopeHandshake`) once WGC fresh-frame capture and window geometry pass.
    pub fn complete_envelope_handshake(
        &mut self,
        wgc_healthy: bool,
    ) -> Result<OnboardingStage, String> {
        if !wgc_healthy {
            return Err(String::from(
                "envelope handshake requires healthy WGC capture",
            ));
        }
        if self.stage == OnboardingStage::EnvelopeHandshake {
            self.stage = OnboardingStage::PassiveSurfaceDiscovery;
        }
        Ok(self.stage)
    }

    /// Transitions from Stage 2 (`PassiveSurfaceDiscovery`) into Stage 3 (`SomaticCalibration`),
    /// failing closed when `permission == Observe`, spawn is not yet active, or `threat_pressure_permille > 50`.
    pub fn try_enter_somatic_calibration(
        &mut self,
        permission: OnboardPermissionMode,
        embodied_spawn_confirmed: bool,
        operator_confirmed_move: bool,
        threat_pressure_permille: u16,
    ) -> Result<OnboardingStage, String> {
        if !permission.actuates() {
            return Err(String::from(
                "Observe mode cannot enter SomaticCalibration; grant Calibrate permission",
            ));
        }
        if !embodied_spawn_confirmed {
            return Err(String::from(
                "waiting for EmbodiedAvatar spawn before somatic impulses",
            ));
        }
        if self.ask_before_moving && !operator_confirmed_move {
            return Err(String::from(
                "ask_before_moving requires operator confirmation before Stage 3 impulses",
            ));
        }
        if threat_pressure_permille > 50 {
            return Err(format!(
                "threat_pressure_permille ({threat_pressure_permille}) > 50; deferring somatic self-test"
            ));
        }
        self.stage = OnboardingStage::SomaticCalibration;
        Ok(self.stage)
    }

    /// Commits calibrated Stage-3 kinematics and advances to tethered spatial self-play or ready.
    pub fn commit_somatic_kinematics(
        &mut self,
        kinematics: SelfCalibratedKinematics,
        tether_radius_cm: u32,
    ) -> OnboardingStage {
        self.calibrated_kinematics = Some(kinematics);
        self.stage = if tether_radius_cm > 0 {
            OnboardingStage::SpatialSelfPlay { tether_radius_cm }
        } else {
            OnboardingStage::CommissionedReady
        };
        self.stage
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

    #[test]
    fn test_anticheat_clamps_detent_zero_and_onboarding_fsm_enforces_ask_before_moving() {
        let eac = detect_anticheat_and_clamp_detent(
            &["Game.exe", "EasyAntiCheat/EasyAntiCheat_EOS_Setup.exe"],
            2,
        );
        assert_eq!(eac.max_allowed_detent, 0);
        assert!(matches!(
            eac.classification,
            AntiCheatClassification::KernelAntiCheat { .. }
        ));

        let clean = detect_anticheat_and_clamp_detent(&["Minecraft.Windows.exe"], 2);
        assert_eq!(clean.max_allowed_detent, 2);
        // Owner grant 2026-12-09: no anti-cheat allows full client interop (Detent 3), never
        // above it; any anti-cheat signature still forces 0 whatever is requested.
        let full = detect_anticheat_and_clamp_detent(&["Minecraft.Windows.exe"], 9);
        assert_eq!(full.max_allowed_detent, 3);
        let eac_full = detect_anticheat_and_clamp_detent(&["BEService.exe"], 3);
        assert_eq!(eac_full.max_allowed_detent, 0);

        let mut fsm = OnboardingFsm::new("mc");
        let _ = fsm.complete_cold_disk_recon(&["EasyAntiCheat.dll"], 2);
        assert_eq!(fsm.max_allowed_detent, 0);
        assert_eq!(fsm.stage, OnboardingStage::EnvelopeHandshake);

        fsm.complete_envelope_handshake(true).expect("handshake");
        assert_eq!(fsm.stage, OnboardingStage::PassiveSurfaceDiscovery);

        // Observe mode and unconfirmed ask_before_moving both fail closed.
        assert!(fsm
            .try_enter_somatic_calibration(OnboardPermissionMode::Observe, true, true, 0)
            .is_err());
        assert!(fsm
            .try_enter_somatic_calibration(OnboardPermissionMode::Calibrate, true, false, 0)
            .is_err());
        assert!(fsm
            .try_enter_somatic_calibration(OnboardPermissionMode::Calibrate, true, true, 120)
            .is_err());

        assert_eq!(
            fsm.try_enter_somatic_calibration(OnboardPermissionMode::Calibrate, true, true, 10)
                .expect("enter somatic"),
            OnboardingStage::SomaticCalibration
        );
    }
}
