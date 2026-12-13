//! Position HUD reader: the game's own on-screen coordinate line (`Position: 83, 65, -21` in
//! Minecraft Bedrock with "Show Coordinates" on) read from a frame.
//!
//! Why: motion, falls and dead reckoning are graded far more reliably from the game's own
//! coordinates than from image flow. A drop in `y` is a fall even when the image barely
//! changes, and an unchanged position under a held `W` means the player is stuck. The owner's
//! 2026-12-04 demonstration has 621 labelled readings; the 2026-12-08 Stage 1 runs fell into a
//! hole that this reading would have shown.
//!
//! How:
//! 1. [`position_ocr_crop`] keeps only the white text inside the translucent HUD box (top-left
//!    corner), as dark ink on white.
//! 2. [`PositionFont`] reads the glyphs. The font is *learned* from labelled frames of a
//!    recording (the owner's demonstration), because WinRT OCR misreads this pixel font: `83`
//!    came out as `SS`, and `-21` split off as its own line, at every upscale tried.
//!    The Bedrock font learned from the recording is `games/minecraft/position-font.json`
//!    (`--learn-position-font`, 2026-12-08). Trained on the even-numbered labelled frames, it
//!    read the 310 held-out frames as 204 right, 0 wrong and 106 unread. Most unread frames
//!    have bright terrain behind the box, where line segmentation breaks.
//! 3. [`read_position_bgra`] is the WinRT fallback for when no font is learned yet.
//!
//! Fails closed: anything that is not exactly three integers after a `...osition` label is
//! `None`, never a guess. An unknown glyph makes the whole read `None`. Callers must also check
//! that readings are continuous; one implausible jump is a misread, not a teleport.

use maelstrom_core::data_service::{CallSpec, ModuleRegistry};
use std::collections::BTreeMap;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.vision.position-hud",
        inputs: &["bgra-frame"],
        outputs: &["xyz"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &["platform.vision.ocr-words"],
};

/// Share of the frame searched, from the top-left corner. The line sits about 100 px down in a
/// 690 px-tall frame (title bar included) and spans under a fifth of the width.
const CROP_W_SHARE: f64 = 0.25;
const CROP_H_SHARE: f64 = 0.22;
/// HUD text pixels are near-white. 225 keeps glyph cores in the compressed recording and drops
/// light stone and snow behind the box, which reach about 210 (frame 85 of the 2026-12-04
/// recording merged stone highlights into the text line at 190).
const TEXT_MIN_CHANNEL: u8 = 225;
/// Compression-dimmed stroke edges: bright enough to be glyph, too dim to define a line. The
/// floor is absolute; the real threshold is [`WEAK_INK_CONTRAST`] above the row's box
/// background. In the 1280-wide recording 1 px strokes have 249-255 cores with 160-185
/// neighbours over a 55-104 box, so a fixed 190 broke strokes apart (18-glyph line split in 24).
const WEAK_TEXT_MIN_CHANNEL: u8 = 150;
/// How far above the row's box background a pixel must be to count as weak ink.
const WEAK_INK_CONTRAST: u8 = 80;
/// Ink level marking a weak-ink pixel in the crop (strong ink is 0, background 255).
const WEAK_INK: u8 = 100;
/// The box behind the HUD text is translucent: over bright sky it reads about (131,151,177)
/// (owner recording, 2026-12-04), darker over terrain. Max channel 200 and chroma 64 admit it;
/// glyph-white (all channels >= 190) and saturated terrain fall outside.
const BOX_MAX_CHANNEL: u8 = 200;
const BOX_MAX_CHROMA: u8 = 64;
/// The box's darkest channel stays at or below this (131 over the brightest sky). Grey stone
/// beside the box reads 150-224 with low chroma; without this cap it passed as box, so the box
/// ran past the text and stone became a trailing unknown glyph (frame 86 of the recording).
const BOX_MAX_LOW: u8 = 145;
/// WinRT fallback upscale factor; this font is too small for WinRT OCR at native size.
const OCR_SCALE: u32 = 3;
/// Coordinates beyond this magnitude are treated as misreads (Bedrock worlds are bounded at
/// 30 million blocks; y spans -64..320).
const MAX_ABS_XZ: i64 = 30_000_000;
const Y_RANGE: std::ops::RangeInclusive<i64> = -64..=320;
/// Side of the normalised glyph grid. Each glyph is placed in a line-height square (keeping its
/// width and vertical position, so `,` `:` `-` `1` stay distinct) and resampled to this grid.
/// 12 cells cover the recording's 11-12 px line height about one cell per pixel; 8 merged the
/// strokes that tell `8`, `9` and `0` apart.
pub const GLYPH_GRID: usize = 12;
/// Mean per-cell coverage difference (0..255) above which a glyph matches no learned character.
const MAX_GLYPH_DISTANCE: f64 = 60.0;
/// The nearest character must be at most this share of the runner-up's distance. An ambiguous
/// glyph is unknown (the read fails) rather than a guessed digit: a wrong coordinate is worse
/// than none.
const MAX_NEAREST_RATIO: f64 = 0.9;
/// Glyph distance limit for the live HUD font (see [`PositionFont::max_glyph_distance`]):
/// well above the 0 real glyphs score and well below the 19 an unlearned digit scored.
pub const LIVE_FONT_MAX_GLYPH_DISTANCE: f64 = 8.0;

/// One normalised glyph: ink coverage 0..=255 per grid cell, row-major.
pub type GlyphBits = Vec<u8>;

/// Parses one text line into `[x, y, z]`, tolerating common OCR misreads.
pub fn parse_position_text(text: &str) -> Option<[i32; 3]> {
    let lower = text.to_ascii_lowercase();
    let at = lower.find("osition")?;
    let rest = text[at + "osition".len()..].trim_start_matches([':', ';', ' ', '.']);
    // Normalise: dashes to minus, letter look-alikes to digits, dots and commas to separators.
    let mut norm = String::with_capacity(rest.len());
    for c in rest.chars() {
        norm.push(match c {
            '\u{2014}' | '\u{2013}' | '\u{2212}' | '~' => '-',
            'O' | 'o' | 'D' => '0',
            'l' | 'I' | '|' | 'i' => '1',
            'S' | 's' => '5',
            'B' => '8',
            // The comma's tail is a weak 1 px stroke, so a comma can read as a colon.
            ',' | '.' | ';' | ':' => ' ',
            c => c,
        });
    }
    // A minus split from its digits ("- 21") applies to the next number.
    let (mut nums, mut neg) = (Vec::with_capacity(3), false);
    for tok in norm.split_whitespace() {
        if tok == "-" {
            neg = true;
            continue;
        }
        let n: i64 = tok.parse().ok()?;
        nums.push(if neg { -n.abs() } else { n });
        neg = false;
    }
    let [x, y, z] = nums.as_slice() else {
        return None;
    };
    let ok_xz = |v: i64| v.abs() <= MAX_ABS_XZ;
    if !ok_xz(*x) || !ok_xz(*z) || !Y_RANGE.contains(y) {
        return None;
    }
    Some([*x as i32, *y as i32, *z as i32])
}

/// The label text for a known position, as the game draws it.
pub fn position_label(xyz: [i32; 3]) -> String {
    format!("Position: {}, {}, {}", xyz[0], xyz[1], xyz[2])
}

/// Turns the top-left crop into dark-ink-on-white BGRA; returns it with its size.
pub fn position_ocr_crop(bgra: &[u8], width: u32, height: u32) -> Option<(Vec<u8>, u32, u32)> {
    let cw = ((f64::from(width) * CROP_W_SHARE) as u32).max(1);
    let ch = ((f64::from(height) * CROP_H_SHARE) as u32).max(1);
    ink_crop(bgra, width, height, cw, ch, width)
}

/// [`position_ocr_crop`] with an explicit crop size, for frames that are already cropped to the
/// HUD corner (`cw == width`). `full_width` is the width of the frame the crop came from, which
/// sets the expected glyph stroke.
pub fn ink_crop(
    bgra: &[u8],
    width: u32,
    height: u32,
    cw: u32,
    ch: u32,
    full_width: u32,
) -> Option<(Vec<u8>, u32, u32)> {
    if bgra.len() != (width as usize) * (height as usize) * 4 || cw > width || ch > height {
        return None;
    }
    let px = |x: u32, y: u32| {
        let i = ((y * width + x) * 4) as usize;
        (bgra[i], bgra[i + 1], bgra[i + 2])
    };
    let is_white = |(b, g, r): (u8, u8, u8)| b.min(g).min(r) >= TEXT_MIN_CHANNEL;
    let is_box = |(b, g, r): (u8, u8, u8)| {
        let (hi, lo) = (b.max(g).max(r), b.min(g).min(r));
        lo <= BOX_MAX_LOW && hi <= BOX_MAX_CHANNEL && hi - lo <= BOX_MAX_CHROMA
    };
    // About one glyph stroke at this frame width (1 px per 320 px of width, at least 4).
    let max_stroke = (full_width / 320).max(4);
    let mut out = Vec::with_capacity((cw * ch * 4) as usize);
    for y in 0..ch {
        // Follow the box from the left edge: a glyph (white core plus compressed, off-colour
        // edges) interrupts it for at most about two strokes; a longer run of non-box pixels is
        // sky or terrain beside the box and ends it.
        let (mut right, mut outside_run) = (0u32, 0u32);
        for x in 0..cw {
            if is_box(px(x, y)) {
                right = x;
                outside_run = 0;
            } else {
                outside_run += 1;
                if outside_run > 2 * max_stroke {
                    break;
                }
            }
        }
        let box_row = right >= cw / 8;
        // The box background on this row: median darkest channel of its box pixels. Weak ink
        // is judged against it, because the box's brightness follows the terrain behind it.
        let weak_min = if box_row {
            let mut lows: Vec<u8> = (0..=right)
                .map(|x| px(x, y))
                .filter(|p| is_box(*p))
                .map(|(b, g, r)| b.min(g).min(r))
                .collect();
            lows.sort_unstable();
            let bg = lows.get(lows.len() / 2).copied().unwrap_or(0);
            bg.saturating_add(WEAK_INK_CONTRAST)
                .max(WEAK_TEXT_MIN_CHANNEL)
        } else {
            u8::MAX
        };
        for x in 0..cw {
            // Strong ink (glyph cores) is 0; weak ink (compression-dimmed stroke edges) is
            // [`WEAK_INK`]. Lines are found from strong ink, glyph shapes use both.
            let (inside, p) = (box_row && x <= right, px(x, y));
            let v = if inside && is_white(p) {
                0
            } else if inside && p.0.min(p.1).min(p.2) >= weak_min {
                WEAK_INK
            } else {
                255
            };
            out.extend_from_slice(&[v, v, v, 255]);
        }
    }
    Some((out, cw, ch))
}

/// Every text line in an ink crop from [`position_ocr_crop`], top to bottom, each as its glyphs
/// left to right. Lines are bands of inked rows; glyphs are runs of inked columns separated by
/// blank columns inside a band. The window title bar (also white on dark) is one of the lines;
/// callers pick the line that fits.
pub fn segment_lines(crop: &[u8], cw: u32, ch: u32) -> Vec<Vec<GlyphBits>> {
    let strong = |x: u32, y: u32| crop[((y * cw + x) * 4) as usize] == 0;
    let row_ink: Vec<bool> = (0..ch).map(|y| (0..cw).any(|x| strong(x, y))).collect();
    let mut lines = Vec::new();
    let mut y = 0usize;
    while y < ch as usize {
        if !row_ink[y] {
            y += 1;
            continue;
        }
        let top = y;
        while y < ch as usize && row_ink[y] {
            y += 1;
        }
        if let Some((t, b)) = refine_band(crop, cw, top, y) {
            lines.push(segment_band(crop, cw, t, b));
        }
    }
    lines
}

/// Narrows the row band `top..bottom` to the rows of its own text run: the columns from the
/// first inked column up to the first blank gap wider than [`MAX_TEXT_GAP_LINES`] band
/// heights, re-measured until stable. Without it, cloud edges right of the HUD text in a rainy
/// superflat sky shared the text's rows, the band came out taller than the text, and every
/// glyph was resampled at the wrong scale (distances 1-24 instead of 0). `None` when no run
/// of at least 4 rows remains (too thin to be text).
fn refine_band(crop: &[u8], cw: u32, mut top: usize, mut bottom: usize) -> Option<(usize, usize)> {
    let ink = |x: usize, y: usize| crop[(y * cw as usize + x) * 4] == 0;
    // Three passes: each can only shrink the band; two sufficed on every live frame.
    for _ in 0..3 {
        if bottom - top < 4 {
            return None;
        }
        let col_ink = |x: usize| (top..bottom).any(|y| ink(x, y));
        let first = (0..cw as usize).find(|&x| col_ink(x))?;
        let max_gap = MAX_TEXT_GAP_LINES * (bottom - top) as f64;
        let (mut last, mut x) = (first, first);
        while x < cw as usize {
            if col_ink(x) {
                if (x - last) as f64 > max_gap {
                    break;
                }
                last = x;
            }
            x += 1;
        }
        // The tallest run of rows inked within the text run's columns.
        let row_on = |y: usize| (first..=last).any(|x| ink(x, y));
        let (mut best, mut y) = (None::<(usize, usize)>, top);
        while y < bottom {
            if !row_on(y) {
                y += 1;
                continue;
            }
            let t = y;
            while y < bottom && row_on(y) {
                y += 1;
            }
            if best.is_none_or(|(bt, bb)| y - t > bb - bt) {
                best = Some((t, y));
            }
        }
        let (t, b) = best?;
        if (t, b) == (top, bottom) {
            break;
        }
        (top, bottom) = (t, b);
    }
    (bottom - top >= 4).then_some((top, bottom))
}

/// Widest blank gap, in line heights, still inside one HUD text line ([`segment_band`]).
const MAX_TEXT_GAP_LINES: f64 = 1.5;

/// Glyphs of the row band `top..bottom`.
fn segment_band(crop: &[u8], cw: u32, top: usize, bottom: usize) -> Vec<GlyphBits> {
    let ink = |x: usize, y: usize| crop[(y * cw as usize + x) * 4] < 128;
    let line_h = bottom - top;
    let col_ink: Vec<bool> = (0..cw as usize)
        .map(|x| (top..bottom).any(|y| ink(x, y)))
        .collect();
    let mut glyphs = Vec::new();
    let mut x = 0usize;
    let mut last_end: Option<usize> = None;
    while x < col_ink.len() {
        if !col_ink[x] {
            x += 1;
            continue;
        }
        // The line ends at the first blank gap wider than MAX_TEXT_GAP_LINES line heights. The
        // widest gap inside HUD text is a comma plus a space (under one line height); at night a
        // star on the same row further right read as an extra glyph and voided the read.
        if last_end.is_some_and(|end| (x - end) as f64 > MAX_TEXT_GAP_LINES * line_h as f64) {
            break;
        }
        let x0 = x;
        while x < col_ink.len() && col_ink[x] {
            x += 1;
        }
        // The glyph in a line-height square anchored at its left edge, area-resampled.
        let mut bits = vec![0u8; GLYPH_GRID * GLYPH_GRID];
        for gy in 0..GLYPH_GRID {
            for gx in 0..GLYPH_GRID {
                let (sy0, sy1) = (gy * line_h / GLYPH_GRID, (gy + 1) * line_h / GLYPH_GRID);
                let (sx0, sx1) = (gx * line_h / GLYPH_GRID, (gx + 1) * line_h / GLYPH_GRID);
                let (mut on, mut n) = (0u32, 0u32);
                for sy in sy0..sy1.max(sy0 + 1) {
                    for sx in sx0..sx1.max(sx0 + 1) {
                        n += 1;
                        let px = x0 + sx;
                        if px < x && ink(px, top + sy) {
                            on += 1;
                        }
                    }
                }
                bits[gy * GLYPH_GRID + gx] = (on * 255 / n.max(1)) as u8;
            }
        }
        glyphs.push(bits);
        last_end = Some(x);
    }
    glyphs
}

/// A font learned from labelled frames: per character, summed glyph coverage and sample count.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PositionFont {
    pub glyphs: BTreeMap<char, (Vec<u32>, u32)>,
    /// Per-font override of [`MAX_GLYPH_DISTANCE`]. The live HUD font is drawn pixel-exact at
    /// one scale: learned glyphs re-match real ones at distance 0, and an unlearned `6` matched
    /// `8` at 19 (P-35 respawn frame, HUD `225, 112, -46` read as `-48`), so the live font sets
    /// [`LIVE_FONT_MAX_GLYPH_DISTANCE`]. The compressed-recording font keeps the default.
    #[serde(default)]
    pub max_glyph_distance: Option<f64>,
}

impl PositionFont {
    /// Learns from one frame whose coordinate line reads `text` (spaces are not glyphs). Learns
    /// nothing and returns false unless exactly one text line has the label's glyph count.
    pub fn learn(&mut self, bgra: &[u8], width: u32, height: u32, text: &str) -> bool {
        position_ocr_crop(bgra, width, height)
            .is_some_and(|(crop, cw, ch)| self.learn_ink(&crop, cw, ch, text))
    }

    /// [`Self::learn`] on an ink crop already made by [`position_ocr_crop`] or [`ink_crop`].
    pub fn learn_ink(&mut self, crop: &[u8], cw: u32, ch: u32, text: &str) -> bool {
        let chars = text.chars().filter(|c| !c.is_whitespace()).count();
        let mut fits = segment_lines(crop, cw, ch)
            .into_iter()
            .filter(|l| l.len() == chars);
        let (Some(glyphs), None) = (fits.next(), fits.next()) else {
            return false;
        };
        self.learn_glyphs(&glyphs, text)
    }

    /// Learns one already-segmented line whose text is `text` (spaces are not glyphs). Learns
    /// nothing and returns false unless the glyph count matches. This is the one glyph matcher
    /// for every game font: `font_bootstrap` feeds it lines found its own way.
    pub fn learn_glyphs(&mut self, glyphs: &[GlyphBits], text: &str) -> bool {
        let chars: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
        if chars.is_empty() || chars.len() != glyphs.len() {
            return false;
        }
        for (c, g) in chars.into_iter().zip(glyphs) {
            let e = self
                .glyphs
                .entry(c)
                .or_insert_with(|| (vec![0; GLYPH_GRID * GLYPH_GRID], 0));
            for (s, v) in e.0.iter_mut().zip(g) {
                *s += u32::from(*v);
            }
            e.1 += 1;
        }
        true
    }

    /// The text of a segmented line, or `None` if any glyph is unknown or ambiguous.
    pub fn decode_glyphs(&self, glyphs: &[GlyphBits]) -> Option<String> {
        glyphs.iter().map(|g| self.classify(g)).collect()
    }

    /// Every learned character with its distance to `g`, nearest first.
    pub fn rank(&self, g: &[u8]) -> Vec<(char, f64)> {
        let mut ranked: Vec<(char, f64)> = self
            .glyphs
            .iter()
            .map(|(c, (sum, n))| {
                let mean: Vec<f64> = sum
                    .iter()
                    .map(|s| f64::from(*s) / f64::from((*n).max(1)))
                    .collect();
                (*c, shifted_distance(&mean, g))
            })
            .collect();
        ranked.sort_by(|a, b| a.1.total_cmp(&b.1));
        ranked
    }

    /// The nearest learned character, or `None` when nothing is close enough or the runner-up
    /// is nearly as close ([`MAX_NEAREST_RATIO`]).
    pub fn classify(&self, g: &[u8]) -> Option<char> {
        let ranked = self.rank(g);
        let (c, d) = *ranked.first()?;
        let clear = ranked
            .get(1)
            .is_none_or(|(_, d2)| d <= MAX_NEAREST_RATIO * d2);
        let max = self.max_glyph_distance.unwrap_or(MAX_GLYPH_DISTANCE);
        (d <= max && clear).then_some(c)
    }

    /// Reads the coordinate line with this font: the first text line whose glyphs are all known
    /// and parse as a position.
    pub fn read(&self, bgra: &[u8], width: u32, height: u32) -> Option<[i32; 3]> {
        let (crop, cw, ch) = position_ocr_crop(bgra, width, height)?;
        self.read_ink(&crop, cw, ch)
    }

    /// Every text line as this font reads it, `?` for an unknown glyph: the receipt for a read
    /// that failed, so a misread can be told from a missing character.
    /// An unknown glyph is written `?[a/b]` with its two nearest characters.
    pub fn transcribe_ink(&self, crop: &[u8], cw: u32, ch: u32) -> Vec<String> {
        segment_lines(crop, cw, ch)
            .iter()
            .map(|line| {
                line.iter()
                    .map(|g| match self.classify(g) {
                        Some(c) => c.to_string(),
                        None => {
                            let r = self.rank(g);
                            let name = |i: usize| r.get(i).map_or('-', |(c, _)| *c);
                            format!("?[{}/{}]", name(0), name(1))
                        }
                    })
                    .collect()
            })
            .collect()
    }

    /// [`Self::read`] on an ink crop.
    pub fn read_ink(&self, crop: &[u8], cw: u32, ch: u32) -> Option<[i32; 3]> {
        self.read_ink_scored(crop, cw, ch).map(|(xyz, _)| xyz)
    }

    /// [`Self::read_ink`] with the worst (largest) glyph distance on the line that was read:
    /// 0 means every glyph matched its learned template pixel-exactly.
    pub fn read_ink_scored(&self, crop: &[u8], cw: u32, ch: u32) -> Option<([i32; 3], f64)> {
        segment_lines(crop, cw, ch).iter().find_map(|line| {
            let mut worst = 0f64;
            let text: String = line
                .iter()
                .map(|g| {
                    let c = self.classify(g)?;
                    worst = worst.max(self.rank(g).first().map_or(f64::MAX, |r| r.1));
                    Some(c)
                })
                .collect::<Option<String>>()?;
            // Glyph text has no spaces; re-insert the separators the parser needs.
            parse_position_text(&text.replace(',', ", ").replace(':', ": ")).map(|p| (p, worst))
        })
    }
}

/// Mean absolute cell difference between a learned glyph and `g`, the least over shifting `g`
/// by up to one cell in each direction. A glyph's left edge moves by a pixel with compression
/// halos; without the shift that jitter made `3` ambiguous in most frames of the recording.
/// Cells shifted in from outside the grid count as blank.
fn shifted_distance(mean: &[f64], g: &[u8]) -> f64 {
    let n = GLYPH_GRID as i32;
    if mean.len() != g.len() || g.len() != GLYPH_GRID * GLYPH_GRID {
        return f64::INFINITY;
    }
    let mut best = f64::INFINITY;
    for dy in -1..=1 {
        for dx in -1..=1 {
            let mut d = 0.0;
            for y in 0..n {
                for x in 0..n {
                    let (sx, sy) = (x + dx, y + dy);
                    let v = if (0..n).contains(&sx) && (0..n).contains(&sy) {
                        f64::from(g[(sy * n + sx) as usize])
                    } else {
                        0.0
                    };
                    d += (mean[(y * n + x) as usize] - v).abs();
                }
            }
            best = best.min(d / g.len() as f64);
        }
    }
    best
}

/// WinRT OCR fallback for when no font has been learned; `None` when absent or unreadable.
pub fn read_position_bgra(bgra: &[u8], width: u32, height: u32) -> Option<[i32; 3]> {
    let (crop, cw, ch) = position_ocr_crop(bgra, width, height)?;
    let (buf, ow, oh) =
        crate::winrt_ocr::pad_and_scale_bgra_for_ocr(&crop, cw, ch, 16, OCR_SCALE).ok()?;
    crate::ocr_words::recognize_lines(&buf, ow, oh)
        .ok()?
        .iter()
        .find_map(|l| parse_position_text(&l.text))
}

/// Joins the OCR lines that sit on the coordinate line's row, left to right, starting at the one
/// line in the frame's top-left quarter that contains `osition`. Tiled OCR splits the row at
/// wide gaps: the live 2560x1380 Bedrock frame (P49, 2026-12-09) read `Position: 291.` and
/// `92. 14` as two lines. A piece joins only if its vertical centre is within half the anchor's
/// height and it starts within two line heights of the previous piece's end. `None` when there
/// is no anchor or more than one.
pub fn position_row_text(
    lines: &[crate::ocr_words::OcrLine],
    width: u32,
    height: u32,
) -> Option<String> {
    position_row(lines, width, height).map(|(text, _)| text)
}

/// [`position_row_text`] with the joined row's bounds `[left, top, right, bottom]`.
pub fn position_row(
    lines: &[crate::ocr_words::OcrLine],
    width: u32,
    height: u32,
) -> Option<(String, [u32; 4])> {
    let mut anchors = lines.iter().filter(|l| {
        l.text.to_ascii_lowercase().contains("osition")
            && l.bounds[0] < width / 4
            && l.bounds[1] < height / 4
    });
    let anchor = anchors.next()?;
    if anchors.next().is_some() {
        return None;
    }
    let [al, at, _, ab] = anchor.bounds;
    let h = ab.saturating_sub(at).max(1);
    let mid = |b: [u32; 4]| (b[1] + b[3]) / 2;
    let mut row: Vec<&crate::ocr_words::OcrLine> = lines
        .iter()
        .filter(|l| {
            l.bounds[0] > anchor.bounds[0] && mid(l.bounds).abs_diff(mid(anchor.bounds)) <= h / 2
        })
        .collect();
    row.sort_by_key(|l| l.bounds[0]);
    let (mut text, mut end, mut top, mut bottom) = (anchor.text.clone(), anchor.bounds[2], at, ab);
    for piece in row {
        if piece.bounds[0] > end + 2 * h {
            break;
        }
        text.push(' ');
        text.push_str(&piece.text);
        end = end.max(piece.bounds[2]);
        top = top.min(piece.bounds[1]);
        bottom = bottom.max(piece.bounds[3]);
    }
    Some((text, [al, top, end, bottom]))
}

/// HUD coordinate text is white: every channel at least this bright counts as ink.
const ROW_WHITE_MIN_CHANNEL: u8 = 200;
/// The coordinate row as clean ink: dark text on white, at frame scale. The crop runs well past
/// the tiled row's end (tiled OCR can stop early or drop a digit), and on each crop row
/// everything past the HUD box's end is background: the box ends at the first run of
/// near-white pixels longer than a line height (wider than any glyph stroke), which is sky or
/// snow beside it. Strong ink only: 0 for text, 255 elsewhere.
pub fn row_ink_crop(
    bgra: &[u8],
    width: u32,
    height: u32,
    row: [u32; 4],
) -> Option<(Vec<u8>, u32, u32)> {
    row_ink_crop_within(bgra, width, height, row, width / 4)
}

/// [`row_ink_crop`] with the crop's right edge capped at `x_limit` instead of a quarter of the
/// frame width: a stored HUD band ([`crate::trial_burst::HudBand`]) is already only the left
/// quarter of the frame, so its own width is the limit.
pub fn row_ink_crop_within(
    bgra: &[u8],
    width: u32,
    height: u32,
    row: [u32; 4],
    x_limit: u32,
) -> Option<(Vec<u8>, u32, u32)> {
    let [l, t, r, b] = row;
    let h = b.saturating_sub(t).max(4);
    let (x0, y0) = (l.saturating_sub(h / 2), t.saturating_sub(h));
    let (x1, y1) = ((r + 8 * h).min(x_limit.min(width)), (b + h).min(height));
    let (cw, ch) = (x1.checked_sub(x0)?, y1.checked_sub(y0)?);
    if cw < 8 || ch < 8 || bgra.len() != (width as usize) * (height as usize) * 4 {
        return None;
    }
    let white = |x: u32, y: u32| {
        let i = ((y * width + x) * 4) as usize;
        bgra[i].min(bgra[i + 1]).min(bgra[i + 2]) >= ROW_WHITE_MIN_CHANNEL
    };
    let mut crop = Vec::with_capacity((cw * ch * 4) as usize);
    for y in y0..y1 {
        let mut box_end = x1;
        let mut run = 0u32;
        for x in x0..x1 {
            run = if white(x, y) { run + 1 } else { 0 };
            if run > h {
                box_end = x + 1 - run;
                break;
            }
        }
        for x in x0..x1 {
            let v = if x < box_end && white(x, y) { 0 } else { 255 };
            crop.extend_from_slice(&[v, v, v, 255]);
        }
    }
    Some((crop, cw, ch))
}

/// Every reader's result for the coordinate line on one frame. Two WinRT readings: tiled OCR
/// of the raw frame (split pieces rejoined, [`position_row`]) and OCR of that row's clean
/// white ink ([`row_ink_crop`], enlarged 2x); and `font`, the learned pixel matcher on the
/// same clean ink.
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize)]
pub struct PositionReads {
    pub tiled: Option<[i32; 3]>,
    pub clean_ocr: Option<[i32; 3]>,
    pub font: Option<[i32; 3]>,
    /// Worst glyph distance of the font read (0 = every glyph matched pixel-exactly).
    pub font_worst_distance: Option<f64>,
    /// The coordinate row's bounds (frame pixels), for reading later frames of the same HUD
    /// ([`crate::trial_burst`]) without another OCR pass.
    pub row_bounds: Option<[u32; 4]>,
}

/// Worst glyph distance at which the font stands on its own. Real live HUD glyphs re-match
/// their templates at 0; the unlearned `6` that misread as `8` scored 19 (see
/// [`LIVE_FONT_MAX_GLYPH_DISTANCE`]).
pub const FONT_ALONE_MAX_DISTANCE: f64 = 2.0;

impl PositionReads {
    /// The position, or `None`. The font is always required: it fails closed on glyphs it has
    /// not learned. Then:
    /// - every glyph within [`FONT_ALONE_MAX_DISTANCE`]: the font stands on its own;
    /// - a looser font read (up to the font's own limit) counts only if a WinRT reading agrees.
    ///
    /// WinRT never overrides an exact font read. In every live disagreement so far WinRT was
    /// wrong: the P-35 respawn (WinRT `225, 18, -54`, font and HUD `225, 108, -54`), superflat
    /// (`a, --60, 2` and `--681` for `0, -60, 0`) and mid-jump (`8, -59, 2` for `0, -59, 2`,
    /// 2026-12-09). The one font error, the unlearned `6`, was caught by its distance, not by
    /// WinRT. Motion plausibility (`position_plausibility`) still vetoes impossible reads.
    pub fn checked(&self) -> Option<[i32; 3]> {
        let f = self.font?;
        if self.font_worst_distance? <= FONT_ALONE_MAX_DISTANCE {
            return Some(f);
        }
        [self.tiled, self.clean_ocr].contains(&Some(f)).then_some(f)
    }

    /// Grades the three readers against a trusted position for the same frame (a reviewed
    /// memory read, or an owner-confirmed label) so their trust is earned from evidence
    /// instead of the hand-set rule in [`Self::checked`]. Never pass `checked()` itself as
    /// the truth: grading readers against their own consensus proves nothing.
    pub fn score_against(
        &self,
        scorecard: &mut maelstrom_core::reader_scorecard::ReaderScorecard,
        truth: [i32; 3],
        frame_seq: u64,
        source: &str,
    ) -> Result<Vec<maelstrom_core::reader_scorecard::ReadGrade>, String> {
        use maelstrom_core::reader_scorecard::{ReaderRead, TruthStamp};
        const FACT: &str = "hud.position";
        let read = |reader: &str, v: Option<[i32; 3]>| ReaderRead {
            reader_id: reader.to_string(),
            fact_id: FACT.to_string(),
            frame_seq,
            value: v.map(position_label),
        };
        let truth = TruthStamp {
            fact_id: FACT.to_string(),
            frame_seq,
            value: position_label(truth),
            source: source.to_string(),
            rect: self.row_bounds,
        };
        scorecard.record(
            &truth,
            &[
                read("winrt.tiled", self.tiled),
                read("winrt.clean", self.clean_ocr),
                read("font.position", self.font),
            ],
        )
    }
}

/// The coordinate line, cross-checked on one frame ([`PositionReads::checked`]).
pub fn read_position_checked(
    bgra: &[u8],
    width: u32,
    height: u32,
    font: &PositionFont,
) -> Option<[i32; 3]> {
    read_position_both(bgra, width, height, font).checked()
}

/// Upscale for WinRT on the clean row crop: at 2x it read live crops whole; 3x dropped
/// `108` and read commas as `1`.
const CLEAN_OCR_SCALE: u32 = 2;

/// Every reader on one frame ([`PositionReads`]).
pub fn read_position_both(
    bgra: &[u8],
    width: u32,
    height: u32,
    font: &PositionFont,
) -> PositionReads {
    let Ok(lines) = crate::ocr_words::recognize_lines_tiled(bgra, width, height) else {
        return PositionReads::default();
    };
    let Some((text, bounds)) = position_row(&lines, width, height) else {
        return PositionReads::default();
    };
    let Some((crop, cw, ch)) = row_ink_crop(bgra, width, height, bounds) else {
        return PositionReads {
            tiled: parse_position_text(&text),
            row_bounds: Some(bounds),
            ..PositionReads::default()
        };
    };
    let clean_ocr =
        crate::winrt_ocr::pad_and_scale_bgra_for_ocr(&crop, cw, ch, 16, CLEAN_OCR_SCALE)
            .ok()
            .and_then(|(buf, ow, oh)| crate::ocr_words::recognize_lines(&buf, ow, oh).ok())
            .and_then(|ls| ls.iter().find_map(|l| parse_position_text(&l.text)));
    let scored = font.read_ink_scored(&crop, cw, ch);
    PositionReads {
        tiled: parse_position_text(&text),
        clean_ocr,
        font: scored.map(|(p, _)| p),
        font_worst_distance: scored.map(|(_, d)| d),
        row_bounds: Some(bounds),
    }
}

/// Learns `font` glyphs from one frame whose coordinate line is known to read `label` (for
/// example "Position: 291, 92, 14", confirmed by a person from the frame image). Uses the same
/// row crop as [`read_position_checked`]. False if the row is not found or its glyph count
/// does not fit the label.
pub fn learn_row_font(
    font: &mut PositionFont,
    bgra: &[u8],
    width: u32,
    height: u32,
    label: &str,
) -> bool {
    let Ok(lines) = crate::ocr_words::recognize_lines_tiled(bgra, width, height) else {
        return false;
    };
    position_row(&lines, width, height)
        .and_then(|(_, bounds)| row_ink_crop(bgra, width, height, bounds))
        .is_some_and(|(crop, cw, ch)| font.learn_ink(&crop, cw, ch, label))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readers_are_graded_against_a_trusted_position_on_the_same_frame() {
        let reads = PositionReads {
            tiled: Some([225, 18, -54]),
            clean_ocr: None,
            font: Some([225, 108, -54]),
            font_worst_distance: Some(0.0),
            row_bounds: Some([4, 4, 300, 24]),
        };
        let mut card =
            maelstrom_core::reader_scorecard::ReaderScorecard::new(Default::default()).unwrap();
        let grades = reads
            .score_against(&mut card, [225, 108, -54], 7, "owner-label")
            .unwrap();
        use maelstrom_core::reader_scorecard::ReadGrade;
        assert_eq!(
            grades,
            vec![
                ReadGrade::Wrong { edits: 1 },
                ReadGrade::NoRead,
                ReadGrade::Exact
            ]
        );
        assert_eq!(
            card.tally("font.position", "hud.position").unwrap().exact,
            1
        );
    }

    fn ocr_line(text: &str, b: [u32; 4]) -> crate::ocr_words::OcrLine {
        crate::ocr_words::OcrLine {
            text: text.into(),
            bounds: b,
            words: Vec::new(),
        }
    }

    /// The live font the host reads the HUD with: learned by `--learn-row-font` from eight
    /// 2560x1380 Bedrock frames whose coordinate lines Claude read from the images on 2026-12-09
    /// (291, 92, 14 / 225, 108, -54 / 287, 94, 2 / 292, 92, 15 / 225, 112, -46, then superflat
    /// 0, -60, 3 / 0, -59, 2 / 2, -60, 1). The 3 came last: walking to z=3 was the first frame
    /// to show one, and until then it read as unknown (8 at distance 12), never as a digit.
    #[test]
    fn the_committed_live_font_parses_and_knows_its_digits() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../games/minecraft/position-font-live.json"
        );
        let font: PositionFont =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        for c in "0123456789,-:Position".chars() {
            assert!(font.glyphs.contains_key(&c), "missing {c:?}");
        }
        assert_eq!(font.max_glyph_distance, Some(LIVE_FONT_MAX_GLYPH_DISTANCE));
    }

    #[test]
    fn a_split_coordinate_row_is_rejoined_and_strays_stay_out() {
        // What tiled OCR read on the live P49 frame.
        let lines = [
            ocr_line("Minecraft", [29, 9, 91, 20]),
            ocr_line("Position: 291.", [9, 188, 198, 212]),
            ocr_line("92. 14", [213, 188, 300, 212]),
            ocr_line("Clays played:", [9, 224, 195, 248]),
            // Same height but far away: a different element, not part of the row.
            ocr_line("7", [1200, 190, 1210, 210]),
        ];
        let row = position_row_text(&lines, 2560, 1380).unwrap();
        assert_eq!(row, "Position: 291. 92. 14");
        assert_eq!(parse_position_text(&row), Some([291, 92, 14]));
        // No anchor, or two anchors: nothing.
        assert_eq!(position_row_text(&lines[2..], 2560, 1380), None);
        let two = [
            lines[1].clone(),
            ocr_line("Position: 1, 2, 3", [9, 300, 198, 320]),
        ];
        assert_eq!(position_row_text(&two, 2560, 1380), None);
        // An anchor outside the top-left quarter is not the HUD.
        let far = [ocr_line("Position: 1, 2, 3", [1500, 900, 1700, 920])];
        assert_eq!(position_row_text(&far, 2560, 1380), None);
    }

    /// Diagnostic, run by hand: learns a font from frames with person-confirmed labels, then
    /// prints both readers on other frames.
    /// `MAELSTROM_FONT_TRAIN='a.bgra=Position: 1, 2, 3|...' MAELSTROM_POS_FRAMES=b.bgra|c.bgra
    /// MAELSTROM_POS_WH=2560x1380 cargo test -p maelstrom-platform --lib position_frame_diagnostic
    /// -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn position_frame_diagnostic() {
        let wh = std::env::var("MAELSTROM_POS_WH").expect("MAELSTROM_POS_WH");
        let (w, h) = wh.split_once('x').expect("WxH");
        let (w, h): (u32, u32) = (w.parse().unwrap(), h.parse().unwrap());
        let mut font = PositionFont {
            max_glyph_distance: Some(LIVE_FONT_MAX_GLYPH_DISTANCE),
            ..Default::default()
        };
        for pair in std::env::var("MAELSTROM_FONT_TRAIN")
            .unwrap_or_default()
            .split('|')
        {
            let Some((p, label)) = pair.split_once('=') else {
                continue;
            };
            let bgra = std::fs::read(p).unwrap();
            println!(
                "learn {label:?}: {}",
                learn_row_font(&mut font, &bgra, w, h, label)
            );
        }
        println!("glyphs: {:?}", font.glyphs.keys().collect::<String>());
        for p in std::env::var("MAELSTROM_POS_FRAMES").unwrap().split('|') {
            let bgra = std::fs::read(p).unwrap();
            println!(
                "pos {p}: both={:?} checked={:?}",
                read_position_both(&bgra, w, h, &font),
                read_position_checked(&bgra, w, h, &font)
            );
            if let Some((_, b)) = crate::ocr_words::recognize_lines_tiled(&bgra, w, h)
                .ok()
                .and_then(|l| position_row(&l, w, h))
            {
                if let Some((crop, cw, ch)) = row_ink_crop(&bgra, w, h, b) {
                    if let Ok(dump) = std::env::var("MAELSTROM_POS_DUMP") {
                        let _ = std::fs::write(format!("{dump}_{cw}x{ch}.bgra"), &crop);
                        println!("  row {b:?} crop {cw}x{ch}");
                    }
                    for line in segment_lines(&crop, cw, ch) {
                        let ranks: Vec<String> = line
                            .iter()
                            .map(|g| {
                                let r = font.rank(g);
                                let d2 = r.get(1).map_or(f64::NAN, |x| x.1);
                                r.first().map_or("?".into(), |b| {
                                    format!("{}{:.0}/{:.2}", b.0, b.1, b.1 / d2)
                                })
                            })
                            .collect();
                        println!("  glyphs {}", ranks.join(" "));
                    }
                }
            }
        }
    }

    /// A grid with ink in the given `(x, y)` cells.
    fn glyph(cells: &[(usize, usize)]) -> GlyphBits {
        let mut g = vec![0u8; GLYPH_GRID * GLYPH_GRID];
        for (x, y) in cells {
            g[y * GLYPH_GRID + x] = 255;
        }
        g
    }

    fn font_of(chars: &[(char, &GlyphBits)]) -> PositionFont {
        let mut f = PositionFont::default();
        for (c, g) in chars {
            f.glyphs
                .insert(*c, (g.iter().map(|v| u32::from(*v)).collect(), 1));
        }
        f
    }

    /// A star far right of the text on the same row is not a glyph of the line (night
    /// superflat frame: an extra trailing glyph voided the read).
    #[test]
    fn a_blob_past_a_wide_gap_is_not_part_of_the_text_line() {
        let (cw, ch) = (100u32, 10u32);
        let mut crop = vec![255u8; (cw * ch * 4) as usize];
        let mut ink = |x0: u32, x1: u32| {
            for y in 0..ch {
                for x in x0..x1 {
                    crop[((y * cw + x) * 4) as usize] = 0;
                }
            }
        };
        ink(2, 5); // glyph
        ink(9, 12); // next glyph, a normal gap away
        ink(60, 62); // "star", 48 px (4.8 line heights) further on
        let lines = segment_lines(&crop, cw, ch);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].len(), 2, "the far blob must not join the line");
    }
    /// The cross-check rule on the live cases: exact font glyphs stand even against WinRT
    /// (which was wrong every time they disagreed); a looser font read needs WinRT to agree.
    #[test]
    fn exact_font_reads_stand_and_looser_ones_need_winrt_agreement() {
        let reads = |tiled, clean_ocr, font, worst| PositionReads {
            tiled,
            clean_ocr,
            font,
            font_worst_distance: worst,
            row_bounds: None,
        };
        // P-35 respawn: both WinRT readings said 18, the font 108; the HUD showed 108.
        let wrong = Some([225, 18, -54]);
        let font = Some([225, 108, -54]);
        assert_eq!(reads(wrong, wrong, font, Some(0.0)).checked(), font);
        // Mid-jump superflat: WinRT read the slashed 0 as 8.
        let jump = Some([0, -59, 2]);
        assert_eq!(
            reads(None, Some([8, -59, 2]), jump, Some(0.0)).checked(),
            jump
        );
        // A looser font read: confirmed by WinRT agreement, else unknown.
        let p = Some([287, 94, 2]);
        assert_eq!(reads(p, None, p, Some(6.0)).checked(), p);
        assert_eq!(reads(None, None, p, Some(6.0)).checked(), None);
        assert_eq!(reads(wrong, None, p, Some(6.0)).checked(), None);
        // WinRT alone never counts.
        assert_eq!(reads(p, p, None, None).checked(), None);
    }
    /// The live font's own limit turns a near-miss into unknown: a box with one extra bar (an
    /// unlearned `6` against a learned `8` in miniature) matches under the recording default
    /// and not under [`LIVE_FONT_MAX_GLYPH_DISTANCE`].
    #[test]
    fn the_live_font_limit_refuses_a_glyph_it_never_learned() {
        let outline: Vec<_> = (2..10)
            .flat_map(|i| [(2, i), (9, i), (i, 2), (i, 9)])
            .collect();
        let mut extra = outline.clone();
        extra.extend((3..9).map(|x| (x, 5)));
        let mut font = font_of(&[('8', &glyph(&outline))]);
        assert_eq!(font.classify(&glyph(&outline)), Some('8'));
        assert_eq!(font.classify(&glyph(&extra)), Some('8'));
        font.max_glyph_distance = Some(LIVE_FONT_MAX_GLYPH_DISTANCE);
        assert_eq!(font.classify(&glyph(&outline)), Some('8'));
        assert_eq!(font.classify(&glyph(&extra)), None);
    }

    #[test]
    fn a_one_cell_shift_still_matches_and_an_ambiguous_glyph_is_unknown() {
        // A vertical bar and a box outline: distinct shapes.
        let bar: Vec<_> = (2..10).map(|y| (5, y)).collect();
        let outline: Vec<_> = (2..10)
            .flat_map(|y| [(2, y), (8, y)])
            .chain((2..9).flat_map(|x| [(x, 2), (x, 9)]))
            .collect();
        let (bar_g, outline_g) = (glyph(&bar), glyph(&outline));
        let font = font_of(&[('1', &bar_g), ('0', &outline_g)]);
        // The same bar one column to the right (halo jitter) is still a '1'.
        let shifted: Vec<_> = (2..10).map(|y| (6, y)).collect();
        assert_eq!(font.classify(&glyph(&shifted)), Some('1'));
        // Two near-identical templates: a glyph between them is refused, not guessed.
        let mut bar_plus = bar.clone();
        bar_plus.push((6, 5));
        let close = font_of(&[('8', &bar_g), ('9', &glyph(&bar_plus))]);
        let mut between = bar_g.clone();
        between[5 * GLYPH_GRID + 6] = 128;
        assert_eq!(close.classify(&between), None);
        assert_eq!(close.classify(&bar_g), Some('8'));
        assert!(font.transcribe_ink(&[], 0, 0).is_empty());
    }

    #[test]
    fn clean_and_misread_lines_parse() {
        assert_eq!(
            parse_position_text("Position: 83, 65, -21"),
            Some([83, 65, -21])
        );
        assert_eq!(
            parse_position_text("rosition: 83. 65. \u{2014}21"),
            Some([83, 65, -21])
        );
        assert_eq!(
            parse_position_text("Position: 348, 63, - 148"),
            Some([348, 63, -148])
        );
        assert_eq!(
            parse_position_text("Position: -1O2, 7O, 5"),
            Some([-102, 70, 5])
        );
        assert_eq!(
            parse_position_text(&position_label([1, -2, 3])),
            Some([1, -2, 3])
        );
    }

    #[test]
    fn incomplete_or_implausible_lines_are_refused() {
        // The live WinRT misreads that dropped z or garbled digits must not become a guess.
        assert_eq!(parse_position_text("rosition: 83. 65."), None);
        assert_eq!(parse_position_text("Position: SS,"), None);
        assert_eq!(parse_position_text("Position: 831 SSI \u{2014}Zi"), None);
        assert_eq!(parse_position_text("Days played: 0"), None);
        assert_eq!(parse_position_text("Position: 1, 999, 2"), None);
        assert_eq!(parse_position_text("Position: 1, 2, 3, 4"), None);
    }

    /// Paints `text` in a 3x5 block font as white HUD text on a gray box, frame 800x200.
    fn hud_frame(text: &str) -> (Vec<u8>, u32, u32) {
        // Bitmaps for the characters the tests use (3 wide, 5 tall, row-major).
        fn bitmap(c: char) -> [u8; 15] {
            match c {
                '1' => [0, 1, 0, 1, 1, 0, 0, 1, 0, 0, 1, 0, 1, 1, 1],
                '2' => [1, 1, 1, 0, 0, 1, 1, 1, 1, 1, 0, 0, 1, 1, 1],
                '3' => [1, 1, 1, 0, 0, 1, 0, 1, 1, 0, 0, 1, 1, 1, 1],
                '-' => [0, 0, 0, 0, 0, 0, 1, 1, 1, 0, 0, 0, 0, 0, 0],
                ',' => [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 1, 0, 0],
                ':' => [0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0],
                'P' => [1, 1, 1, 1, 0, 1, 1, 1, 1, 1, 0, 0, 1, 0, 0],
                'o' => [0, 0, 0, 1, 1, 1, 1, 0, 1, 1, 0, 1, 1, 1, 1],
                's' => [0, 0, 0, 1, 1, 1, 1, 1, 0, 0, 1, 1, 1, 1, 1],
                'i' => [0, 1, 0, 0, 0, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0],
                't' => [0, 1, 0, 1, 1, 1, 0, 1, 0, 0, 1, 0, 0, 1, 1],
                'n' => [0, 0, 0, 1, 1, 0, 1, 0, 1, 1, 0, 1, 1, 0, 1],
                _ => [0; 15],
            }
        }
        let (w, h, s) = (800u32, 200u32, 2u32);
        let mut f = vec![0u8; (w * h * 4) as usize];
        for (i, p) in f.chunks_exact_mut(4).enumerate() {
            let (x, y) = (i as u32 % w, i as u32 / w);
            let in_box = (20..36).contains(&y) && x < 180;
            p.copy_from_slice(if in_box {
                &[177, 151, 131, 255]
            } else {
                &[60, 160, 90, 255]
            });
        }
        let mut cx = 2u32;
        for c in text.chars() {
            if c == ' ' {
                cx += 2 * s;
                continue;
            }
            let b = bitmap(c);
            for (k, on) in b.iter().enumerate() {
                if *on == 1 {
                    let (gx, gy) = (k as u32 % 3, k as u32 / 3);
                    for dy in 0..s {
                        for dx in 0..s {
                            let (x, y) = (cx + gx * s + dx, 23 + gy * s + dy);
                            let i = ((y * w + x) * 4) as usize;
                            f[i..i + 4].copy_from_slice(&[250, 250, 250, 255]);
                        }
                    }
                }
            }
            cx += 4 * s;
        }
        (f, w, h)
    }

    #[test]
    fn a_font_learned_from_labelled_frames_reads_new_values() {
        let mut font = PositionFont::default();
        for xyz in [[12, 3, -21], [31, 2, 13], [-3, 1, 2]] {
            let (f, w, h) = hud_frame(&position_label(xyz));
            assert!(font.learn(&f, w, h, &position_label(xyz)), "{xyz:?}");
        }
        // A value never seen as a whole, built from learned glyphs.
        let (f, w, h) = hud_frame(&position_label([-21, 3, 32]));
        assert_eq!(font.read(&f, w, h), Some([-21, 3, 32]));
        // A wrong label (glyph count mismatch) teaches nothing.
        let (f, w, h) = hud_frame(&position_label([1, 2, 3]));
        assert!(!font.learn(&f, w, h, "Position: 11, 2, 3"));
    }

    #[test]
    fn crop_keeps_only_text_inside_the_box_and_rejects_bad_frames() {
        let (f, w, h) = hud_frame("Position: 1, 2, 3");
        let (c, cw, ch) = position_ocr_crop(&f, w, h).unwrap();
        assert_eq!((cw, ch), (200, 44));
        let lines = segment_lines(&c, cw, ch);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].len(), "Position:1,2,3".len());
        assert!(position_ocr_crop(&f[4..], w, h).is_none());
    }
}

/// Manual check on saved frames: `POSITION_HUD_FRAME=<bgra> POSITION_HUD_SIZE=1280x690
/// cargo test -p maelstrom-platform --lib position_hud::live_frame -- --ignored --nocapture`.
#[cfg(test)]
mod live_frame {
    #[test]
    #[ignore = "needs a saved frame path in POSITION_HUD_FRAME"]
    fn reads_a_saved_frame() {
        let path = std::env::var("POSITION_HUD_FRAME").expect("POSITION_HUD_FRAME");
        let size = std::env::var("POSITION_HUD_SIZE").expect("POSITION_HUD_SIZE");
        let (w, h) = size.split_once('x').expect("WxH");
        let (w, h): (u32, u32) = (w.parse().expect("w"), h.parse().expect("h"));
        let f = std::fs::read(&path).expect("read frame");
        // POSITION_HUD_FULL_WIDTH set: the frame is already the HUD corner of a frame that wide.
        let (crop, cw, ch) = match std::env::var("POSITION_HUD_FULL_WIDTH") {
            Ok(full) => super::ink_crop(&f, w, h, w, h, full.parse().expect("full width")),
            Err(_) => super::position_ocr_crop(&f, w, h),
        }
        .expect("crop");
        std::fs::write(format!("{path}.crop_{cw}x{ch}.bgra"), &crop).expect("write crop");
        for (i, l) in super::segment_lines(&crop, cw, ch).iter().enumerate() {
            println!("line {i}: {} glyphs", l.len());
        }
        println!("winrt: {:?}", super::read_position_bgra(&f, w, h));
    }
}
