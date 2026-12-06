#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `quest_arrow_detector`: Pure-Rust Wizard101 Quest Helper visual arrow candidate detector
//! (`PROP-W101-FETCH-QUEST-LOOP-01`, Slice F2 — porting
//! `ProjectMaelstrom/ProjectMaelstrom/Utilities/W101QuestGuidanceFacts.cs::W101QuestArrowVisual`).
//!
//! # Component Ownership & Safety Invariants
//! - **Candidate Visual Fact Only (`Facts != Authority != Actions`):** Detects a yellow 7-vertex
//!   arrow silhouette inside the lower-center HUD crop and returns a **relative screen angle**
//!   in radians (`clockwise from up`, `[-pi, pi]`). Converting a screen angle to a world bearing
//!   is a separate calibrated step; this detector never emits steering commands or world headings.
//! - **Geometry & HSV Thresholds Taken From the C# Detector:** contour tracing and
//!   simplification are local code, not OpenCV, and every 4-connected blob is considered (C#
//!   reads external contours only). Tested on synthetic frames; parity on recorded frames has
//!   not been shown.
//!   - Crop region: `x in [0.455, 0.545]`, `y in [0.860, 0.935]` (rejects crops `< 10 px` wide/tall).
//!   - OpenCV 8-bit HSV yellow mask: `H in [20, 40]`, `S in [125, 255]`, `V in [65, 255]`.
//!   - Contour area fraction strictly in `(0.07, 0.45)` of the crop rectangle.
//!   - Closed Douglas-Peucker simplification (`epsilon = 0.023 * perimeter`) yielding exactly `7`
//!     vertices with `2` reflex neck notches spaced `4` indices apart cyclically.
//! - **Fail-Closed Ambiguity & Freshness:** Zero matches, non-arrow yellow blobs, multiple arrow
//!   candidates, malformed buffers, or stale/non-monotonic timestamps ALWAYS fail closed without
//!   emitting a stale or guessed bearing. Zero ambient clocks (`observed_ms` is caller-injected).

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "reflex.vision.quest-arrow",
        inputs: &["crop", "ocr-text"],
        outputs: &["arrow-candidate", "distance"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

use std::collections::VecDeque;
use std::f64::consts::PI;

/// Default lower-center crop left fraction matching `W101QuestGuidanceFacts.cs` (`0.455`).
pub const DEFAULT_CROP_LEFT: f64 = 0.455;
/// Default lower-center crop top fraction matching `W101QuestGuidanceFacts.cs` (`0.86`).
pub const DEFAULT_CROP_TOP: f64 = 0.86;
/// Default lower-center crop right fraction matching `W101QuestGuidanceFacts.cs` (`0.545`).
pub const DEFAULT_CROP_RIGHT: f64 = 0.545;
/// Default lower-center crop bottom fraction matching `W101QuestGuidanceFacts.cs` (`0.935`).
pub const DEFAULT_CROP_BOTTOM: f64 = 0.935;

/// Minimum crop dimension in pixels (`10 px`), matching `W101QuestGuidanceFacts.cs`.
pub const MIN_CROP_DIM_PX: usize = 10;

/// Minimum contour area fraction of crop area (`> 0.07`), matching `W101QuestGuidanceFacts.cs`.
pub const MIN_CONTOUR_AREA_FRACTION: f64 = 0.07;
/// Maximum contour area fraction of crop area (`< 0.45`), matching `W101QuestGuidanceFacts.cs`.
pub const MAX_CONTOUR_AREA_FRACTION: f64 = 0.45;
/// Closed Douglas-Peucker epsilon as a fraction of contour arc length (`0.023`), matching C#.
pub const APPROX_POLY_EPSILON_FACTOR: f64 = 0.023;

/// OpenCV 8-bit HSV lower/upper yellow bounds matching `new Hsv(20, 125, 65)..=new Hsv(40, 255, 255)`.
pub const YELLOW_H_MIN: u8 = 20;
/// Upper yellow hue bound (OpenCV `0..=179` scale).
pub const YELLOW_H_MAX: u8 = 40;
/// Lower yellow saturation bound (`0..=255`).
pub const YELLOW_S_MIN: u8 = 125;
/// Lower yellow value/brightness bound (`0..=255`).
pub const YELLOW_V_MIN: u8 = 65;

/// Default maximum visual arrow staleness relative to observed state (`2,000 ms`), matching C#.
pub const DEFAULT_MAX_ARROW_STALENESS_MS: u64 = 2_000;

/// Maximum valid quest-guide distance value (`999,999`), matching C# `0..=999999`.
pub const MAX_GUIDE_DISTANCE: u32 = 999_999;

/// Pixel bounding box inside the crop rectangle (useful for downstream distance OCR crops).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CropBoundingBox {
    /// Left coordinate relative to the crop origin (`px`).
    pub x: usize,
    /// Top coordinate relative to the crop origin (`px`).
    pub y: usize,
    /// Width of bounding box (`px`).
    pub width: usize,
    /// Height of bounding box (`px`).
    pub height: usize,
}

/// Visual candidate produced by [`detect_quest_arrow_candidate`].
///
/// Always represents a **relative screen direction** (`clockwise from up`, `[-pi, pi]`), NEVER a
/// calibrated world bearing or steering authorization.
#[derive(Debug, Clone, PartialEq)]
pub struct QuestArrowCandidate {
    /// Caller-supplied frame capture timestamp in milliseconds.
    pub observed_ms: u64,
    /// Relative screen direction in radians, clockwise from up (`0.0 = up`, `+pi/2 = right`).
    pub screen_radians: f64,
    /// Contour area divided by crop rectangle area (guaranteed strictly inside `(0.07, 0.45)`).
    pub area_fraction: f64,
    /// Bounding box of the detected arrow contour inside the crop region.
    pub bounding_box: CropBoundingBox,
    /// Optional distance text parsed separately by an OCR pass (always `None` from geometry alone).
    pub ocr_distance: Option<u32>,
    /// Always `false`: explicitly marks that this value is a screen-space candidate, not a world bearing.
    pub is_world_bearing: bool,
}

/// Explicit machine-readable rejection reason when no unambiguous arrow candidate is detected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArrowRejectionReason {
    /// Frame dimensions are zero or BGRA byte buffer is shorter than `width * height * 4`.
    InvalidFrameBuffer,
    /// Scaled lower-center crop is smaller than `10×10` pixels (wrong scale or tiny window).
    CropTooSmall,
    /// No yellow connected contour passed the area-fraction and 7-vertex arrow geometry gates.
    NoValidArrowContour,
    /// More than one contour (or vertex orientation) matched an arrow silhouette; withheld fail-closed.
    AmbiguousMultipleArrows,
}

/// Outcome of [`detect_quest_arrow_candidate`].
#[derive(Debug, Clone, PartialEq)]
pub enum QuestArrowDetection {
    /// One unambiguous visual arrow candidate detected.
    Candidate(QuestArrowCandidate),
    /// Detection rejected fail-closed with an explicit reason and diagnostic contour counts.
    Rejected {
        /// Machine-readable reason why no candidate was emitted.
        reason: ArrowRejectionReason,
        /// Number of yellow connected components inspected inside the crop.
        contours_inspected: usize,
    },
}

/// Outcome of [`validate_arrow_freshness`].
#[derive(Debug, Clone, PartialEq)]
pub enum ArrowFreshnessVerdict {
    /// Visual arrow candidate is fresh and within valid angular bounds.
    Fresh {
        /// Validated screen angle in radians (`[-pi, pi]`).
        screen_radians: f64,
        /// Age in milliseconds (`observed_ms - states_observed_ms`).
        age_ms: u64,
    },
    /// Arrow candidate is stale, non-monotonic, or non-finite; treated as Unknown fail-closed.
    UnknownStale {
        /// Human-readable reason explaining why the candidate was rejected.
        reason: String,
    },
}

/// Converts one BGR pixel to OpenCV 8-bit HSV `(H: 0..=179, S: 0..=255, V: 0..=255)`.
#[must_use]
pub fn bgr_to_opencv_hsv(b: u8, g: u8, r: u8) -> (u8, u8, u8) {
    let max_c = r.max(g).max(b);
    let min_c = r.min(g).min(b);
    let delta = max_c - min_c;
    let v = max_c;
    let s = if max_c == 0 {
        0u8
    } else {
        (((255u32 * delta as u32) + (max_c as u32 / 2)) / max_c as u32).min(255) as u8
    };
    if delta == 0 {
        return (0, s, v);
    }
    let rf = r as f64;
    let gf = g as f64;
    let bf = b as f64;
    let df = delta as f64;
    let mut h_deg = if max_c == r {
        60.0 * (gf - bf) / df
    } else if max_c == g {
        120.0 + 60.0 * (bf - rf) / df
    } else {
        240.0 + 60.0 * (rf - gf) / df
    };
    if h_deg < 0.0 {
        h_deg += 360.0;
    }
    let h_cv = ((h_deg * 0.5).round() as i32).rem_euclid(180) as u8;
    (h_cv, s, v)
}

/// Detects the Wizard101 Quest Helper yellow arrow candidate inside a BGRA frame using the
/// lower-center crop, HSV yellow threshold, area fraction, and 7-vertex reflex-notch test of
/// `W101QuestGuidanceFacts.cs`.
#[must_use]
pub fn detect_quest_arrow_candidate(
    bgra: &[u8],
    width: usize,
    height: usize,
    observed_ms: u64,
) -> QuestArrowDetection {
    let expected_len = match width.checked_mul(height).and_then(|n| n.checked_mul(4)) {
        Some(n) if n > 0 => n,
        _ => {
            return QuestArrowDetection::Rejected {
                reason: ArrowRejectionReason::InvalidFrameBuffer,
                contours_inspected: 0,
            };
        }
    };
    if bgra.len() < expected_len {
        return QuestArrowDetection::Rejected {
            reason: ArrowRejectionReason::InvalidFrameBuffer,
            contours_inspected: 0,
        };
    }

    let left = (width as f64 * DEFAULT_CROP_LEFT) as usize;
    let top = (height as f64 * DEFAULT_CROP_TOP) as usize;
    let right = ((width as f64 * DEFAULT_CROP_RIGHT) as usize).min(width);
    let bottom = ((height as f64 * DEFAULT_CROP_BOTTOM) as usize).min(height);
    if right <= left || bottom <= top {
        return QuestArrowDetection::Rejected {
            reason: ArrowRejectionReason::CropTooSmall,
            contours_inspected: 0,
        };
    }
    let crop_w = right - left;
    let crop_h = bottom - top;
    if crop_w < MIN_CROP_DIM_PX || crop_h < MIN_CROP_DIM_PX {
        return QuestArrowDetection::Rejected {
            reason: ArrowRejectionReason::CropTooSmall,
            contours_inspected: 0,
        };
    }

    // 1. Build binary yellow HSV mask over the lower-center crop.
    let mut mask = vec![false; crop_w * crop_h];
    for cy in 0..crop_h {
        let fy = top + cy;
        for cx in 0..crop_w {
            let fx = left + cx;
            let off = (fy * width + fx) * 4;
            let (h, s, v) = bgr_to_opencv_hsv(bgra[off], bgra[off + 1], bgra[off + 2]);
            if (YELLOW_H_MIN..=YELLOW_H_MAX).contains(&h) && s >= YELLOW_S_MIN && v >= YELLOW_V_MIN
            {
                mask[cy * crop_w + cx] = true;
            }
        }
    }

    // 2. Label 4-connected foreground components and trace each outer boundary.
    let mut labels = vec![0u32; crop_w * crop_h];
    let mut next_label = 1u32;
    let mut components: Vec<(u32, (usize, usize), CropBoundingBox)> = Vec::new();
    let mut queue = VecDeque::new();

    for y in 0..crop_h {
        for x in 0..crop_w {
            let idx = y * crop_w + x;
            if !mask[idx] || labels[idx] != 0 {
                continue;
            }
            let cid = next_label;
            next_label = next_label.saturating_add(1);
            labels[idx] = cid;
            queue.push_back((x, y));

            let mut min_x = x;
            let mut max_x = x;
            let mut min_y = y;
            let mut max_y = y;
            while let Some((px, py)) = queue.pop_front() {
                min_x = min_x.min(px);
                max_x = max_x.max(px);
                min_y = min_y.min(py);
                max_y = max_y.max(py);

                let neighbors = [
                    (px.wrapping_sub(1), py),
                    (px + 1, py),
                    (px, py.wrapping_sub(1)),
                    (px, py + 1),
                ];
                for (nx, ny) in neighbors {
                    if nx < crop_w && ny < crop_h {
                        let nidx = ny * crop_w + nx;
                        if mask[nidx] && labels[nidx] == 0 {
                            labels[nidx] = cid;
                            queue.push_back((nx, ny));
                        }
                    }
                }
            }
            components.push((
                cid,
                (x, y),
                CropBoundingBox {
                    x: min_x,
                    y: min_y,
                    width: max_x - min_x + 1,
                    height: max_y - min_y + 1,
                },
            ));
        }
    }

    let crop_area = (crop_w * crop_h) as f64;
    let contours_inspected = components.len();
    let mut matched: Option<QuestArrowCandidate> = None;

    for (cid, start_px, bbox) in components {
        let contour = trace_outer_contour(&labels, crop_w, crop_h, cid, start_px);
        if contour.len() < 7 {
            continue;
        }
        let area = shoelace_area(&contour);
        let fraction = area / crop_area;
        if fraction <= MIN_CONTOUR_AREA_FRACTION || fraction >= MAX_CONTOUR_AREA_FRACTION {
            continue;
        }

        let perimeter = closed_arc_length(&contour);
        if perimeter <= 0.0 {
            continue;
        }
        let poly = approx_poly_dp_closed(&contour, APPROX_POLY_EPSILON_FACTOR * perimeter);
        if poly.len() != 7 {
            continue;
        }

        let mut turns = [0i32; 7];
        for j in 0..7 {
            let a = poly[(j + 6) % 7];
            let b = poly[j];
            let c = poly[(j + 1) % 7];
            let cross = (b.0 - a.0) * (c.1 - b.1) - (b.1 - a.1) * (c.0 - b.0);
            turns[j] = if cross > 0.0 {
                1
            } else if cross < 0.0 {
                -1
            } else {
                0
            };
        }
        let orientation = turns.iter().sum::<i32>().signum();
        if orientation == 0 || turns.iter().filter(|&&t| t == -orientation).count() != 2 {
            continue;
        }

        for j in 0..7 {
            if turns[j] != -orientation || turns[(j + 4) % 7] != -orientation {
                continue;
            }
            if matched.is_some() {
                return QuestArrowDetection::Rejected {
                    reason: ArrowRejectionReason::AmbiguousMultipleArrows,
                    contours_inspected,
                };
            }
            let tip = poly[(j + 2) % 7];
            let other = poly[(j + 4) % 7];
            let screen_radians = f64::atan2(
                2.0 * tip.0 - poly[j].0 - other.0,
                poly[j].1 + other.1 - 2.0 * tip.1,
            );
            if !screen_radians.is_finite() {
                continue;
            }
            matched = Some(QuestArrowCandidate {
                observed_ms,
                screen_radians,
                area_fraction: fraction,
                bounding_box: bbox,
                ocr_distance: None,
                is_world_bearing: false,
            });
        }
    }

    match matched {
        Some(candidate) => QuestArrowDetection::Candidate(candidate),
        None => QuestArrowDetection::Rejected {
            reason: ArrowRejectionReason::NoValidArrowContour,
            contours_inspected,
        },
    }
}

/// Validates visual arrow freshness and angular bounds relative to the paired state observation
/// timestamp (`states_observed_ms`), returning [`ArrowFreshnessVerdict::UnknownStale`] fail-closed
/// on stale, non-monotonic, or non-finite inputs.
#[must_use]
pub fn validate_arrow_freshness(
    candidate: &QuestArrowCandidate,
    states_observed_ms: u64,
    max_staleness_ms: u64,
) -> ArrowFreshnessVerdict {
    if states_observed_ms == 0 {
        return ArrowFreshnessVerdict::UnknownStale {
            reason: "states_observed_ms must be > 0".to_string(),
        };
    }
    if candidate.observed_ms < states_observed_ms {
        return ArrowFreshnessVerdict::UnknownStale {
            reason: "arrow observation predates state observation (non-monotonic)".to_string(),
        };
    }
    let age_ms = candidate.observed_ms - states_observed_ms;
    if age_ms > max_staleness_ms {
        return ArrowFreshnessVerdict::UnknownStale {
            reason: format!("arrow observation age {age_ms} ms exceeds {max_staleness_ms} ms"),
        };
    }
    if !candidate.screen_radians.is_finite() || candidate.screen_radians.abs() > PI {
        return ArrowFreshnessVerdict::UnknownStale {
            reason: "arrow screen_radians is non-finite or out of [-pi, pi]".to_string(),
        };
    }
    ArrowFreshnessVerdict::Fresh {
        screen_radians: candidate.screen_radians,
        age_ms,
    }
}

/// Parses an OCR distance string matching `W101QuestGuidanceFacts.cs` (1–6 ASCII digits in
/// `0..=999_999`), failing closed to `None` on empty or malformed text.
#[must_use]
pub fn parse_arrow_ocr_distance(text: &str) -> Option<u32> {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.len() > 6 || !trimmed.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let val = trimmed.parse::<u32>().ok()?;
    (val <= MAX_GUIDE_DISTANCE).then_some(val)
}

/// Traces the outer 8-connected boundary of component `cid` using Moore-Neighbor tracing with
/// Jacob's stopping criterion starting from the topmost-leftmost pixel `start`.
fn trace_outer_contour(
    labels: &[u32],
    w: usize,
    h: usize,
    cid: u32,
    start: (usize, usize),
) -> Vec<(f64, f64)> {
    // Clockwise Moore offsets starting from West (index 0) -> NW, N, NE, E, SE, S, SW.
    const OFFSETS: [(isize, isize); 8] = [
        (-1, 0),
        (-1, -1),
        (0, -1),
        (1, -1),
        (1, 0),
        (1, 1),
        (0, 1),
        (-1, 1),
    ];

    let has = |x: isize, y: isize| -> bool {
        if x < 0 || y < 0 || (x as usize) >= w || (y as usize) >= h {
            return false;
        }
        labels[(y as usize) * w + (x as usize)] == cid
    };

    let start_i = (start.0 as isize, start.1 as isize);
    let mut contour = vec![(start.0 as f64, start.1 as f64)];
    let mut curr = start_i;
    // Since `start` is topmost-leftmost, the pixel immediately West (index 0) is background.
    let mut back_dir: usize = 0;
    let mut first_step: Option<(isize, isize)> = None;
    let max_steps = (w + h).saturating_mul(16).max(64);

    for _ in 0..max_steps {
        let mut found_next = None;
        let mut prev_dir = back_dir;
        for step in 1..=8 {
            let dir = (back_dir + step) % 8;
            let nx = curr.0 + OFFSETS[dir].0;
            let ny = curr.1 + OFFSETS[dir].1;
            if has(nx, ny) {
                found_next = Some(((nx, ny), prev_dir));
                break;
            }
            prev_dir = dir;
        }
        let Some((next, bg_dir_from_curr)) = found_next else {
            break;
        };
        if let Some(first) = first_step {
            if curr == start_i && next == first {
                break;
            }
        } else {
            first_step = Some(next);
        }

        // Direction from `next` back toward the background pixel `curr + OFFSETS[bg_dir_from_curr]`.
        let bg_px = (
            curr.0 + OFFSETS[bg_dir_from_curr].0,
            curr.1 + OFFSETS[bg_dir_from_curr].1,
        );
        let dx = bg_px.0 - next.0;
        let dy = bg_px.1 - next.1;
        back_dir = OFFSETS
            .iter()
            .position(|&(ox, oy)| ox == dx && oy == dy)
            .unwrap_or_else(|| {
                // Fallback: opposite of move direction `curr -> next`.
                let mdx = curr.0 - next.0;
                let mdy = curr.1 - next.1;
                OFFSETS
                    .iter()
                    .position(|&(ox, oy)| ox == mdx && oy == mdy)
                    .unwrap_or(0)
            });

        curr = next;
        if curr != start_i {
            contour.push((curr.0 as f64, curr.1 as f64));
        }
    }
    contour
}

fn shoelace_area(pts: &[(f64, f64)]) -> f64 {
    if pts.len() < 3 {
        return 0.0;
    }
    let mut sum = 0.0;
    for i in 0..pts.len() {
        let (x1, y1) = pts[i];
        let (x2, y2) = pts[(i + 1) % pts.len()];
        sum += x1 * y2 - x2 * y1;
    }
    sum.abs() * 0.5
}

fn closed_arc_length(pts: &[(f64, f64)]) -> f64 {
    if pts.len() < 2 {
        return 0.0;
    }
    let mut total = 0.0;
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        total += ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
    }
    total
}

fn point_to_segment_dist(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let len_sq = dx * dx + dy * dy;
    if len_sq <= f64::EPSILON {
        return ((p.0 - a.0).powi(2) + (p.1 - a.1).powi(2)).sqrt();
    }
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len_sq).clamp(0.0, 1.0);
    let proj_x = a.0 + t * dx;
    let proj_y = a.1 + t * dy;
    ((p.0 - proj_x).powi(2) + (p.1 - proj_y).powi(2)).sqrt()
}

fn rdp_open_indices(pts: &[(f64, f64)], chain: &[usize], eps: f64, out: &mut Vec<usize>) {
    if chain.len() <= 2 {
        out.push(chain[0]);
        return;
    }
    let a = pts[chain[0]];
    let b = pts[chain[chain.len() - 1]];
    let mut best_pos = 0usize;
    let mut best_dist = -1.0f64;
    for (pos, &idx) in chain.iter().enumerate().take(chain.len() - 1).skip(1) {
        let d = point_to_segment_dist(pts[idx], a, b);
        if d > best_dist {
            best_dist = d;
            best_pos = pos;
        }
    }
    if best_dist > eps {
        rdp_open_indices(pts, &chain[..=best_pos], eps, out);
        rdp_open_indices(pts, &chain[best_pos..], eps, out);
    } else {
        out.push(chain[0]);
    }
}

/// Closed Douglas-Peucker polygon simplification, standing in for OpenCV
/// `approxPolyDP(..., closed=true)`; the two have not been compared vertex for vertex.
fn approx_poly_dp_closed(pts: &[(f64, f64)], eps: f64) -> Vec<(f64, f64)> {
    let n = pts.len();
    if n <= 3 {
        return pts.to_vec();
    }
    // Diameter pair (idx_a, idx_b) splits the closed ring into two open chains.
    let dist2 = |i: usize, j: usize| -> f64 {
        let dx = pts[i].0 - pts[j].0;
        let dy = pts[i].1 - pts[j].1;
        dx * dx + dy * dy
    };
    let mut idx_a = 0usize;
    let mut max_d = -1.0f64;
    for i in 1..n {
        let d = dist2(0, i);
        if d > max_d {
            max_d = d;
            idx_a = i;
        }
    }
    let mut idx_b = idx_a;
    max_d = -1.0;
    for i in 0..n {
        let d = dist2(idx_a, i);
        if d > max_d {
            max_d = d;
            idx_b = i;
        }
    }
    if idx_a == idx_b {
        return vec![pts[0]];
    }

    let mut chain1 = Vec::new();
    let mut k = idx_a;
    loop {
        chain1.push(k);
        if k == idx_b {
            break;
        }
        k = (k + 1) % n;
    }
    let mut chain2 = Vec::new();
    let mut k = idx_b;
    loop {
        chain2.push(k);
        if k == idx_a {
            break;
        }
        k = (k + 1) % n;
    }

    let mut kept = Vec::new();
    rdp_open_indices(pts, &chain1, eps, &mut kept);
    rdp_open_indices(pts, &chain2, eps, &mut kept);

    let mut poly: Vec<(f64, f64)> = kept.into_iter().map(|i| pts[i]).collect();

    // Remove any split vertex that lies within `eps` of the chord between its cyclic neighbors.
    let mut changed = true;
    while changed && poly.len() > 3 {
        changed = false;
        let m = poly.len();
        for i in 0..m {
            let prev = poly[(i + m - 1) % m];
            let curr = poly[i];
            let next = poly[(i + 1) % m];
            if point_to_segment_dist(curr, prev, next) <= eps {
                poly.remove(i);
                changed = true;
                break;
            }
        }
    }
    poly
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point_in_polygon(px: f64, py: f64, poly: &[(f64, f64)]) -> bool {
        let mut inside = false;
        let n = poly.len();
        for i in 0..n {
            let (x1, y1) = poly[i];
            let (x2, y2) = poly[(i + 1) % n];
            let intersects =
                ((y1 > py) != (y2 > py)) && (px < (x2 - x1) * (py - y1) / (y2 - y1) + x1);
            if intersects {
                inside = !inside;
            }
        }
        inside
    }

    /// Rasterizes a canonical 7-vertex yellow arrow rotated clockwise by `angle_rad` from up
    /// inside the lower-center crop of a 1280×720 BGRA frame.
    fn render_synthetic_arrow_frame(
        width: usize,
        height: usize,
        angle_rad: f64,
        bgr: [u8; 3],
        center_offset: (f64, f64),
        scale: f64,
    ) -> Vec<u8> {
        let mut frame = vec![0u8; width * height * 4];
        // Fill background with dark slate blue (non-yellow).
        for px in frame.chunks_exact_mut(4) {
            px[0] = 40;
            px[1] = 30;
            px[2] = 20;
            px[3] = 255;
        }
        paint_arrow(
            &mut frame,
            width,
            height,
            angle_rad,
            bgr,
            center_offset,
            scale,
        );
        frame
    }

    fn paint_arrow(
        frame: &mut [u8],
        width: usize,
        height: usize,
        angle_rad: f64,
        bgr: [u8; 3],
        center_offset: (f64, f64),
        scale: f64,
    ) {
        // 7-vertex arrow pointing straight up (`0 rad`): tip at (0, -22).
        let base_pts: [(f64, f64); 7] = [
            (0.0, -22.0),  // nose tip
            (16.0, -2.0),  // right barb tip
            (7.0, -2.0),   // right reflex neck notch
            (7.0, 20.0),   // right tail
            (-7.0, 20.0),  // left tail
            (-7.0, -2.0),  // left reflex neck notch
            (-16.0, -2.0), // left barb tip
        ];
        let cx = (width as f64 * (DEFAULT_CROP_LEFT + DEFAULT_CROP_RIGHT) * 0.5) + center_offset.0;
        let cy = (height as f64 * (DEFAULT_CROP_TOP + DEFAULT_CROP_BOTTOM) * 0.5) + center_offset.1;
        let cos_a = angle_rad.cos();
        let sin_a = angle_rad.sin();
        let poly: Vec<(f64, f64)> = base_pts
            .iter()
            .map(|&(x, y)| {
                let sx = x * scale;
                let sy = y * scale;
                // Clockwise rotation in screen coordinates (+y down):
                // x' = x*cos - y*sin, y' = x*sin + y*cos
                (cx + sx * cos_a - sy * sin_a, cy + sx * sin_a + sy * cos_a)
            })
            .collect();

        for y in 0..height {
            for x in 0..width {
                if point_in_polygon(x as f64 + 0.5, y as f64 + 0.5, &poly) {
                    let off = (y * width + x) * 4;
                    frame[off] = bgr[0];
                    frame[off + 1] = bgr[1];
                    frame[off + 2] = bgr[2];
                    frame[off + 3] = 255;
                }
            }
        }
    }

    fn angular_diff(a: f64, b: f64) -> f64 {
        let mut d = (a - b) % (2.0 * PI);
        if d > PI {
            d -= 2.0 * PI;
        }
        if d < -PI {
            d += 2.0 * PI;
        }
        d.abs()
    }

    #[test]
    fn detects_rotated_yellow_arrows_within_angular_tolerance() {
        // Bright gold/yellow in BGR -> OpenCV H ~ 28, S ~ 255, V ~ 245.
        let yellow_bgr = [10u8, 220u8, 245u8];
        let (h, s, v) = bgr_to_opencv_hsv(yellow_bgr[0], yellow_bgr[1], yellow_bgr[2]);
        assert!((YELLOW_H_MIN..=YELLOW_H_MAX).contains(&h), "h={h}");
        assert!(s >= YELLOW_S_MIN && v >= YELLOW_V_MIN, "s={s}, v={v}");

        for &expected_rad in &[0.0, PI * 0.25, PI * 0.5, -PI * 0.5, PI * 0.95] {
            let frame =
                render_synthetic_arrow_frame(1280, 720, expected_rad, yellow_bgr, (0.0, 0.0), 0.95);
            let det = detect_quest_arrow_candidate(&frame, 1280, 720, 5_000);
            match det {
                QuestArrowDetection::Candidate(cand) => {
                    assert!(!cand.is_world_bearing);
                    assert_eq!(cand.observed_ms, 5_000);
                    let err = angular_diff(cand.screen_radians, expected_rad);
                    assert!(
                        err < 0.08,
                        "expected {expected_rad:.3} rad, got {:.3} rad (err={err:.3})",
                        cand.screen_radians
                    );
                }
                other => panic!("expected Candidate for angle {expected_rad:.3}, got {other:?}"),
            }
        }
    }

    #[test]
    fn rejects_non_arrow_yellow_rectangle_obscured_arrow_tiny_crop_and_multiple_arrows() {
        let yellow_bgr = [10u8, 220u8, 245u8];

        // 1. Non-arrow yellow square inside crop -> rejected.
        let mut rect_frame = vec![0u8; 1280 * 720 * 4];
        for y in 635..665 {
            for x in 620..660 {
                let off = (y * 1280 + x) * 4;
                rect_frame[off..off + 3].copy_from_slice(&yellow_bgr);
                rect_frame[off + 3] = 255;
            }
        }
        assert!(matches!(
            detect_quest_arrow_candidate(&rect_frame, 1280, 720, 1_000),
            QuestArrowDetection::Rejected {
                reason: ArrowRejectionReason::NoValidArrowContour,
                ..
            }
        ));

        // 2. Obscured / wrong-hue (blue) arrow -> rejected.
        let blue_frame =
            render_synthetic_arrow_frame(1280, 720, 0.0, [240, 120, 20], (0.0, 0.0), 0.95);
        assert!(matches!(
            detect_quest_arrow_candidate(&blue_frame, 1280, 720, 1_000),
            QuestArrowDetection::Rejected {
                reason: ArrowRejectionReason::NoValidArrowContour,
                ..
            }
        ));

        // 3. Wrong-scale / tiny frame -> CropTooSmall.
        let tiny = vec![0u8; 80 * 60 * 4];
        assert!(matches!(
            detect_quest_arrow_candidate(&tiny, 80, 60, 1_000),
            QuestArrowDetection::Rejected {
                reason: ArrowRejectionReason::CropTooSmall,
                ..
            }
        ));

        // 4. Two yellow arrows inside crop -> AmbiguousMultipleArrows fail-closed.
        let mut dual = render_synthetic_arrow_frame(1280, 720, 0.0, yellow_bgr, (-24.0, 0.0), 1.0);
        paint_arrow(&mut dual, 1280, 720, 0.0, yellow_bgr, (24.0, 0.0), 1.0);
        let dual_det = detect_quest_arrow_candidate(&dual, 1280, 720, 1_000);
        assert!(
            matches!(
                dual_det,
                QuestArrowDetection::Rejected {
                    reason: ArrowRejectionReason::AmbiguousMultipleArrows,
                    ..
                }
            ),
            "expected AmbiguousMultipleArrows, got {dual_det:?}"
        );
    }

    #[test]
    fn freshness_gate_rejects_stale_or_non_monotonic_timestamps_and_parses_ocr_distance() {
        let cand = QuestArrowCandidate {
            observed_ms: 5_000,
            screen_radians: 0.4,
            area_fraction: 0.15,
            bounding_box: CropBoundingBox {
                x: 10,
                y: 10,
                width: 24,
                height: 30,
            },
            ocr_distance: None,
            is_world_bearing: false,
        };
        assert_eq!(
            validate_arrow_freshness(&cand, 4_500, DEFAULT_MAX_ARROW_STALENESS_MS),
            ArrowFreshnessVerdict::Fresh {
                screen_radians: 0.4,
                age_ms: 500,
            }
        );
        assert!(matches!(
            validate_arrow_freshness(&cand, 2_999, DEFAULT_MAX_ARROW_STALENESS_MS),
            ArrowFreshnessVerdict::UnknownStale { .. }
        ));
        assert!(matches!(
            validate_arrow_freshness(&cand, 5_100, DEFAULT_MAX_ARROW_STALENESS_MS),
            ArrowFreshnessVerdict::UnknownStale { .. }
        ));
        assert_eq!(parse_arrow_ocr_distance("  425 "), Some(425));
        assert_eq!(parse_arrow_ocr_distance("1000000"), None);
        assert_eq!(parse_arrow_ocr_distance("12m"), None);
        assert_eq!(parse_arrow_ocr_distance(""), None);
    }
}
