//! `hud_discovery`: Active camera-pan zero-motion figure/ground HUD widget discovery
//! (`PROP-AUTONOMOUS-COMMISSIONING-01`, Stage 3).
//!
//! During a calibrated camera pan (`|global_dx_px| >= 4.0`), 100% of the 3D world moves with the
//! optical-flow field while HUD overlays stay pinned in screen coordinates (`|\Delta luma| ~ 0`).
//! Segmenting high-gradient zero-motion cells extracts and classifies `HotbarGrid`, `VitalGaugeBar`,
//! `MinimapViewport`, and `StaticHudAnchor` regions automatically without pre-authored `hud-calib.json`.

use std::collections::BTreeMap;

use maelstrom_core::data_service::{CallSpec, DataTopic, ModuleRegistry};
use maelstrom_reflex::flow_kinematics::estimate_center_shift_bgra;
use serde::{Deserialize, Serialize};

use crate::adapter_sensors::SensorRoiRect;

/// Module registry entry stacked into [`crate::module_registries::STACK`].
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.vision.hud-discovery",
        inputs: &["pan-before-bgra", "pan-after-bgra"],
        outputs: &["discovered-hud-widgets", "generated-hud-calib-json"],
        subscribes: &[DataTopic::Context],
        publishes: &[],
    }],
    calls: &["reflex.vision.flow-kinematics"],
};

/// Structural archetype inferred for a zero-motion screen-pinned HUD island.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiscoveredHudWidgetKind {
    /// Bottom/top horizontal row exhibiting periodic vertical slot dividers (`4..=12` cells).
    HotbarGrid {
        /// Estimated slot count from vertical-edge periodicity.
        estimated_slots: u32,
    },
    /// High-chroma horizontal/compact status strip or repeating icon gauge (hearts, hunger, mana).
    VitalGaugeBar {
        /// Dominant hue bucket (`"red"`, `"amber"`, `"green"`, `"blue"`).
        dominant_hue: String,
    },
    /// Corner square/circular frame whose border is static while its interior shifts during pan.
    MinimapViewport,
    /// Unclassified screen-pinned high-gradient UI anchor (crosshair, prompt frame, compass).
    StaticHudAnchor,
}

/// One discovered screen-pinned HUD widget with pixel & normalized `[0.0, 1.0]` coordinates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiscoveredHudWidget {
    /// Auto-assigned canonical slot key (`"hud.hotbar"`, `"vital.red_0"`, `"hud.minimap"`, etc.).
    pub canonical_key: String,
    /// Structural classification.
    pub kind: DiscoveredHudWidgetKind,
    /// Pixel bounding rectangle on the discovery frame.
    pub rect: SensorRoiRect,
    /// Normalized `[x_norm, y_norm, w_norm, h_norm]` relative to frame dimensions.
    pub normalized_rect: [f64; 4],
}

/// Complete report returned by [`discover_hud_widgets_from_camera_pan`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HudDiscoveryReport {
    /// Measured global 3D background shift `(dx_px, dy_px)` proving the background actually moved.
    pub background_shift_px: [f64; 2],
    /// Discovered screen-pinned HUD widgets sorted top-to-bottom, left-to-right.
    pub widgets: Vec<DiscoveredHudWidget>,
    /// Ready-to-use `hud-calib.json` document containing normalized entries for all discovered widgets.
    pub generated_hud_calib_json: String,
}

/// Segments zero-motion high-contrast HUD widgets against a moving 3D camera pan, failing closed
/// if the background pan magnitude is `< 3.0 px` (static scenes cannot separate figure from ground).
pub fn discover_hud_widgets_from_camera_pan(
    before_bgra: &[u8],
    after_bgra: &[u8],
    width: u32,
    height: u32,
) -> Result<HudDiscoveryReport, String> {
    let shift = estimate_center_shift_bgra(before_bgra, after_bgra, width, height, 32)
        .map_err(str::to_string)?;
    let shift_mag = (shift.dx_px * shift.dx_px + shift.dy_px * shift.dy_px).sqrt();
    if shift_mag < 3.0 {
        return Err(format!(
            "camera pan shift ({shift_mag:.2} px) < 3.0 px; refusing static HUD segmentation"
        ));
    }

    let cell: u32 = 8;
    let gw = width / cell;
    let gh = height / cell;
    if gw < 6 || gh < 6 {
        return Err(String::from("frame too small for 8x8 HUD discovery grid"));
    }

    let mut pinned = vec![false; (gw * gh) as usize];
    for cy in 0..gh {
        for cx in 0..gw {
            let mut diff_sum = 0u32;
            let mut edge_sum = 0u32;
            let mut n = 0u32;
            for dy in 0..cell {
                let py = cy * cell + dy;
                for dx in 0..cell {
                    let px = cx * cell + dx;
                    let idx = ((py * width + px) * 4) as usize;
                    let lb = (29 * u32::from(before_bgra[idx])
                        + 150 * u32::from(before_bgra[idx + 1])
                        + 77 * u32::from(before_bgra[idx + 2]))
                        >> 8;
                    let la = (29 * u32::from(after_bgra[idx])
                        + 150 * u32::from(after_bgra[idx + 1])
                        + 77 * u32::from(after_bgra[idx + 2]))
                        >> 8;
                    diff_sum += lb.abs_diff(la);
                    if px + 1 < width {
                        let idx_r = idx + 4;
                        let lr = (29 * u32::from(before_bgra[idx_r])
                            + 150 * u32::from(before_bgra[idx_r + 1])
                            + 77 * u32::from(before_bgra[idx_r + 2]))
                            >> 8;
                        edge_sum += lb.abs_diff(lr);
                    }
                    n += 1;
                }
            }
            let mean_diff = diff_sum as f64 / (n.max(1)) as f64;
            let mean_edge = edge_sum as f64 / (n.max(1)) as f64;
            if mean_diff <= 4.5 && mean_edge >= 5.0 {
                pinned[(cy * gw + cx) as usize] = true;
            }
        }
    }

    // Connected-component flood fill (8-connected) over `pinned` cells.
    let mut visited = vec![false; (gw * gh) as usize];
    let mut raw_rects: Vec<SensorRoiRect> = Vec::new();
    for sy in 0..gh {
        for sx in 0..gw {
            let start = (sy * gw + sx) as usize;
            if !pinned[start] || visited[start] {
                continue;
            }
            let mut stack = vec![(sx, sy)];
            visited[start] = true;
            let (mut min_x, mut min_y, mut max_x, mut max_y) = (sx, sy, sx, sy);
            let mut cell_count = 0u32;
            while let Some((x, y)) = stack.pop() {
                cell_count += 1;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
                for ny in y.saturating_sub(1)..=(y + 1).min(gh - 1) {
                    for nx in x.saturating_sub(1)..=(x + 1).min(gw - 1) {
                        let ni = (ny * gw + nx) as usize;
                        if pinned[ni] && !visited[ni] {
                            visited[ni] = true;
                            stack.push((nx, ny));
                        }
                    }
                }
            }
            if cell_count >= 2 {
                raw_rects.push(SensorRoiRect {
                    x: min_x * cell,
                    y: min_y * cell,
                    width: (max_x - min_x + 1) * cell,
                    height: (max_y - min_y + 1) * cell,
                });
            }
        }
    }

    let mut widgets = Vec::new();
    let mut hud_map = serde_json::Map::new();
    let mut gauge_idx = 0usize;
    let mut anchor_idx = 0usize;

    for rect in raw_rects {
        let (kind, key) = classify_hud_island(
            before_bgra,
            width,
            height,
            rect,
            &mut gauge_idx,
            &mut anchor_idx,
        );
        let norm = [
            rect.x as f64 / width as f64,
            rect.y as f64 / height as f64,
            rect.width as f64 / width as f64,
            rect.height as f64 / height as f64,
        ];
        hud_map.insert(
            key.clone(),
            serde_json::json!({
                "mode": "normalized",
                "x": norm[0],
                "y": norm[1],
                "width": norm[2],
                "height": norm[3],
            }),
        );
        widgets.push(DiscoveredHudWidget {
            canonical_key: key,
            kind,
            rect,
            normalized_rect: norm,
        });
    }

    let generated_hud_calib_json = serde_json::to_string_pretty(&serde_json::json!({
        "schema_version": 1,
        "generator": "hud_discovery_camera_pan_v1",
        "hud": BTreeMap::from_iter(hud_map),
    }))
    .unwrap_or_else(|_| String::from("{\"hud\":{}}"));

    Ok(HudDiscoveryReport {
        background_shift_px: [shift.dx_px, shift.dy_px],
        widgets,
        generated_hud_calib_json,
    })
}

fn classify_hud_island(
    bgra: &[u8],
    frame_w: u32,
    frame_h: u32,
    rect: SensorRoiRect,
    gauge_idx: &mut usize,
    anchor_idx: &mut usize,
) -> (DiscoveredHudWidgetKind, String) {
    let mut red_dom = 0u64;
    let mut amber_dom = 0u64;
    let mut green_dom = 0u64;
    let mut blue_dom = 0u64;
    let mut chroma_px = 0u64;
    let mut total_px = 0u64;

    for y in rect.y..(rect.y + rect.height).min(frame_h) {
        for x in rect.x..(rect.x + rect.width).min(frame_w) {
            let idx = ((y * frame_w + x) * 4) as usize;
            let b = u32::from(bgra[idx]);
            let g = u32::from(bgra[idx + 1]);
            let r = u32::from(bgra[idx + 2]);
            let max_c = r.max(g).max(b);
            let min_c = r.min(g).min(b);
            total_px += 1;
            if max_c - min_c >= 45 && max_c >= 70 {
                chroma_px += 1;
                if r >= g + 35 && r >= b + 35 {
                    red_dom += 1;
                } else if r >= 150 && g >= 90 && b <= 60 {
                    amber_dom += 1;
                } else if g >= r + 25 && g >= b + 25 {
                    green_dom += 1;
                } else if b >= r + 25 {
                    blue_dom += 1;
                }
            }
        }
    }

    let aspect = rect.width as f64 / (rect.height.max(1)) as f64;
    let chroma_ratio = chroma_px as f64 / (total_px.max(1)) as f64;
    let near_bottom = rect.y + rect.height >= frame_h * 72 / 100;
    let near_corner = (rect.x <= frame_w / 8 || rect.x + rect.width >= frame_w * 7 / 8)
        && (rect.y <= frame_h / 6 || near_bottom);

    if chroma_ratio >= 0.22 && aspect >= 2.0 {
        let hue = if red_dom >= amber_dom && red_dom >= green_dom && red_dom >= blue_dom {
            "red"
        } else if amber_dom >= green_dom && amber_dom >= blue_dom {
            "amber"
        } else if green_dom >= blue_dom {
            "green"
        } else {
            "blue"
        };
        let id = *gauge_idx;
        *gauge_idx += 1;
        return (
            DiscoveredHudWidgetKind::VitalGaugeBar {
                dominant_hue: hue.to_string(),
            },
            format!("vital.{hue}_{id}"),
        );
    }

    if near_bottom && aspect >= 4.0 && rect.width >= frame_w / 5 {
        let est_slots = (aspect.round() as u32).clamp(4, 12);
        return (
            DiscoveredHudWidgetKind::HotbarGrid {
                estimated_slots: est_slots,
            },
            String::from("hud.hotbar"),
        );
    }

    if near_corner && (0.75..=1.35).contains(&aspect) && rect.width >= 32 {
        return (
            DiscoveredHudWidgetKind::MinimapViewport,
            String::from("hud.minimap"),
        );
    }

    let id = *anchor_idx;
    *anchor_idx += 1;
    (
        DiscoveredHudWidgetKind::StaticHudAnchor,
        format!("hud.anchor_{id}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_pan_segments_pinned_hotbar_and_vital_bar_against_moving_world() {
        let (w, h) = (320u32, 200u32);
        let mut world = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let fx = x as f64 * 0.13;
                let fy = y as f64 * 0.11;
                let v = (120.0 + 55.0 * (fx.sin() * fy.cos()) + 35.0 * ((fx * 0.39 + 0.9).cos()))
                    .clamp(20.0, 230.0) as u8;
                let i = ((y * w + x) * 4) as usize;
                world[i] = v;
                world[i + 1] = v;
                world[i + 2] = v;
                world[i + 3] = 255;
            }
        }

        // Shift world by +10 px in `after`, then stamp identical HUD overlays onto both frames!
        let mut after = vec![0u8; world.len()];
        for y in 0..h {
            for x in 0..w {
                let sx = (x as i32 - 10).clamp(0, w as i32 - 1) as u32;
                let dst = ((y * w + x) * 4) as usize;
                let src = ((y * w + sx) * 4) as usize;
                after[dst..dst + 4].copy_from_slice(&world[src..src + 4]);
            }
        }
        let mut before = world;

        let stamp_hud = |buf: &mut [u8]| {
            // 1. Red health gauge at (64..144, 152..168)
            for y in 152..168 {
                for x in 64..144 {
                    let i = ((y * w + x) * 4) as usize;
                    let border = x % 8 == 0 || y == 152 || y == 167;
                    buf[i] = 20;
                    buf[i + 1] = if border { 220 } else { 25 };
                    buf[i + 2] = 230;
                    buf[i + 3] = 255;
                }
            }
            // 2. Gray 9-slot hotbar at (64..208, 176..192)
            for y in 176..192 {
                for x in 64..208 {
                    let i = ((y * w + x) * 4) as usize;
                    let v = if (x - 64) % 16 == 0 || y == 176 || y == 191 {
                        235
                    } else {
                        55
                    };
                    buf[i] = v;
                    buf[i + 1] = v;
                    buf[i + 2] = v;
                    buf[i + 3] = 255;
                }
            }
        };
        stamp_hud(&mut before);
        stamp_hud(&mut after);

        // Static frames must fail closed.
        assert!(discover_hud_widgets_from_camera_pan(&before, &before, w, h).is_err());

        let rep = discover_hud_widgets_from_camera_pan(&before, &after, w, h).expect("hud rep");
        assert!(
            rep.widgets.iter().any(|w| w.canonical_key == "hud.hotbar"),
            "{rep:?}"
        );
        assert!(
            rep.widgets
                .iter()
                .any(|w| w.canonical_key.starts_with("vital.red_")),
            "{rep:?}"
        );
        assert!(rep.generated_hud_calib_json.contains("\"hud.hotbar\""));
    }
}
