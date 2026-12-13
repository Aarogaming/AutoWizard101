//! `combat_hand_vision`: Pixel-first live combat hand slot inspection.
//!
//! Analyzes normalized combat card-hand regions directly from BGRA8 frames to detect:
//! - Occupied vs. empty hand slots (`is_occupied`)
//! - Castable (saturated/vibrant) vs. uncastable (grayed-out/low-chroma) cards (`is_castable`)
//! - Gold-bordered enchanted cards (`is_enchanted`)

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "reflex.vision.combat-hand",
        inputs: &["bgra-frame", "slot-rects"],
        outputs: &["hand-slot-observations"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use crate::visual_reflex::rgb_to_luminance;
use maelstrom_core::viewport_grid::NormalizedRect;

/// Visual classification of a single combat hand slot (0..7).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HandSlotObservation {
    pub slot_index: usize,
    pub is_occupied: bool,
    pub is_castable: bool,
    pub is_enchanted: bool,
    pub mean_luma: f32,
    pub mean_chroma: f32,
}

/// Evaluates up to 7 combat card-hand slots from a raw BGRA8 frame buffer.
pub fn inspect_combat_hand_slots(
    buffer: &[u8],
    width: u32,
    height: u32,
    slot_rects: &[NormalizedRect],
) -> Vec<HandSlotObservation> {
    let mut results = Vec::with_capacity(slot_rects.len());
    if width == 0 || height == 0 || buffer.len() < (width as usize * height as usize * 4) {
        return results;
    }

    for (slot_index, rect) in slot_rects.iter().enumerate() {
        let (rx, ry, rw, rh) = rect.to_pixel_rect(width, height);
        if rw == 0 || rh == 0 {
            results.push(HandSlotObservation {
                slot_index,
                is_occupied: false,
                is_castable: false,
                is_enchanted: false,
                mean_luma: 0.0,
                mean_chroma: 0.0,
            });
            continue;
        }

        let step_x = (rw / 8).max(1);
        let step_y = (rh / 8).max(1);
        let mut sum_luma = 0.0_f64;
        let mut sum_chroma = 0.0_f64;
        let mut gold_hits = 0_u32;
        let mut samples = 0_u32;

        let mut dy = 0;
        while dy < rh {
            let mut dx = 0;
            while dx < rw {
                let px = (rx + dx).min(width - 1);
                let py = (ry + dy).min(height - 1);
                let idx = ((py * width + px) * 4) as usize;
                let b_u8 = buffer[idx];
                let g_u8 = buffer[idx + 1];
                let r_u8 = buffer[idx + 2];
                let b = b_u8 as f64;
                let g = g_u8 as f64;
                let r = r_u8 as f64;

                let max_c = r.max(g).max(b);
                let min_c = r.min(g).min(b);
                let chroma = max_c - min_c;
                let luma = f64::from(rgb_to_luminance(r_u8, g_u8, b_u8));

                sum_luma += luma;
                sum_chroma += chroma;
                if r > 190.0 && g > 150.0 && b < 90.0 {
                    gold_hits += 1;
                }
                samples += 1;
                dx += step_x;
            }
            dy += step_y;
        }

        let n = (samples.max(1)) as f64;
        let mean_luma = (sum_luma / n) as f32;
        let mean_chroma = (sum_chroma / n) as f32;

        // Background arena/sky tends to be dark or uniform; cards have clear luma and borders
        let is_occupied = mean_luma > 35.0;
        // Grayed-out uncastable W101 cards have near-zero chroma; castable spells retain color
        let is_castable = is_occupied && mean_chroma >= 28.0;
        let is_enchanted = is_occupied && (gold_hits as f64 / n) >= 0.15;

        results.push(HandSlotObservation {
            slot_index,
            is_occupied,
            is_castable,
            is_enchanted,
            mean_luma,
            mean_chroma,
        });
    }

    results
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fill_rect(buf: &mut [u8], w: u32, h: u32, rect: NormalizedRect, b: u8, g: u8, r: u8) {
        let (rx, ry, rw, rh) = rect.to_pixel_rect(w, h);
        for y in ry..(ry + rh).min(h) {
            for x in rx..(rx + rw).min(w) {
                let idx = ((y * w + x) * 4) as usize;
                buf[idx] = b;
                buf[idx + 1] = g;
                buf[idx + 2] = r;
                buf[idx + 3] = 255;
            }
        }
    }

    #[test]
    fn test_distinguishes_castable_grayed_out_and_enchanted_slots() {
        let w = 200;
        let h = 100;
        let mut buf = vec![10_u8; (w * h * 4) as usize]; // dark background

        let slot0 = NormalizedRect::new(0.1, 0.2, 0.3, 0.8); // vibrant fire card
        let slot1 = NormalizedRect::new(0.4, 0.2, 0.6, 0.8); // grayed out uncastable
        let slot2 = NormalizedRect::new(0.7, 0.2, 0.9, 0.8); // gold-enchanted card

        fill_rect(&mut buf, w, h, slot0, 30, 60, 210);
        fill_rect(&mut buf, w, h, slot1, 110, 110, 112);
        fill_rect(&mut buf, w, h, slot2, 40, 185, 235);

        let obs = inspect_combat_hand_slots(&buf, w, h, &[slot0, slot1, slot2]);
        assert_eq!(obs.len(), 3);

        assert!(obs[0].is_occupied && obs[0].is_castable && !obs[0].is_enchanted);
        assert!(obs[1].is_occupied && !obs[1].is_castable);
        assert!(obs[2].is_occupied && obs[2].is_castable && obs[2].is_enchanted);
    }
}
