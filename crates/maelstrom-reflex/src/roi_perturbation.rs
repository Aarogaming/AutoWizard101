#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `roi_perturbation`: Pure-Rust ROI contrast normalization, Otsu thresholding, `3×3` binary
//! morphology, multi-scale GUI resampling, `FP16 -> BGRA8` HDR tonemapping, and synthetic
//! perturbation verification (`PROP-SENSOR-DEFAULT-01`, `PROP-SENSOR-INVARIANT-01`, `ROADMAP` O2.2).
//!
//! # Ring & Hot-Path Boundary
//! - Lives in `maelstrom-reflex` (`control` ring), strictly outside `/// hot_path` zero-heap loops.
//! - Zero `unsafe`, zero external C/FFI dependencies, and deterministic bit-exact integer/f32 math.

use maelstrom_core::data_service::{CallSpec, DataTopic, ModuleRegistry};

use crate::optical_flow::{classify_luma_flow, FlowMotionClass};

/// Module registry entry stacked into `module_registries::STACK`.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "reflex.vision.roi-perturbation",
        inputs: &["bgra-roi", "fp16-rgba-roi", "gui-scale"],
        outputs: &["normalized-luma", "binary-mask", "perturbation-report"],
        subscribes: &[DataTopic::Context],
        publishes: &[],
    }],
    calls: &["reflex.vision.optical-flow"],
};

/// Summary emitted by [`run_synthetic_perturbation_suite`].
#[derive(Debug, Clone, PartialEq)]
pub struct PerturbationSuiteReport {
    /// Minimum IoU (Intersection-over-Union) observed across `1x..4x` GUI scales and `±40%` lighting shifts.
    pub min_mask_iou: f32,
    /// Maximum per-channel `BGRA8` error on synthetic HDR `FP16` tonemap fixtures.
    pub max_hdr_tonemap_channel_delta: u8,
    /// Classification of a textured zero-motion frame (`StuckHighTexture`).
    pub textured_stuck_class: FlowMotionClass,
    /// Classification of a uniform fog/sky frame (`LowTextureUncertain`).
    pub flat_fog_class: FlowMotionClass,
}

/// Converts a `BGRA8` buffer (`4 * width * height` bytes) to grayscale luma (`0..=255`) using
/// ITU-R BT.601 integer weights (`(77*R + 150*G + 29*B + 128) >> 8`).
pub fn bgra8_to_luma_u8(bgra: &[u8], width: usize, height: usize) -> Result<Vec<u8>, String> {
    let expected = width
        .checked_mul(height)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "ROI dimensions overflow".to_string())?;
    if bgra.len() != expected {
        return Err(format!(
            "bgra buffer len {} != expected {expected} ({width}x{height})",
            bgra.len()
        ));
    }
    let mut out = Vec::with_capacity(width * height);
    for px in bgra.as_chunks::<4>().0 {
        let b = u32::from(px[0]);
        let g = u32::from(px[1]);
        let r = u32::from(px[2]);
        let y = ((77 * r + 150 * g + 29 * b + 128) >> 8).min(255) as u8;
        out.push(y);
    }
    Ok(out)
}

/// Illumination-invariant min-max contrast stretching mapping `[p_min, p_max] -> [0, 255]`.
/// Flat regions (`p_max - p_min < min_span`) map uniformly to `0` to avoid amplifying sensor noise.
#[must_use]
pub fn normalize_roi_luma_contrast(luma: &[u8], min_span: u8) -> Vec<u8> {
    if luma.is_empty() {
        return Vec::new();
    }
    let mut lo = 255u8;
    let mut hi = 0u8;
    for &v in luma {
        lo = lo.min(v);
        hi = hi.max(v);
    }
    let span = hi.saturating_sub(lo);
    if span < min_span.max(1) {
        return vec![0; luma.len()];
    }
    let denom = u32::from(span);
    luma.iter()
        .map(|&v| (((u32::from(v.saturating_sub(lo)) * 255) + (denom / 2)) / denom).min(255) as u8)
        .collect()
}

/// Computes Otsu's optimal inter-class variance threshold (`0..=255`) over `luma`.
#[must_use]
pub fn otsu_threshold_u8(luma: &[u8]) -> u8 {
    if luma.is_empty() {
        return 128;
    }
    let mut hist = [0u64; 256];
    for &v in luma {
        hist[usize::from(v)] += 1;
    }
    let total = luma.len() as f64;
    let sum_all: f64 = hist
        .iter()
        .enumerate()
        .map(|(i, &c)| (i as f64) * (c as f64))
        .sum();

    let mut sum_bg = 0.0_f64;
    let mut weight_bg = 0.0_f64;
    let mut max_var = -1.0_f64;
    let mut best_t = 128u8;

    for (t, &count) in hist.iter().enumerate() {
        weight_bg += count as f64;
        if weight_bg <= 0.0 {
            continue;
        }
        let weight_fg = total - weight_bg;
        if weight_fg <= 0.0 {
            break;
        }
        sum_bg += (t as f64) * (count as f64);
        let mean_bg = sum_bg / weight_bg;
        let mean_fg = (sum_all - sum_bg) / weight_fg;
        let diff = mean_bg - mean_fg;
        let between_var = weight_bg * weight_fg * diff * diff;
        if between_var > max_var {
            max_var = between_var;
            best_t = t as u8;
        }
    }
    best_t
}

/// Binarizes `luma` into `0` / `255` using `threshold` (`v > threshold => 255`).
#[must_use]
pub fn threshold_binary_u8(luma: &[u8], threshold: u8) -> Vec<u8> {
    luma.iter()
        .map(|&v| if v > threshold { 255 } else { 0 })
        .collect()
}

/// `3×3` binary erosion (`255` iff all valid `3×3` neighbors are non-zero).
#[must_use]
pub fn morph_erode_3x3(mask: &[u8], width: usize, height: usize) -> Vec<u8> {
    if width == 0 || height == 0 || mask.len() != width * height {
        return Vec::new();
    }
    let mut out = vec![0u8; mask.len()];
    for y in 0..height {
        for x in 0..width {
            let mut all_on = true;
            let y0 = y.saturating_sub(1);
            let y1 = (y + 1).min(height - 1);
            let x0 = x.saturating_sub(1);
            let x1 = (x + 1).min(width - 1);
            'win: for ny in y0..=y1 {
                for nx in x0..=x1 {
                    if mask[ny * width + nx] == 0 {
                        all_on = false;
                        break 'win;
                    }
                }
            }
            if all_on {
                out[y * width + x] = 255;
            }
        }
    }
    out
}

/// `3×3` binary dilation (`255` iff at least one valid `3×3` neighbor is non-zero).
#[must_use]
pub fn morph_dilate_3x3(mask: &[u8], width: usize, height: usize) -> Vec<u8> {
    if width == 0 || height == 0 || mask.len() != width * height {
        return Vec::new();
    }
    let mut out = vec![0u8; mask.len()];
    for y in 0..height {
        for x in 0..width {
            let mut any_on = false;
            let y0 = y.saturating_sub(1);
            let y1 = (y + 1).min(height - 1);
            let x0 = x.saturating_sub(1);
            let x1 = (x + 1).min(width - 1);
            'win: for ny in y0..=y1 {
                for nx in x0..=x1 {
                    if mask[ny * width + nx] != 0 {
                        any_on = true;
                        break 'win;
                    }
                }
            }
            if any_on {
                out[y * width + x] = 255;
            }
        }
    }
    out
}

/// `3×3` morphological opening (`erode -> dilate`) removing isolated salt noise.
#[must_use]
pub fn morph_open_3x3(mask: &[u8], width: usize, height: usize) -> Vec<u8> {
    let eroded = morph_erode_3x3(mask, width, height);
    morph_dilate_3x3(&eroded, width, height)
}

/// `3×3` morphological closing (`dilate -> erode`) bridging 1-pixel glyph gaps.
#[must_use]
pub fn morph_close_3x3(mask: &[u8], width: usize, height: usize) -> Vec<u8> {
    let dilated = morph_dilate_3x3(mask, width, height);
    morph_erode_3x3(&dilated, width, height)
}

/// Bilinear resampling of a single-channel `u8` plane across `minecraft-gui` / DPI scales.
#[must_use]
pub fn resample_bilinear_u8(
    src: &[u8],
    src_w: usize,
    src_h: usize,
    dst_w: usize,
    dst_h: usize,
) -> Vec<u8> {
    if src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 || src.len() != src_w * src_h {
        return Vec::new();
    }
    let mut dst = vec![0u8; dst_w * dst_h];
    for dy in 0..dst_h {
        let sy = ((dy as f32 + 0.5) * (src_h as f32) / (dst_h as f32) - 0.5)
            .clamp(0.0, (src_h - 1) as f32);
        let y0 = sy.floor() as usize;
        let y1 = (y0 + 1).min(src_h - 1);
        let fy = sy - (y0 as f32);
        for dx in 0..dst_w {
            let sx = ((dx as f32 + 0.5) * (src_w as f32) / (dst_w as f32) - 0.5)
                .clamp(0.0, (src_w - 1) as f32);
            let x0 = sx.floor() as usize;
            let x1 = (x0 + 1).min(src_w - 1);
            let fx = sx - (x0 as f32);

            let p00 = f32::from(src[y0 * src_w + x0]);
            let p10 = f32::from(src[y0 * src_w + x1]);
            let p01 = f32::from(src[y1 * src_w + x0]);
            let p11 = f32::from(src[y1 * src_w + x1]);

            let top = p00 * (1.0 - fx) + p10 * fx;
            let bot = p01 * (1.0 - fx) + p11 * fx;
            let val = (top * (1.0 - fy) + bot * fy).round().clamp(0.0, 255.0) as u8;
            dst[dy * dst_w + dx] = val;
        }
    }
    dst
}

/// Pure-Rust IEEE-754 binary16 (`f16`) to `f32` decoder for WGC HDR `RGBA16Float` frames.
#[must_use]
pub fn decode_f16_to_f32(bits: u16) -> f32 {
    let sign = u32::from(bits >> 15) << 31;
    let exp = u32::from((bits >> 10) & 0x1F);
    let mant = u32::from(bits & 0x03FF);

    let f_bits = if exp == 0 {
        if mant == 0 {
            sign
        } else {
            let mut m = mant;
            let mut e = 127u32 - 14;
            while (m & 0x0400) == 0 {
                m <<= 1;
                e -= 1;
            }
            m &= 0x03FF;
            sign | (e << 23) | (m << 13)
        }
    } else if exp == 31 {
        sign | 0x7F80_0000 | (mant << 13)
    } else {
        let e = exp + (127 - 15);
        sign | (e << 23) | (mant << 13)
    };
    f32::from_bits(f_bits)
}

/// Encodes non-negative `f32` values in `[0.0, 65504.0]` into IEEE-754 binary16 (`u16`) for synthetic HDR fixtures.
#[must_use]
pub fn encode_f32_to_f16(val: f32) -> u16 {
    if !val.is_finite() || val <= 0.0 {
        return 0;
    }
    let clamped = val.min(65504.0);
    let bits = clamped.to_bits();
    let exp = ((bits >> 23) & 0xFF) as i32 - 127 + 15;
    if exp <= 0 {
        return 0;
    }
    if exp >= 31 {
        return 0x7BFF;
    }
    let mant = (bits >> 13) & 0x03FF;
    ((exp as u16) << 10) | (mant as u16)
}

/// Reinhard + sRGB gamma tonemapper converting WGC `RGBA16Float` (`4 * u16` per pixel, scRGB linear)
/// to canonical `BGRA8` (`PROP-WIN-EDGE-01` / `ROADMAP` O2.2).
#[must_use]
pub fn tonemap_fp16_rgba_to_bgra8(rgba16: &[u16], exposure: f32) -> Vec<u8> {
    let exp_gain = if exposure.is_finite() && exposure > 0.0 {
        exposure
    } else {
        1.0
    };
    let mut bgra = Vec::with_capacity(rgba16.len());
    for px in rgba16.as_chunks::<4>().0 {
        let r_lin = (decode_f16_to_f32(px[0]).max(0.0)) * exp_gain;
        let g_lin = (decode_f16_to_f32(px[1]).max(0.0)) * exp_gain;
        let b_lin = (decode_f16_to_f32(px[2]).max(0.0)) * exp_gain;
        let a_lin = decode_f16_to_f32(px[3]).clamp(0.0, 1.0);

        let map_chan = |c: f32| -> u8 {
            let mapped = c / (1.0 + c);
            let srgb = mapped.powf(1.0 / 2.2);
            (srgb * 255.0).round().clamp(0.0, 255.0) as u8
        };
        bgra.push(map_chan(b_lin));
        bgra.push(map_chan(g_lin));
        bgra.push(map_chan(r_lin));
        bgra.push(a_chan_u8(a_lin));
    }
    bgra
}

fn a_chan_u8(a_lin: f32) -> u8 {
    (a_lin * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Computes binary mask Intersection-over-Union (`[0.0, 1.0]`).
#[must_use]
pub fn binary_mask_iou(a: &[u8], b: &[u8]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let mut inter = 0u64;
    let mut union = 0u64;
    for (&va, &vb) in a.iter().zip(b.iter()) {
        let on_a = va > 0;
        let on_b = vb > 0;
        if on_a && on_b {
            inter += 1;
        }
        if on_a || on_b {
            union += 1;
        }
    }
    if union == 0 {
        1.0
    } else {
        (inter as f32) / (union as f32)
    }
}

/// Runs the full `ROADMAP` O2.2 synthetic perturbation suite across GUI scales `1x..4x`,
/// `±40%` brightness/gamma lighting shifts, `FP16 -> BGRA8` HDR tonemapping, and
/// `StuckHighTexture` vs. `LowTextureUncertain` optical-flow separation.
pub fn run_synthetic_perturbation_suite() -> Result<PerturbationSuiteReport, String> {
    let base_w = 32usize;
    let base_h = 16usize;
    // Canonical HUD bar / glyph ROI pattern (bright bar + icon box on dark HUD plate).
    let mut canonical = vec![24u8; base_w * base_h];
    for y in 4..12 {
        for x in 4..24 {
            canonical[y * base_w + x] = 220;
        }
    }
    let canonical_norm = normalize_roi_luma_contrast(&canonical, 16);
    let canonical_mask = morph_open_3x3(
        &threshold_binary_u8(&canonical_norm, otsu_threshold_u8(&canonical_norm)),
        base_w,
        base_h,
    );

    let mut min_iou = 1.0_f32;
    // Perturb across `minecraft-gui` scales 1x, 2x, 3x, 4x and brightness factors 0.6x, 1.0x, 1.4x + salt noise.
    for scale in [1usize, 2, 3, 4] {
        for &(gain, bias) in &[
            (0.60_f32, 8.0_f32),
            (1.0_f32, 0.0_f32),
            (1.35_f32, 20.0_f32),
        ] {
            let sw = base_w * scale;
            let sh = base_h * scale;
            let mut scaled = resample_bilinear_u8(&canonical, base_w, base_h, sw, sh);
            for (idx, px) in scaled.iter_mut().enumerate() {
                let lit = (f32::from(*px) * gain + bias).round().clamp(0.0, 255.0) as u8;
                *px = lit;
                // Inject deterministic isolated single-pixel noise outside the bar on larger scales.
                if scale >= 2 && idx == 0 {
                    *px = 250;
                }
            }
            let back = resample_bilinear_u8(&scaled, sw, sh, base_w, base_h);
            let norm = normalize_roi_luma_contrast(&back, 16);
            let mask = morph_close_3x3(
                &morph_open_3x3(
                    &threshold_binary_u8(&norm, otsu_threshold_u8(&norm)),
                    base_w,
                    base_h,
                ),
                base_w,
                base_h,
            );
            let iou = binary_mask_iou(&canonical_mask, &mask);
            min_iou = min_iou.min(iou);
        }
    }

    // HDR FP16 -> BGRA8 tonemap check: bright scRGB 4.0 nits-scaled highlight clamps cleanly into [0, 255].
    let hdr_px = [
        encode_f32_to_f16(4.0),
        encode_f32_to_f16(1.0),
        encode_f32_to_f16(0.25),
        encode_f32_to_f16(1.0),
    ];
    let bgra = tonemap_fp16_rgba_to_bgra8(&hdr_px, 1.0);
    // Expected Reinhard + 1/2.2 sRGB: R(4/5)^0.4545≈230, G(1/2)^0.4545≈186, B(0.2)^0.4545≈123, A=255.
    let max_hdr_delta = [
        bgra[2].abs_diff(230),
        bgra[1].abs_diff(186),
        bgra[0].abs_diff(123),
        bgra[3].abs_diff(255),
    ]
    .into_iter()
    .max()
    .unwrap_or(0);

    // Optical-flow stagnation separation: rich checkerboard texture with 0 motion vs. uniform fog.
    let fw = 48u32;
    let fh = 48u32;
    let mut textured = vec![0.0_f32; (fw * fh) as usize];
    for y in 0..fh {
        for x in 0..fw {
            let block = ((x / 6) + (y / 6)) % 2 == 0;
            textured[(y * fw + x) as usize] = if block { 0.85 } else { 0.15 };
        }
    }
    let (_, textured_stuck_class) = classify_luma_flow(&textured, &textured, fw, fh, 0.5, 4)?;
    let flat_fog = vec![0.50_f32; (fw * fh) as usize];
    let (_, flat_fog_class) = classify_luma_flow(&flat_fog, &flat_fog, fw, fh, 0.5, 4)?;

    Ok(PerturbationSuiteReport {
        min_mask_iou: min_iou,
        max_hdr_tonemap_channel_delta: max_hdr_delta,
        textured_stuck_class,
        flat_fog_class,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthetic_perturbation_suite_holds_across_gui_scales_lighting_hdr_and_flow_classes() {
        let report = run_synthetic_perturbation_suite().expect("perturbation suite");
        assert!(
            report.min_mask_iou >= 0.85,
            "expected IoU >= 0.85 across 1x..4x GUI scales & lighting shifts, got {}",
            report.min_mask_iou
        );
        assert!(
            report.max_hdr_tonemap_channel_delta <= 2,
            "HDR tonemap channel delta too large: {}",
            report.max_hdr_tonemap_channel_delta
        );
        assert_eq!(
            report.textured_stuck_class,
            FlowMotionClass::StuckHighTexture
        );
        assert_eq!(report.flat_fog_class, FlowMotionClass::LowTextureUncertain);
    }
}
