//! `font_bootstrap`: Self-supervised pixel/UI Auto-Font-Atlas bootstrapper
//! (`PROP-AUTONOMOUS-COMMISSIONING-01`, Stage 2).
//!
//! Detects drop-shadow offset & pixel font scale $S$, segments connected character glyphs into
//! normalized `16×16` bitmasks (`[u16; 16]`), cross-labels glyph clusters from verified multi-char
//! word recognitions, and decodes HUD digits/labels in microseconds while failing closed (`None`)
//! on unseen or ambiguous bitmasks (never guessing digits).

use std::collections::BTreeMap;

use maelstrom_core::data_service::{CallSpec, ModuleRegistry};
use serde::{Deserialize, Serialize};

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

/// Normalized `16×16` character bitmask (`256` bits, `32` bytes) used for fast Hamming matching.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GlyphBitmask16(pub [u16; 16]);

impl GlyphBitmask16 {
    /// Computes exact 256-bit Hamming distance between two normalized `16×16` glyph bitmasks.
    #[must_use]
    pub fn hamming_distance(self, other: Self) -> u32 {
        let mut dist = 0u32;
        for i in 0..16 {
            dist += (self.0[i] ^ other.0[i]).count_ones();
        }
        dist
    }
}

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

/// Segments horizontal foreground characters (`luma >= fg_min_luma`, stripping drop shadows) from a
/// single-line BGRA crop and normalizes each connected column run into a [`GlyphBitmask16`].
pub fn segment_line_glyph_bitmasks(
    bgra: &[u8],
    width: u32,
    height: u32,
    fg_min_luma: u8,
) -> Result<Vec<GlyphBitmask16>, String> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|p| p.checked_mul(4))
        .ok_or_else(|| String::from("frame overflow"))?;
    if width < 4 || height < 4 || bgra.len() != expected {
        return Err(String::from("invalid line crop dimensions"));
    }

    let thresh = u32::from(fg_min_luma);
    let mut ink = vec![false; (width * height) as usize];
    let mut col_has_ink = vec![false; width as usize];
    for y in 0..height {
        for x in 0..width {
            let i = ((y * width + x) * 4) as usize;
            let l = (29 * u32::from(bgra[i])
                + 150 * u32::from(bgra[i + 1])
                + 77 * u32::from(bgra[i + 2]))
                >> 8;
            if l >= thresh {
                ink[(y * width + x) as usize] = true;
                col_has_ink[x as usize] = true;
            }
        }
    }

    let mut glyphs = Vec::new();
    let mut x = 0u32;
    while x < width {
        if !col_has_ink[x as usize] {
            x += 1;
            continue;
        }
        let x_start = x;
        while x < width && col_has_ink[x as usize] {
            x += 1;
        }
        let x_end = x;
        let (mut y_min, mut y_max) = (height, 0u32);
        for py in 0..height {
            for px in x_start..x_end {
                if ink[(py * width + px) as usize] {
                    y_min = y_min.min(py);
                    y_max = y_max.max(py + 1);
                }
            }
        }
        if y_max > y_min {
            let gw = (x_end - x_start).max(1);
            let gh = (y_max - y_min).max(1);
            let mut rows = [0u16; 16];
            for ry in 0..16u32 {
                let sy = y_min + (ry * gh) / 16;
                let mut row_bits = 0u16;
                for rx in 0..16u32 {
                    let sx = x_start + (rx * gw) / 16;
                    if ink[(sy.min(height - 1) * width + sx.min(width - 1)) as usize] {
                        row_bits |= 1u16 << rx;
                    }
                }
                rows[ry as usize] = row_bits;
            }
            glyphs.push(GlyphBitmask16(rows));
        }
    }

    Ok(glyphs)
}

/// Self-supervised workspace font atlas mapping learned `16×16` glyph bitmasks to characters.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoFontAtlas {
    /// Learned character templates keyed by character.
    pub templates: BTreeMap<char, Vec<GlyphBitmask16>>,
}

impl AutoFontAtlas {
    /// Cross-labels segmented `glyphs` with `verified_word` (whitespace-stripped) when lengths
    /// match 1:1, deduplicating identical bitmasks. Returns the count of newly inserted templates.
    pub fn learn_verified_word_glyphs(
        &mut self,
        glyphs: &[GlyphBitmask16],
        verified_word: &str,
    ) -> usize {
        let chars: Vec<char> = verified_word
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        if chars.is_empty() || chars.len() != glyphs.len() {
            return 0;
        }
        let mut added = 0usize;
        for (ch, &mask) in chars.iter().zip(glyphs.iter()) {
            let bucket = self.templates.entry(*ch).or_default();
            if !bucket
                .iter()
                .any(|existing| existing.hamming_distance(mask) == 0)
            {
                bucket.push(mask);
                added += 1;
            }
        }
        added
    }

    /// Decodes a sequence of segmented [`GlyphBitmask16`]s against learned templates within
    /// `max_hamming <= 12`. Fails closed (`Err`) on any unseen or tie-ambiguous glyph so callers
    /// never act on guessed characters or coordinates.
    pub fn decode_glyphs_strict(
        &self,
        glyphs: &[GlyphBitmask16],
        max_hamming: u32,
    ) -> Result<String, String> {
        let mut out = String::with_capacity(glyphs.len());
        for (idx, &g) in glyphs.iter().enumerate() {
            let mut best_char: Option<char> = None;
            let mut best_dist = u32::MAX;
            let mut tied = false;

            for (&ch, variants) in &self.templates {
                if let Some(d) = variants.iter().map(|v| v.hamming_distance(g)).min() {
                    if d < best_dist {
                        best_dist = d;
                        best_char = Some(ch);
                        tied = false;
                    } else if d == best_dist && best_char != Some(ch) {
                        tied = true;
                    }
                }
            }

            match best_char {
                Some(ch) if !tied && best_dist <= max_hamming => out.push(ch),
                Some(_) if tied && best_dist <= max_hamming => {
                    return Err(format!("ambiguous glyph at index {idx} (dist={best_dist})"));
                }
                _ => {
                    return Err(format!(
                        "unlearned glyph at index {idx} (nearest_dist={best_dist})"
                    ));
                }
            }
        }
        Ok(out)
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

        let glyphs = segment_line_glyph_bitmasks(&bgra, w, h, 180).expect("segment 3 glyphs");
        assert_eq!(glyphs.len(), 3);

        let mut atlas = AutoFontAtlas::default();
        // Unlearned atlas must fail closed rather than guessing!
        assert!(atlas.decode_glyphs_strict(&glyphs, 8).is_err());

        assert_eq!(atlas.learn_verified_word_glyphs(&glyphs, "108"), 3);
        let decoded = atlas.decode_glyphs_strict(&glyphs, 8).expect("decode 108");
        assert_eq!(decoded, "108");

        // Reversed glyph order decodes "801" from the learned single-character templates!
        let rev = vec![glyphs[2], glyphs[1], glyphs[0]];
        assert_eq!(
            atlas.decode_glyphs_strict(&rev, 8).expect("decode 801"),
            "801"
        );
    }
}
