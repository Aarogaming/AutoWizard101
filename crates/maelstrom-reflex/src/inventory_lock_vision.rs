//! `inventory_lock_vision`: Zero-dependency visual detector for Wizard101's backpack item-lock padlock badges.
//!
//! In Wizard101's backpack/equipment UI, locked items display a bright gold closed padlock icon
//! whereas unlocked items show a muted grey/brown open padlock (or empty corner).

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "reflex.vision.inventory-locks",
        inputs: &["bgra-frame"],
        outputs: &["lock-observations"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

/// Visual observation of one inventory item's padlock badge region.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InventoryLockObservation {
    pub slot_index: usize,
    pub is_locked: bool,
    pub gold_ratio: f32,
    pub mean_luma: f32,
}

/// Inspects normalized `(x, y, w, h)` padlock-badge regions on a 32-bpp BGRA frame.
pub fn inspect_inventory_lock_badges(
    bgra: &[u8],
    width: u32,
    height: u32,
    badge_rects: &[(f32, f32, f32, f32)],
) -> Vec<InventoryLockObservation> {
    if width == 0 || height == 0 || bgra.len() < (width as usize) * (height as usize) * 4 {
        return Vec::new();
    }

    let mut out = Vec::with_capacity(badge_rects.len());
    for (idx, &(rx, ry, rw, rh)) in badge_rects.iter().enumerate() {
        if rw <= 0.0 || rh <= 0.0 {
            out.push(InventoryLockObservation {
                slot_index: idx,
                is_locked: false,
                gold_ratio: 0.0,
                mean_luma: 0.0,
            });
            continue;
        }

        let x0 = ((rx.clamp(0.0, 1.0) * width as f32) as u32).min(width.saturating_sub(1));
        let y0 = ((ry.clamp(0.0, 1.0) * height as f32) as u32).min(height.saturating_sub(1));
        let x1 = (((rx + rw).clamp(0.0, 1.0) * width as f32).ceil() as u32).clamp(x0 + 1, width);
        let y1 = (((ry + rh).clamp(0.0, 1.0) * height as f32).ceil() as u32).clamp(y0 + 1, height);

        let mut total = 0u32;
        let mut gold_hits = 0u32;
        let mut luma_sum = 0.0f32;

        for y in y0..y1 {
            for x in x0..x1 {
                let off = ((y * width + x) as usize) * 4;
                let b = bgra[off] as i32;
                let g = bgra[off + 1] as i32;
                let r = bgra[off + 2] as i32;

                let luma = 0.299 * (r as f32) + 0.587 * (g as f32) + 0.114 * (b as f32);
                luma_sum += luma;
                total += 1;

                // Wizard101 lit gold padlock pixels: warm high-R, mid/high-G, low-B
                if r >= 180 && g >= 130 && b <= 95 && (r - b) >= 90 {
                    gold_hits += 1;
                }
            }
        }

        let gold_ratio = if total > 0 {
            gold_hits as f32 / total as f32
        } else {
            0.0
        };
        let mean_luma = if total > 0 {
            luma_sum / total as f32
        } else {
            0.0
        };

        out.push(InventoryLockObservation {
            slot_index: idx,
            is_locked: gold_ratio >= 0.18,
            gold_ratio,
            mean_luma,
        });
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_gold_padlock_detected_and_grey_unlocked_rejected() {
        let w = 32u32;
        let h = 32u32;
        let mut frame = vec![0u8; (w * h * 4) as usize];
        // Top half: gold padlock [B=30, G=190, R=240, A=255]
        for y in 0..16 {
            for x in 0..32 {
                let off = ((y * w + x) as usize) * 4;
                frame[off..off + 4].copy_from_slice(&[30, 190, 240, 255]);
            }
        }
        // Bottom half: muted grey unlocked icon [B=90, G=90, R=95, A=255]
        for y in 16..32 {
            for x in 0..32 {
                let off = ((y * w + x) as usize) * 4;
                frame[off..off + 4].copy_from_slice(&[90, 90, 95, 255]);
            }
        }

        let obs = inspect_inventory_lock_badges(
            &frame,
            w,
            h,
            &[(0.1, 0.1, 0.3, 0.3), (0.1, 0.6, 0.3, 0.3)],
        );
        assert_eq!(obs.len(), 2);
        assert!(obs[0].is_locked);
        assert!(!obs[1].is_locked);
    }
}
