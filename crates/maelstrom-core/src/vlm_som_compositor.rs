#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `vlm_som_compositor`: Cold-path 3-layer VLM Set-of-Mark (`[A#]`) BGRA compositor,
//! HardFlow action clamp, and replay-gated `rule_candidate` compiler (`PROP-VLM-SOM-COMPOSITOR-01`).
//!
//! # Architecture & Safety Invariants
//! - **Zero Hot-Path Cost:** Never invoked during normal `Tier0`–`Tier2` reflex loops. Runs
//!   strictly on `IntelligenceTier::Tier4SemanticSlm` escalation or diagnostic keyframe export.
//! - **3-Layer Spatial Enrichment:**
//!   1. `24px` solid top `HeaderRibbon` summarizing global `MacroPhase`, `SpaceTimeTopology`, and
//!      vital ratios.
//!   2. In-place Marionette `OverlayBadge`s stamped at `ScreenRect` or `WorldProjected` anchors
//!      (gracefully falling back to `HeaderRibbon` when unanchored).
//!   3. `[A1]..[An]` Set-of-Mark pills minted exclusively from vetted [`LegalAffordance`]s.
//! - **HardFlow Clamp & Candidate-Only Rule Compilation:** VLM output is parsed into
//!   [`VlmFallbackResponse`], clamped to `HoldSafe` if `"A#"` is unknown/hallucinated, and any
//!   returned `rule_candidate` is staged as a SHA-256 [`CandidatePatchSet`] (`Pending` review),
//!   never mutating `Verified` rules directly.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::data_service::{CallSpec, Capability, CapabilityProvider, DataTopic, ModuleRegistry};
use crate::external_prior::{
    ExternalPrior, PriorKind, PriorProvenance, PriorSourceKind, TrustLevel,
};
use crate::intelligence_ladder::IntelligenceTier;
use crate::native_lexicon::{
    AbstractIntent, AffordanceAction, LegalAffordance, NativeLabel, OverlayAnchor, PoolKind,
    ShadowEcsWorld,
};
use crate::virtual_patch::{sha256_hex, CandidateHunkSpec, CandidatePatchSet, PatchProvenance};

/// Module registry entry stacked into [`crate::module_registries::STACK`].
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "core.vlm.som-compositor",
        inputs: &["shadow-world", "bgra-frame", "vlm-response-json"],
        outputs: &["annotated-bgra", "clamped-intent", "candidate-patch-set"],
        subscribes: &[DataTopic::Context, DataTopic::Actions],
        publishes: &[DataTopic::Knowledge],
    }],
    calls: &["core.lexicon.shadow-ecs", "core.patch.virtual-stage"],
};

/// Height in pixels of the top Macro-State Header Ribbon.
pub const HEADER_RIBBON_HEIGHT_PX: usize = 24;

/// Maximum pixel width/height supported by [`VlmSomCompositor`] to bound allocation.
pub const MAX_COMPOSITOR_DIM_PX: usize = 4096;

/// Single overlay badge stamped onto the BGRA frame copy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverlayBadge {
    /// Target spatial anchor (`ScreenRect`, `WorldProjected`, or `HeaderRibbon` fallback).
    pub anchor: OverlayAnchor,
    /// Optional Set-of-Mark ID (`Some(2)` renders `[A2]`).
    pub mark_id: Option<u16>,
    /// Compact label (`"HP:75% | R1"` or `"[A2] Interact"`).
    pub label: String,
    /// RGB category tint (`[R, G, B]`).
    pub category_rgb: [u8; 3],
}

/// Output summary produced by [`VlmSomCompositor::render_frame_copy`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComposedSomFrameSummary {
    /// Frame width in pixels.
    pub width: usize,
    /// Frame height in pixels.
    pub height: usize,
    /// Rendered Header Ribbon text.
    pub header_ribbon_text: String,
    /// Count of in-place spatial badges stamped onto the frame.
    pub spatial_badge_count: usize,
    /// Count of unanchored badges routed to the Header Ribbon / fallback strip.
    pub ribbon_fallback_count: usize,
    /// Count of `[A#]` Set-of-Mark tags rendered.
    pub som_mark_count: usize,
    /// SHA-256 hex digest of the annotated BGRA buffer.
    pub annotated_bgra_sha256: String,
}

/// Symbolic fallback rule proposed by a VLM alongside an immediate `[A#]` choice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VlmRuleCandidate {
    /// Macro phase (`"active_combat_turn_based"`, `"active_exploration"`).
    pub when_phase: String,
    /// Frozen native lexicon condition tag (`"obs.vital.health_ratio"`, `"reality.entity.hostile"`).
    pub condition_tag: NativeLabel,
    /// Preferred abstract action tag (`"interact_target"`, `"execute_ability"`).
    pub prefer_action: String,
    /// Expected observable postcondition (`"prompt_cleared"`, `"target_hp_reduced"`).
    pub expected_postcondition: String,
}

/// Structured JSON response expected from a Tier-4 VLM escalation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VlmFallbackResponse {
    /// Selected Set-of-Mark ID (`"A2"` or `"2"`).
    pub action: String,
    /// Optional symbolic rule candidate for replay-gated downward compilation.
    #[serde(default)]
    pub rule_candidate: Option<VlmRuleCandidate>,
}

/// HardFlow adjudication + candidate-rule staging result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VlmAdjudicationResult {
    /// Clamped [`AbstractIntent`] (falls back to `HoldSafe` on invalid/hallucinated marks).
    pub intent: AbstractIntent,
    /// `true` when the raw VLM mark was rejected and clamped to `HoldSafe`.
    pub clamped_to_safe_hold: bool,
    /// Optional `Candidate`-status [`ExternalPrior`] extracted from `rule_candidate`.
    pub candidate_prior: Option<ExternalPrior>,
    /// Optional SHA-256 [`CandidatePatchSet`] staging the rule candidate for replay verification.
    pub staged_patch: Option<CandidatePatchSet>,
}

/// Minimal 5x7 uppercase/ASCII glyph rows (`7` rows × `5` bits, MSB = left pixel).
fn glyph_5x7(ch: u8) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        b'A' => [
            0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        b'B' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110,
        ],
        b'C' => [
            0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110,
        ],
        b'D' => [
            0b11100, 0b10010, 0b10001, 0b10001, 0b10001, 0b10010, 0b11100,
        ],
        b'E' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111,
        ],
        b'F' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        b'G' => [
            0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110,
        ],
        b'H' => [
            0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        b'I' => [
            0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        b'J' => [
            0b00111, 0b00010, 0b00010, 0b00010, 0b10010, 0b10010, 0b01100,
        ],
        b'K' => [
            0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001,
        ],
        b'L' => [
            0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111,
        ],
        b'M' => [
            0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001,
        ],
        b'N' => [
            0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001,
        ],
        b'O' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        b'P' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        b'Q' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101,
        ],
        b'R' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001,
        ],
        b'S' => [
            0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        b'T' => [
            0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        b'U' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        b'V' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100,
        ],
        b'W' => [
            0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001,
        ],
        b'X' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001,
        ],
        b'Y' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        b'Z' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111,
        ],
        b'0' => [
            0b01110, 0b10011, 0b10101, 0b10101, 0b11001, 0b10001, 0b01110,
        ],
        b'1' => [
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        b'2' => [
            0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111,
        ],
        b'3' => [
            0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        b'4' => [
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ],
        b'5' => [
            0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110,
        ],
        b'6' => [
            0b01110, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        b'7' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ],
        b'8' => [
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ],
        b'9' => [
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110,
        ],
        b':' => [
            0b00000, 0b00100, 0b00100, 0b00000, 0b00100, 0b00100, 0b00000,
        ],
        b'|' => [
            0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        b'[' => [
            0b01110, 0b01000, 0b01000, 0b01000, 0b01000, 0b01000, 0b01110,
        ],
        b']' => [
            0b01110, 0b00010, 0b00010, 0b00010, 0b00010, 0b00010, 0b01110,
        ],
        b'.' => [
            0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b01100, 0b01100,
        ],
        b'%' => [
            0b11001, 0b11010, 0b00010, 0b00100, 0b01000, 0b01011, 0b10011,
        ],
        b' ' => [0b00000; 7],
        _ => [
            0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000,
        ],
    }
}

fn fill_rect_bgra(
    buf: &mut [u8],
    width: usize,
    height: usize,
    rx: i32,
    ry: i32,
    rw: i32,
    rh: i32,
    rgb: [u8; 3],
) {
    let x0 = rx.max(0) as usize;
    let y0 = ry.max(0) as usize;
    let x1 = (rx.saturating_add(rw)).max(0).min(width as i32) as usize;
    let y1 = (ry.saturating_add(rh)).max(0).min(height as i32) as usize;
    for y in y0..y1 {
        for x in x0..x1 {
            let idx = (y * width + x) * 4;
            if idx + 3 < buf.len() {
                buf[idx] = rgb[2];
                buf[idx + 1] = rgb[1];
                buf[idx + 2] = rgb[0];
                buf[idx + 3] = 255;
            }
        }
    }
}

fn draw_text_bgra(
    buf: &mut [u8],
    width: usize,
    height: usize,
    ox: i32,
    oy: i32,
    text: &str,
    rgb: [u8; 3],
) {
    let mut cx = ox;
    for &b in text.as_bytes() {
        let rows = glyph_5x7(b);
        for (ry, row) in rows.iter().enumerate() {
            for rx in 0..5i32 {
                if (row & (1 << (4 - rx))) != 0 {
                    let px = cx + rx;
                    let py = oy + ry as i32;
                    if px >= 0 && py >= 0 && (px as usize) < width && (py as usize) < height {
                        let idx = (py as usize * width + px as usize) * 4;
                        if idx + 3 < buf.len() {
                            buf[idx] = rgb[2];
                            buf[idx + 1] = rgb[1];
                            buf[idx + 2] = rgb[0];
                            buf[idx + 3] = 255;
                        }
                    }
                }
            }
        }
        cx += 6;
    }
}

/// Pure-Rust 3-layer VLM Set-of-Mark (`[A#]`) BGRA compositor.
#[derive(Debug, Default, Clone, Copy)]
pub struct VlmSomCompositor;

impl VlmSomCompositor {
    /// Builds the compact Macro-State Header Ribbon string from Domains 1, 2, and 4.
    #[must_use]
    pub fn format_header_ribbon(world: &ShadowEcsWorld) -> String {
        let hp = world
            .economy
            .pools
            .get(&PoolKind::Health)
            .map_or(0, |p| (p.ratio * 100.0) as u32);
        let sec = world
            .economy
            .pools
            .get(&PoolKind::Secondary)
            .map_or(0, |p| (p.ratio * 100.0) as u32);
        let obj = world
            .economy
            .objectives
            .iter()
            .find(|o| !o.completed)
            .map_or("NONE", |o| o.objective_id.as_str());
        format!(
            "PHASE:{} | HP:{}% | SEC:{}% | OBJ:{}",
            world.macro_phase.ribbon_name(),
            hp,
            sec,
            obj
        )
    }

    /// Renders the 3-layer Set-of-Mark & Marionette badge overlay onto a cloned BGRA frame.
    ///
    /// Fails closed if `tier < IntelligenceTier::Tier4SemanticSlm` unless `diagnostic_override`
    /// is set, preventing accidental 60 FPS hot-path rendering.
    pub fn render_frame_copy(
        &self,
        tier: IntelligenceTier,
        diagnostic_override: bool,
        src_bgra: &[u8],
        width: usize,
        height: usize,
        world: &ShadowEcsWorld,
        affordances: &[LegalAffordance],
    ) -> Result<(Vec<u8>, ComposedSomFrameSummary), String> {
        if tier < IntelligenceTier::Tier4SemanticSlm && !diagnostic_override {
            return Err(format!(
                "VLM SoM compositor refused on hot-path tier {tier:?} (requires Tier4SemanticSlm or diagnostic_override)"
            ));
        }
        if width == 0
            || height < HEADER_RIBBON_HEIGHT_PX
            || width > MAX_COMPOSITOR_DIM_PX
            || height > MAX_COMPOSITOR_DIM_PX
        {
            return Err(format!("invalid frame dimensions {width}x{height}"));
        }
        let expected_bytes = width
            .checked_mul(height)
            .and_then(|px| px.checked_mul(4))
            .ok_or_else(|| "frame byte size overflow".to_string())?;
        if src_bgra.len() != expected_bytes {
            return Err(format!(
                "bgra byte length {} != expected {expected_bytes}",
                src_bgra.len()
            ));
        }

        let mut out = src_bgra.to_vec();
        // Layer 1: 24px Top Header Ribbon.
        let header = Self::format_header_ribbon(world);
        fill_rect_bgra(
            &mut out,
            width,
            height,
            0,
            0,
            width as i32,
            HEADER_RIBBON_HEIGHT_PX as i32,
            [11, 14, 20],
        );
        draw_text_bgra(&mut out, width, height, 6, 8, &header, [0, 229, 255]);

        // Layer 2 & 3: In-place Marionette badges + `[A#]` Set-of-Mark pills.
        let mut spatial_badge_count = 0usize;
        let mut ribbon_fallback_count = 0usize;
        let mut som_mark_count = 0usize;
        let mut fallback_y = (HEADER_RIBBON_HEIGHT_PX + 4) as i32;

        for aff in affordances {
            let pill = format!("[A{}] {}", aff.mark_id, aff.category_tag);
            let pill_w = (pill.len() as i32 * 6 + 8).min(width as i32);
            let rgb = if aff.category_tag.contains("Ability") {
                [231, 76, 60]
            } else if aff.category_tag.contains("HoldSafe") {
                [127, 140, 141]
            } else {
                [0, 168, 255]
            };
            let (px, py) = match aff.overlay_anchor {
                OverlayAnchor::ScreenRect { x, y, .. } => {
                    spatial_badge_count += 1;
                    (x, y.max(HEADER_RIBBON_HEIGHT_PX as i32))
                }
                OverlayAnchor::WorldProjected { screen_x, screen_y } => {
                    spatial_badge_count += 1;
                    (screen_x, screen_y.max(HEADER_RIBBON_HEIGHT_PX as i32))
                }
                OverlayAnchor::HeaderRibbon => {
                    ribbon_fallback_count += 1;
                    let y = fallback_y;
                    fallback_y += 14;
                    ((width as i32 - pill_w - 4).max(0), y)
                }
            };
            fill_rect_bgra(&mut out, width, height, px, py, pill_w, 12, [18, 23, 33]);
            draw_text_bgra(&mut out, width, height, px + 4, py + 2, &pill, rgb);
            som_mark_count += 1;
        }

        let digest = sha256_hex(&out);
        Ok((
            out,
            ComposedSomFrameSummary {
                width,
                height,
                header_ribbon_text: header,
                spatial_badge_count,
                ribbon_fallback_count,
                som_mark_count,
                annotated_bgra_sha256: digest,
            },
        ))
    }

    /// Parses a VLM fallback JSON response, HardFlow-clamps the chosen `[A#]` mark against
    /// `affordances`, and stages any `rule_candidate` strictly as `Candidate` (`Pending` review).
    pub fn adjudicate_vlm_response(
        &self,
        response_json: &str,
        workspace_id: &str,
        build_sha256: &str,
        affordances: &[LegalAffordance],
    ) -> Result<VlmAdjudicationResult, String> {
        let parsed: VlmFallbackResponse = serde_json::from_str(response_json)
            .map_err(|e| format!("invalid VLM fallback JSON: {e}"))?;
        let raw_num = parsed
            .action
            .trim()
            .trim_start_matches('[')
            .trim_end_matches(']')
            .trim_start_matches(['A', 'a'])
            .parse::<u16>()
            .ok();

        let matched_aff =
            raw_num.and_then(|id| affordances.iter().find(|a| a.mark_id == id).cloned());
        let (intent, clamped_to_safe_hold) = match matched_aff {
            Some(aff) => (
                AbstractIntent {
                    mark_id: aff.mark_id,
                    action: aff.action,
                    rationale: format!("vlm-som-selected-A{}", aff.mark_id),
                },
                false,
            ),
            None => (
                AbstractIntent {
                    mark_id: 0,
                    action: AffordanceAction::HoldSafe,
                    rationale: format!("hardflow-clamped-unknown-mark:'{}'", parsed.action.trim()),
                },
                true,
            ),
        };

        let (candidate_prior, staged_patch) = if let Some(rule) = parsed.rule_candidate {
            let prior = ExternalPrior {
                id: 1,
                trust: TrustLevel::ExternalPrior,
                provenance: PriorProvenance {
                    source_id: 0x564C_4D01,
                    source_uri: format!("vlm://som/{workspace_id}"),
                    source_kind: PriorSourceKind::VideoTranscript,
                    app_version_sha256: build_sha256.to_string(),
                    confirmations: 0,
                    contradictions: 0,
                    ingested_at_ms: 0,
                },
                kind: PriorKind::ProceduralStrategy {
                    when_phase: rule.when_phase,
                    condition_tag: rule.condition_tag,
                    prefer_action: rule.prefer_action,
                    expected_postcondition: rule.expected_postcondition,
                    timeout_ms: 5_000,
                },
            };
            prior.validate()?;
            let proposed_json = serde_json::to_string_pretty(&prior)
                .map_err(|e| format!("serialize prior: {e}"))?;
            let patch = CandidatePatchSet::build(
                PatchProvenance {
                    generator_id: "vlm_som_compositor:v1".into(),
                    source_trace_digest: sha256_hex(response_json.as_bytes()),
                    target_workspace_slug: workspace_id.into(),
                },
                vec![CandidateHunkSpec {
                    file_path: format!("games/{workspace_id}/candidate-rules.json"),
                    base_digest: None,
                    search_block: String::new(),
                    replace_block: proposed_json,
                    rationale: "VLM SoM fallback rule_candidate staged as Candidate".into(),
                }],
            )
            .map_err(|e| format!("stage candidate patch: {e:?}"))?;
            (Some(prior), Some(patch))
        } else {
            (None, None)
        };

        Ok(VlmAdjudicationResult {
            intent,
            clamped_to_safe_hold,
            candidate_prior,
            staged_patch,
        })
    }
}

/// Request envelope for [`ComposeVlmSomPreview`].
pub struct VlmSomComposeRequest<'a> {
    /// Frame width in pixels.
    pub width: usize,
    /// Frame height in pixels.
    pub height: usize,
    /// Source BGRA bytes.
    pub src_bgra: &'a [u8],
    /// Normalized 5-domain Shadow-ECS world.
    pub world: &'a ShadowEcsWorld,
    /// Vetted Domain 5 legal affordances.
    pub affordances: &'a [LegalAffordance],
}

/// Typed `MasterRegistry` capability for cold-path VLM SoM diagnostic composition.
pub struct ComposeVlmSomPreview;

impl Capability for ComposeVlmSomPreview {
    const ID: &'static str = "core.vlm.som-compositor";
    type Request<'a> = VlmSomComposeRequest<'a>;
    type Response = Result<ComposedSomFrameSummary, String>;
}

/// Stateless [`CapabilityProvider`] for [`ComposeVlmSomPreview`].
#[derive(Debug, Default, Clone, Copy)]
pub struct DiagnosticSomProvider;

impl CapabilityProvider<ComposeVlmSomPreview> for DiagnosticSomProvider {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;

    fn invoke(&self, req: VlmSomComposeRequest<'_>) -> Result<ComposedSomFrameSummary, String> {
        let (_, summary) = VlmSomCompositor.render_frame_copy(
            IntelligenceTier::Tier4SemanticSlm,
            false,
            req.src_bgra,
            req.width,
            req.height,
            req.world,
            req.affordances,
        )?;
        Ok(summary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_lexicon::{
        GameLexiconPack, MacroPhase, PoolKind, ResourcePool, SpaceModel, SpaceTimeTopology,
        TimeModel,
    };

    #[test]
    fn test_vlm_compositor_blocks_hot_path_and_renders_three_layers_and_hardflow_clamps() {
        let pack = GameLexiconPack::from_json(
            r#"{
              "schema_version": 1,
              "workspace_id": "w101",
              "pack_revision": "w101-v1.0.0",
              "game_build_fingerprint": "12fe6958c6b4b993856bdadca1a631263666d57c561d373c748360e43c92b960",
              "presets": ["vital_hud", "spatial_3d_zone"],
              "maelstrom_surface": { "ui_mounts": [], "action_mounts": [] },
              "marionette_process": { "mode": "unsupported", "backend_mounts": [] },
              "archetypes": {},
              "verb_bindings": {}
            }"#,
        )
        .unwrap();
        let mut world = ShadowEcsWorld::from_pack(&pack).unwrap();
        world.macro_phase = MacroPhase::ActiveExploration;
        world.topology = SpaceTimeTopology {
            space: SpaceModel::FreeRoam3D,
            time: TimeModel::RealTime,
        };
        world.economy.pools.insert(
            PoolKind::Health,
            ResourcePool {
                kind: PoolKind::Health,
                current: 42.0,
                max: 100.0,
                ratio: 0.42,
                reserved_floor: 0.0,
            },
        );
        let mut aff = world.synthesize_affordances();
        aff.insert(
            0,
            LegalAffordance {
                mark_id: 1,
                action: AffordanceAction::InteractTarget,
                target_entity: None,
                target_path: "/ui/prompts/interact".into(),
                cost_pool: None,
                cost_amount: 0.0,
                binding_ref: Some("Interact".into()),
                overlay_anchor: OverlayAnchor::ScreenRect {
                    x: 40,
                    y: 48,
                    w: 80,
                    h: 24,
                },
                category_tag: "Interact".into(),
            },
        );

        let bgra = vec![0u8; 320 * 120 * 4];
        let err = VlmSomCompositor
            .render_frame_copy(
                IntelligenceTier::Tier0Deterministic,
                false,
                &bgra,
                320,
                120,
                &world,
                &aff,
            )
            .unwrap_err();
        assert!(err.contains("refused on hot-path"));

        let (_img, summary) = VlmSomCompositor
            .render_frame_copy(
                IntelligenceTier::Tier4SemanticSlm,
                false,
                &bgra,
                320,
                120,
                &world,
                &aff,
            )
            .expect("render");
        assert!(summary.header_ribbon_text.contains("HP:42%"));
        assert_eq!(summary.spatial_badge_count, 1);
        assert_eq!(summary.ribbon_fallback_count, 1);
        assert_eq!(summary.som_mark_count, 2);

        // Hallucinated "A99" must clamp to HoldSafe; valid "A1" + rule_candidate stages CandidatePatchSet.
        let sha = "12fe6958c6b4b993856bdadca1a631263666d57c561d373c748360e43c92b960";
        let clamped = VlmSomCompositor
            .adjudicate_vlm_response(r#"{"action":"A99"}"#, "w101", sha, &aff)
            .unwrap();
        assert!(clamped.clamped_to_safe_hold);
        assert!(matches!(clamped.intent.action, AffordanceAction::HoldSafe));

        let valid = VlmSomCompositor
            .adjudicate_vlm_response(
                r#"{
                  "action": "A1",
                  "rule_candidate": {
                    "when_phase": "active_exploration",
                    "condition_tag": "obs.ui.prompt_text",
                    "prefer_action": "interact_target",
                    "expected_postcondition": "prompt_cleared"
                  }
                }"#,
                "w101",
                sha,
                &aff,
            )
            .unwrap();
        assert!(!valid.clamped_to_safe_hold);
        assert_eq!(valid.intent.mark_id, 1);
        assert!(valid.staged_patch.is_some());
    }
}
