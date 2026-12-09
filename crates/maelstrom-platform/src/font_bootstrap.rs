//! `font_bootstrap`: Self-supervised pixel/UI Auto-Font-Atlas bootstrapper
//! (`PROP-AUTONOMOUS-COMMISSIONING-01`, Stage 2).
//!
//! Finds plain bright text (menus, labels) and estimates the drop shadow and pixel font scale.
//! It does not keep its own font: glyphs go to the one shared matcher,
//! [`crate::position_hud::PositionFont`]. That matcher was validated on the owner's Minecraft
//! recording (310 held-out frames: 204 right, 0 wrong, the rest refused) and refuses ambiguous
//! glyphs instead of guessing. Until 2026-12-09 this module had a second, untested matcher
//! (16×16 bitmasks, refusing only exact ties), which was removed so each game has one font.

use maelstrom_core::data_service::{CallSpec, ModuleRegistry};
use serde::{Deserialize, Serialize};

use crate::position_hud::{segment_lines, GlyphBits};

/// Module registry entry stacked into [`crate::module_registries::STACK`].
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.vision.font-bootstrap",
        inputs: &["text-line-bgra", "verified-word-labels"],
        outputs: &["auto-font-atlas", "decoded-glyph-text"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

/// Detected pixel-font scale and `(dx, dy)` drop-shadow vector (e.g. `(2, 2)` for GUI scale 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DropShadowEstimate {
    /// Estimated integer pixel scale `1..=6`.
    pub pixel_scale: u32,
    /// Shadow horizontal offset in pixels.
    pub shadow_dx: u32,
    /// Shadow vertical offset in pixels.
    pub shadow_dy: u32,
    /// Bright-to-shadow pair correlation ratio `[0.0, 1.0]`.
    pub correlation_score: u16,
}

/// Estimates drop-shadow pixel scale `s in 1..=6` where bright ink pixels (`luma >= 190`) are
/// consistently accompanied by a darkened shadow copy (`luma in 15..=95`) at `(+s, +s)`.
#[must_use]
pub fn detect_drop_shadow_scale(
    bgra: &[u8],
    width: u32,
    height: u32,
) -> Option<DropShadowEstimate> {
    let expected = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    if width < 12 || height < 8 || bgra.len() != expected {
        return None;
    }

    let luma_at = |x: u32, y: u32| -> u32 {
        let i = ((y * width + x) * 4) as usize;
        (29 * u32::from(bgra[i]) + 150 * u32::from(bgra[i + 1]) + 77 * u32::from(bgra[i + 2])) >> 8
    };

    let bg_luma = luma_at(0, 0);
    let is_shadow_luma = |l: u32| -> bool { l < 130 && l.abs_diff(bg_luma) >= 10 };

    let mut best_scale = 0u32;
    let mut best_permille = 0u16;
    for s in 1..=6u32 {
        if width <= s + 2 || height <= s + 2 {
            continue;
        }
        let mut bright = 0u64;
        let mut shadowed_pos = 0u64;
        let mut shadowed_neg = 0u64;
        for y in 0..(height - s) {
            for x in 0..(width - s) {
                if luma_at(x, y) >= 190 {
                    bright += 1;
                    if is_shadow_luma(luma_at(x + s, y + s)) {
                        shadowed_pos += 1;
                    }
                    if x >= s && y >= s && is_shadow_luma(luma_at(x - s, y - s)) {
                        shadowed_neg += 1;
                    }
                }
            }
        }
        let excess = shadowed_pos.saturating_sub(shadowed_neg);
        if bright >= 8 {
            let permille = ((excess * 1000) / bright).min(1000) as u16;
            if permille > best_permille {
                best_permille = permille;
                best_scale = s;
            }
        }
    }

    if best_scale > 0 && best_permille >= 220 {
        Some(DropShadowEstimate {
            pixel_scale: best_scale,
            shadow_dx: best_scale,
            shadow_dy: best_scale,
            correlation_score: best_permille,
        })
    } else {
        None
    }
}

/// Segments a single-line BGRA crop into glyphs for the shared matcher
/// ([`crate::position_hud::PositionFont`]). Ink is `luma >= fg_min_luma`, which drops a dark
/// drop shadow. Glyph cutting and normalisation are `position_hud`'s, so a font learned here and
/// one learned from the HUD box are the same kind of font. Fails unless the crop holds exactly
/// one text line.
pub fn segment_line_glyphs(
    bgra: &[u8],
    width: u32,
    height: u32,
    fg_min_luma: u8,
) -> Result<Vec<GlyphBits>, String> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|p| p.checked_mul(4))
        .ok_or_else(|| String::from("frame overflow"))?;
    if width < 4 || height < 4 || bgra.len() != expected {
        return Err(String::from("invalid line crop dimensions"));
    }
    // Ink crop in position_hud's format: 0 = ink, 255 = background.
    let thresh = u32::from(fg_min_luma);
    let mut crop = Vec::with_capacity(expected);
    for px in bgra.chunks_exact(4) {
        let l = (29 * u32::from(px[0]) + 150 * u32::from(px[1]) + 77 * u32::from(px[2])) >> 8;
        let v = if l >= thresh { 0 } else { 255 };
        crop.extend_from_slice(&[v, v, v, 255]);
    }
    let mut lines = segment_lines(&crop, width, height);
    match lines.len() {
        1 => Ok(lines.remove(0)),
        n => Err(format!("expected one text line, found {n}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drop_shadow_scale_and_auto_font_atlas_cross_label_and_fail_closed_on_unknown() {
        // Render 3 synthetic 2x-scaled characters ("1", "0", "8") with (+2, +2) dark shadow!
        let (w, h) = (44u32, 18u32);
        let mut bgra = vec![30u8; (w * h * 4) as usize];

        let mut put_scaled = |gx: u32, gy: u32, pattern: &[&str]| {
            // Shadow first at (+2, +2)
            for (ry, row) in pattern.iter().enumerate() {
                for (rx, ch) in row.chars().enumerate() {
                    if ch == '#' {
                        for dy in 0..2u32 {
                            for dx in 0..2u32 {
                                let sx = gx + rx as u32 * 2 + dx + 2;
                                let sy = gy + ry as u32 * 2 + dy + 2;
                                let i = ((sy * w + sx) * 4) as usize;
                                bgra[i] = 45;
                                bgra[i + 1] = 45;
                                bgra[i + 2] = 45;
                                bgra[i + 3] = 255;
                            }
                        }
                    }
                }
            }
            // Bright foreground at (0, 0)
            for (ry, row) in pattern.iter().enumerate() {
                for (rx, ch) in row.chars().enumerate() {
                    if ch == '#' {
                        for dy in 0..2u32 {
                            for dx in 0..2u32 {
                                let sx = gx + rx as u32 * 2 + dx;
                                let sy = gy + ry as u32 * 2 + dy;
                                let i = ((sy * w + sx) * 4) as usize;
                                bgra[i] = 245;
                                bgra[i + 1] = 245;
                                bgra[i + 2] = 245;
                                bgra[i + 3] = 255;
                            }
                        }
                    }
                }
            }
        };

        let pat_1 = [" # ", "## ", " # ", " # ", "###"];
        let pat_0 = ["###", "# #", "# #", "# #", "###"];
        let pat_8 = ["###", "# #", "###", "# #", "###"];
        put_scaled(2, 2, &pat_1);
        put_scaled(14, 2, &pat_0);
        put_scaled(26, 2, &pat_8);

        let shadow = detect_drop_shadow_scale(&bgra, w, h).expect("detect 2px shadow");
        assert_eq!(shadow.pixel_scale, 2);

        let glyphs = segment_line_glyphs(&bgra, w, h, 180).expect("segment 3 glyphs");
        assert_eq!(glyphs.len(), 3);

        // The shared matcher: unlearned it refuses, never guesses.
        let mut font = crate::position_hud::PositionFont::default();
        assert_eq!(font.decode_glyphs(&glyphs), None);
        // A label whose length does not match the glyphs teaches nothing.
        assert!(!font.learn_glyphs(&glyphs, "10"));
        assert!(font.learn_glyphs(&glyphs, "108"));
        assert_eq!(font.decode_glyphs(&glyphs).as_deref(), Some("108"));

        // Reversed glyph order decodes "801" from the learned single-character templates.
        let rev = vec![glyphs[2].clone(), glyphs[1].clone(), glyphs[0].clone()];
        assert_eq!(font.decode_glyphs(&rev).as_deref(), Some("801"));

        // A blank crop has no line; the shadow alone is not ink.
        assert!(segment_line_glyphs(&vec![30u8; (w * h * 4) as usize], w, h, 180).is_err());
    }
}
