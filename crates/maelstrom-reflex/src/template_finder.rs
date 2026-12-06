//! `template_finder`: Zero-GC multi-scale ZNCC template matching and IOU/velocity
//! entity tracklet tracking over raw BGRA pixel buffers.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "reflex.vision.template-match",
        inputs: &["bgra-frame", "template"],
        outputs: &["matches", "tracklets"],
        subscribes: &[maelstrom_core::data_service::DataTopic::Context],
        publishes: &[],
    }],
    calls: &[],
};

use fast_image_resize as fr;
use std::collections::HashMap;

pub const DEFAULT_SCALES: [f64; 7] = [0.65, 0.75, 0.85, 1.0, 1.15, 1.25, 1.40];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TemplateMatch {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
    pub scale: f64,
    pub confidence: f64,
}

#[inline]
pub fn bgra_to_luma(bgra: &[u8], width: usize, height: usize) -> Vec<f32> {
    let mut luma = vec![0.0f32; width * height];
    for (i, px) in bgra.chunks_exact(4).take(width * height).enumerate() {
        luma[i] = 0.114f32 * px[0] as f32 + 0.587f32 * px[1] as f32 + 0.299f32 * px[2] as f32;
    }
    luma
}

fn resize_luma_bilinear(
    src: &[f32],
    src_w: usize,
    src_h: usize,
    dst_w: usize,
    dst_h: usize,
) -> Vec<f32> {
    let mut src_u8: Vec<u8> = src
        .iter()
        .map(|&v| v.clamp(0.0, 255.0).round() as u8)
        .collect();
    if let Ok(src_img) =
        fr::images::Image::from_slice_u8(src_w as u32, src_h as u32, &mut src_u8, fr::PixelType::U8)
    {
        let mut dst_img = fr::images::Image::new(dst_w as u32, dst_h as u32, fr::PixelType::U8);
        let mut resizer = fr::Resizer::new();
        let options = fr::ResizeOptions::new()
            .resize_alg(fr::ResizeAlg::Convolution(fr::FilterType::Bilinear));
        if resizer.resize(&src_img, &mut dst_img, &options).is_ok() {
            return dst_img.buffer().iter().map(|&b| b as f32).collect();
        }
    }

    let mut dst = vec![0.0f32; dst_w * dst_h];
    let scale_x = src_w as f32 / dst_w as f32;
    let scale_y = src_h as f32 / dst_h as f32;

    for dy in 0..dst_h {
        let sy = ((dy as f32 + 0.5) * scale_y - 0.5).clamp(0.0, (src_h - 1) as f32);
        let y0 = sy.floor() as usize;
        let y1 = (y0 + 1).min(src_h - 1);
        let wy = sy - y0 as f32;

        for dx in 0..dst_w {
            let sx = ((dx as f32 + 0.5) * scale_x - 0.5).clamp(0.0, (src_w - 1) as f32);
            let x0 = sx.floor() as usize;
            let x1 = (x0 + 1).min(src_w - 1);
            let wx = sx - x0 as f32;

            let v00 = src[y0 * src_w + x0];
            let v10 = src[y0 * src_w + x1];
            let v01 = src[y1 * src_w + x0];
            let v11 = src[y1 * src_w + x1];

            let top = v00 + (v10 - v00) * wx;
            let bot = v01 + (v11 - v01) * wx;
            dst[dy * dst_w + dx] = top + (bot - top) * wy;
        }
    }
    dst
}

fn template_stats(tpl: &[f32]) -> Option<(f64, f64)> {
    if tpl.is_empty() {
        return None;
    }
    let sum: f64 = tpl.iter().map(|&v| v as f64).sum();
    let mean = sum / tpl.len() as f64;
    let sq: f64 = tpl
        .iter()
        .map(|&v| {
            let d = v as f64 - mean;
            d * d
        })
        .sum();
    let std = sq.sqrt();
    if std < 1e-3 {
        None
    } else {
        Some((mean, std))
    }
}

#[allow(clippy::too_many_arguments)]
fn compute_zncc(
    frame: &[f32],
    f_w: usize,
    off_x: usize,
    off_y: usize,
    tpl: &[f32],
    t_w: usize,
    t_h: usize,
    tpl_mean: f64,
    tpl_std: f64,
    stride: usize,
) -> f64 {
    let mut f_sum = 0.0f64;
    let mut count = 0usize;
    let mut ty = 0;
    while ty < t_h {
        let f_row = (off_y + ty) * f_w + off_x;
        let mut tx = 0;
        while tx < t_w {
            f_sum += frame[f_row + tx] as f64;
            count += 1;
            tx += stride;
        }
        ty += stride;
    }
    if count == 0 {
        return -1.0;
    }
    let f_mean = f_sum / count as f64;

    let (mut num, mut f_sq, mut t_sq) = (0.0f64, 0.0f64, 0.0f64);
    ty = 0;
    while ty < t_h {
        let f_row = (off_y + ty) * f_w + off_x;
        let t_row = ty * t_w;
        let mut tx = 0;
        while tx < t_w {
            let fd = frame[f_row + tx] as f64 - f_mean;
            let td = tpl[t_row + tx] as f64 - tpl_mean;
            num += fd * td;
            f_sq += fd * fd;
            t_sq += td * td;
            tx += stride;
        }
        ty += stride;
    }
    let denom = if stride == 1 {
        f_sq.sqrt() * tpl_std
    } else {
        (f_sq * t_sq).sqrt()
    };
    if denom < 1e-6 {
        -1.0
    } else {
        num / denom
    }
}

/// Multi-scale coarse-to-fine ZNCC template search over raw BGRA frame & template slices.
pub fn find_template_bgra(
    frame_bgra: &[u8],
    frame_w: usize,
    frame_h: usize,
    tpl_bgra: &[u8],
    tpl_w: usize,
    tpl_h: usize,
    scales: &[f64],
    min_confidence: f64,
) -> Option<TemplateMatch> {
    if frame_w < 4
        || frame_h < 4
        || tpl_w < 4
        || tpl_h < 4
        || frame_bgra.len() < frame_w * frame_h * 4
        || tpl_bgra.len() < tpl_w * tpl_h * 4
    {
        return None;
    }
    let frame_luma = bgra_to_luma(frame_bgra, frame_w, frame_h);
    let tpl_base_luma = bgra_to_luma(tpl_bgra, tpl_w, tpl_h);
    let scale_list = if scales.is_empty() {
        &DEFAULT_SCALES[..]
    } else {
        scales
    };

    let mut best: Option<TemplateMatch> = None;

    for &scale in scale_list {
        if scale <= 0.0 {
            continue;
        }
        let t_w = ((tpl_w as f64) * scale).round().max(4.0) as usize;
        let t_h = ((tpl_h as f64) * scale).round().max(4.0) as usize;
        if t_w > frame_w || t_h > frame_h {
            continue;
        }
        let tpl_luma = if t_w == tpl_w && t_h == tpl_h {
            tpl_base_luma.clone()
        } else {
            resize_luma_bilinear(&tpl_base_luma, tpl_w, tpl_h, t_w, t_h)
        };
        let Some((tpl_mean, tpl_std)) = template_stats(&tpl_luma) else {
            continue;
        };

        let coarse_step = if t_w.min(t_h) >= 24 { 3 } else { 2 };
        let mut best_coarse = f64::NEG_INFINITY;
        let (mut best_cx, mut best_cy) = (0usize, 0usize);

        let mut y = 0;
        while y <= frame_h - t_h {
            let mut x = 0;
            while x <= frame_w - t_w {
                let score = compute_zncc(
                    &frame_luma,
                    frame_w,
                    x,
                    y,
                    &tpl_luma,
                    t_w,
                    t_h,
                    tpl_mean,
                    tpl_std,
                    coarse_step,
                );
                if score > best_coarse {
                    best_coarse = score;
                    best_cx = x;
                    best_cy = y;
                }
                x += coarse_step;
            }
            y += coarse_step;
        }

        if best_coarse < min_confidence - 0.15 {
            continue;
        }

        let min_x = best_cx.saturating_sub(coarse_step);
        let max_x = (best_cx + coarse_step).min(frame_w - t_w);
        let min_y = best_cy.saturating_sub(coarse_step);
        let max_y = (best_cy + coarse_step).min(frame_h - t_h);

        for ry in min_y..=max_y {
            for rx in min_x..=max_x {
                let score = compute_zncc(
                    &frame_luma,
                    frame_w,
                    rx,
                    ry,
                    &tpl_luma,
                    t_w,
                    t_h,
                    tpl_mean,
                    tpl_std,
                    1,
                );
                if score >= min_confidence && best.is_none_or(|b| score > b.confidence) {
                    best = Some(TemplateMatch {
                        x: rx,
                        y: ry,
                        width: t_w,
                        height: t_h,
                        scale,
                        confidence: score,
                    });
                }
            }
        }
    }

    best
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelRect {
    pub left: usize,
    pub top: usize,
    pub right: usize,
    pub bottom: usize,
}

impl PixelRect {
    pub fn width(self) -> usize {
        self.right.saturating_sub(self.left)
    }
    pub fn height(self) -> usize {
        self.bottom.saturating_sub(self.top)
    }
}

/// Find bounded four-connected regions in BGRA pixels. Acceptance receives sampled dimensions and area.
pub fn connected_pixel_regions(
    frame_bgra: &[u8],
    width: usize,
    height: usize,
    matches_interior: impl Fn(u8, u8, u8, u8) -> bool,
    accept: impl Fn(usize, usize, usize) -> bool,
) -> Vec<PixelRect> {
    if width == 0
        || height == 0
        || width
            .checked_mul(height)
            .and_then(|n| n.checked_mul(4))
            .is_none_or(|n| n > frame_bgra.len())
    {
        return Vec::new();
    }
    let step = (width + 959) / 960;
    let w = (width + step - 1) / step;
    let h = (height + step - 1) / step;
    let mut mask = vec![false; w * h];
    for y in 0..h {
        let sy = y * step;
        for x in 0..w {
            let idx = (sy * width + x * step) * 4;
            mask[y * w + x] = matches_interior(
                frame_bgra[idx],
                frame_bgra[idx + 1],
                frame_bgra[idx + 2],
                frame_bgra[idx + 3],
            );
        }
    }

    let mut boxes = Vec::new();
    let mut queue = Vec::new();
    for i in 0..mask.len() {
        if !mask[i] {
            continue;
        }
        mask[i] = false;
        queue.clear();
        queue.push(i);
        let (mut left, mut top, mut right, mut bottom, mut count) = (w, h, 0, 0, 0usize);
        let mut head = 0;
        while head < queue.len() {
            let n = queue[head];
            head += 1;
            let (x, y) = (n % w, n / w);
            left = left.min(x);
            right = right.max(x);
            top = top.min(y);
            bottom = bottom.max(y);
            count += 1;
            if x > 0 && mask[n - 1] {
                mask[n - 1] = false;
                queue.push(n - 1);
            }
            if x + 1 < w && mask[n + 1] {
                mask[n + 1] = false;
                queue.push(n + 1);
            }
            if y > 0 && mask[n - w] {
                mask[n - w] = false;
                queue.push(n - w);
            }
            if y + 1 < h && mask[n + w] {
                mask[n + w] = false;
                queue.push(n + w);
            }
        }
        let bw = right - left + 1;
        let bh = bottom - top + 1;
        if accept(bw, bh, count) {
            boxes.push(PixelRect {
                left: left * step,
                top: top * step,
                right: ((right + 1) * step).min(width),
                bottom: ((bottom + 1) * step).min(height),
            });
        }
    }

    boxes
}

/// Zero-GDI connected-component button-row locator over raw BGRA frame slices.
/// The predicate receives pixels in the same B, G, R, A order as the frame.
pub fn find_button_rows_bgra<F>(
    frame_bgra: &[u8],
    width: usize,
    height: usize,
    button_count: usize,
    matches_interior: F,
) -> Vec<Vec<PixelRect>>
where
    F: Fn(u8, u8, u8, u8) -> bool,
{
    if !(2..=16).contains(&button_count) || width < 4 || height < 4 {
        return Vec::new();
    }
    let boxes = connected_pixel_regions(
        frame_bgra,
        width,
        height,
        matches_interior,
        |bw, bh, count| {
            bh >= 3 && bw >= 2 * bh && bw <= 9 * bh && count as f64 >= (bw * bh) as f64 * 0.55
        },
    );
    let mut rows = Vec::new();
    for &first in &boxes {
        let mut row: Vec<PixelRect> = boxes
            .iter()
            .copied()
            .filter(|r| {
                r.left >= first.left
                    && r.right <= first.left + first.width() * (button_count + 1)
                    && r.top.abs_diff(first.top) <= first.height() / 3
                    && r.width().abs_diff(first.width()) <= first.width() / 4
                    && r.height().abs_diff(first.height()) <= first.height() / 3
            })
            .collect();
        row.sort_by_key(|r| r.left);
        if row.len() == button_count
            && row
                .windows(2)
                .all(|p| p[1].left >= p[0].right && p[1].left - p[0].right < first.width() / 2)
        {
            rows.push(row);
        }
    }
    rows
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NormRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl NormRect {
    pub fn center(self) -> (f32, f32) {
        (self.x + self.width * 0.5, self.y + self.height * 0.5)
    }

    pub fn iou(self, other: Self) -> f32 {
        let x0 = self.x.max(other.x);
        let y0 = self.y.max(other.y);
        let x1 = (self.x + self.width).min(other.x + other.width);
        let y1 = (self.y + self.height).min(other.y + other.height);
        let iw = (x1 - x0).max(0.0);
        let ih = (y1 - y0).max(0.0);
        let inter = iw * ih;
        if inter <= 0.0 {
            return 0.0;
        }
        let union = self.width * self.height + other.width * other.height - inter;
        if union > 0.0 {
            inter / union
        } else {
            0.0
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct EntityTracklet {
    pub track_id: String,
    pub label: String,
    pub bounds: NormRect,
    pub vx: f32,
    pub vy: f32,
    pub confidence: f64,
    pub last_seen_ms: f64,
    pub hit_count: u32,
}

impl EntityTracklet {
    pub fn predict_center(&self, horizon_ms: f64) -> (f32, f32) {
        let (cx, cy) = self.bounds.center();
        let dt_sec = horizon_ms.clamp(0.0, 2000.0) as f32 / 1000.0;
        (
            (cx + self.vx * dt_sec).clamp(0.0, 1.0),
            (cy + self.vy * dt_sec).clamp(0.0, 1.0),
        )
    }
}

#[derive(Debug, Default)]
pub struct EntityTrackletRegistry {
    tracks: HashMap<String, EntityTracklet>,
    next_id: u64,
}

impl EntityTrackletRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn update(
        &mut self,
        label: &str,
        bounds: NormRect,
        confidence: f64,
        observed_ms: f64,
    ) -> EntityTracklet {
        let (cx, cy) = bounds.center();
        let mut best_id: Option<String> = None;
        let mut best_score = 0.0f32;

        for (id, existing) in &self.tracks {
            if !existing.label.eq_ignore_ascii_case(label) {
                continue;
            }
            let iou = existing.bounds.iou(bounds);
            let (ex, ey) = existing.bounds.center();
            let dist = ((ex - cx).powi(2) + (ey - cy).powi(2)).sqrt();
            let score = if iou > 0.0 {
                iou + 1.0
            } else if dist < 0.15 {
                0.15 - dist
            } else {
                0.0
            };
            if score > best_score {
                best_score = score;
                best_id = Some(id.clone());
            }
        }

        if let Some((id, prev)) =
            best_id.and_then(|id| self.tracks.get(&id).cloned().map(|p| (id, p)))
        {
            let dt_sec = ((observed_ms - prev.last_seen_ms).max(1.0) / 1000.0) as f32;
            let (px, py) = prev.bounds.center();
            let vx = (cx - px) / dt_sec;
            let vy = (cy - py) / dt_sec;
            let (svx, svy) = if prev.hit_count == 1 {
                (vx, vy)
            } else {
                (0.5 * prev.vx + 0.5 * vx, 0.5 * prev.vy + 0.5 * vy)
            };
            let updated = EntityTracklet {
                track_id: id.clone(),
                label: prev.label.clone(),
                bounds,
                vx: svx,
                vy: svy,
                confidence,
                last_seen_ms: observed_ms,
                hit_count: prev.hit_count + 1,
            };
            self.tracks.insert(id, updated.clone());
            updated
        } else {
            self.next_id += 1;
            let id = format!("{}-{}", label.to_ascii_lowercase(), self.next_id);
            let created = EntityTracklet {
                track_id: id.clone(),
                label: label.to_string(),
                bounds,
                vx: 0.0,
                vy: 0.0,
                confidence,
                last_seen_ms: observed_ms,
                hit_count: 1,
            };
            self.tracks.insert(id, created.clone());
            created
        }
    }

    pub fn len(&self) -> usize {
        self.tracks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set_pixel(buf: &mut [u8], w: usize, x: usize, y: usize, b: u8, g: u8, r: u8) {
        let idx = (y * w + x) * 4;
        buf[idx] = b;
        buf[idx + 1] = g;
        buf[idx + 2] = r;
        buf[idx + 3] = 255;
    }

    #[test]
    fn finds_moved_and_scaled_template_in_bgra_frame() {
        let (tw, th) = (16usize, 8usize);
        let mut tpl = vec![20u8; tw * th * 4];
        for y in 2..6 {
            for x in 3..13 {
                set_pixel(&mut tpl, tw, x, y, 0, 215, 255);
            }
        }

        let (fw, fh) = (160usize, 90usize);
        let mut frame = vec![15u8; fw * fh * 4];
        // Draw 1.25x scaled copy (20x10) at (90, 50)
        for y in 0..10 {
            for x in 0..20 {
                if (2..8).contains(&y) && (4..16).contains(&x) {
                    set_pixel(&mut frame, fw, 90 + x, 50 + y, 0, 215, 255);
                } else {
                    set_pixel(&mut frame, fw, 90 + x, 50 + y, 20, 20, 20);
                }
            }
        }

        let hit = find_template_bgra(&frame, fw, fh, &tpl, tw, th, &[], 0.85)
            .expect("should find scaled template");
        assert!((hit.scale - 1.25).abs() < 0.01);
        assert!((88..=92).contains(&hit.x));
        assert!((48..=52).contains(&hit.y));
        assert!(hit.confidence >= 0.85);
    }

    #[test]
    fn locates_uniform_button_rows_in_bgra_frame() {
        let (fw, fh) = (80usize, 40usize);
        let mut frame = vec![0u8; fw * fh * 4];
        for left in [10usize, 26, 42] {
            for y in 8..14 {
                for x in left..left + 12 {
                    set_pixel(&mut frame, fw, x, y, 0, 0, 220);
                }
            }
        }

        let rows = find_button_rows_bgra(&frame, fw, fh, 3, |b, g, r, a| {
            a == 255 && r > 200 && g < 40 && b < 40
        });
        assert_eq!(
            vec![
                PixelRect {
                    left: 10,
                    top: 8,
                    right: 22,
                    bottom: 14
                },
                PixelRect {
                    left: 26,
                    top: 8,
                    right: 38,
                    bottom: 14
                },
                PixelRect {
                    left: 42,
                    top: 8,
                    right: 54,
                    bottom: 14
                },
            ],
            rows[0]
        );
        assert_eq!(1, rows.len());
    }

    #[test]
    fn button_row_locator_rejects_unsupported_inputs() {
        let frame = vec![0u8; 80 * 40 * 4];
        let match_red = |b: u8, g: u8, r: u8, a: u8| a == 255 && r > 200 && g < 40 && b < 40;
        assert!(find_button_rows_bgra(&frame, 80, 40, 1, match_red).is_empty());
        assert!(find_button_rows_bgra(&frame, 80, 40, 17, match_red).is_empty());
        assert!(find_button_rows_bgra(&frame, 3, 40, 3, match_red).is_empty());
        assert!(find_button_rows_bgra(&frame[..100], 80, 40, 3, match_red).is_empty());
    }

    #[test]
    fn tracklet_registry_computes_velocity_and_predicts() {
        let mut reg = EntityTrackletRegistry::new();
        let t1 = reg.update(
            "lost-soul",
            NormRect {
                x: 0.20,
                y: 0.40,
                width: 0.08,
                height: 0.12,
            },
            0.92,
            0.0,
        );
        assert_eq!(t1.hit_count, 1);

        let t2 = reg.update(
            "lost-soul",
            NormRect {
                x: 0.30,
                y: 0.40,
                width: 0.08,
                height: 0.12,
            },
            0.95,
            500.0,
        );
        assert_eq!(t2.track_id, t1.track_id);
        assert_eq!(t2.hit_count, 2);
        assert!((t2.vx - 0.20).abs() < 0.02);

        let (px, _) = t2.predict_center(500.0);
        assert!((px - 0.44).abs() < 0.02);
    }
}
