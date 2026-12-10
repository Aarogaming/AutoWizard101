//! Frame-burst recording for a calibration trial: every frame the game presents between the
//! press and the end of the settle window, not just one frame before and one after.
//!
//! Why: a P-48 trial graded two still frames, so it sampled the game at under one frame per
//! second. A jump is up and down in about 0.6 s; whether the after frame caught it depended on
//! luck (owner, 2026-12-09: "a 60fps+ game ... keep up with the speed of human perception").
//! The host's hold and settle loops poll an injected clock every <= 10 ms; run-card offers the
//! newest WGC frame to a [`BurstRecorder`] on each poll, so recording costs no thread and no
//! ambient call, and runs only while the trial already owns the input lease.
//!
//! The capture loop only copies: a downscaled thumbnail (motion timeline) and, for position
//! trials, the raw rows of the HUD coordinate line ([`HudBand`]). Reading the coordinates
//! happens after the trial ([`read_band_positions`]): reading inside the loop held the burst
//! to about 25 fps against 47 without. Bounded: at most `max_frames` frames. Fails closed: a
//! frame whose HUD cannot be read pixel-exactly simply has no position; nothing here sends
//! input.

use maelstrom_core::data_service::{CallSpec, ModuleRegistry};
use std::cell::{Cell, RefCell};

/// Registered so run-card's burst timeline is an accountable capability.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.vision.trial-burst",
        inputs: &["wgc-frames", "hud-row"],
        outputs: &["burst-summary"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &["platform.vision.position-hud"],
};

/// Widest thumbnail kept per frame. 320 px of a 2560 px frame still shows any motion larger
/// than an 8 px block; at 240 frames thumbnails plus HUD bands stay near 100 MB.
pub const BURST_THUMB_MAX_W: u32 = 320;

/// Frames kept per trial: four seconds at 60 fps, enough for a long measured walk.
pub const BURST_MAX_FRAMES: usize = 240;

/// Thumbnail mean absolute RGB difference (0-255) above which a frame counts as changed from
/// the first frame. Live idle superflat frames differed by 0.3-0.6 between captures; a look,
/// step or jump changed them by 2.4 and up.
pub const MOTION_ONSET_MAD: f64 = 1.5;

/// The strip of frame rows holding the HUD coordinate line, left quarter of the frame only
/// (the HUD box sits in the top-left corner), as [`crate::position_hud::row_ink_crop`] needs
/// it: rows `y0 .. y0 + h`, columns `0 .. w`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HudBand {
    pub y0: u32,
    pub w: u32,
    pub h: u32,
}

impl HudBand {
    /// The band around the coordinate row `row` (`[l, t, r, b]` frame pixels) of a
    /// `width` x `height` frame: one text height of margin above and below, matching the
    /// row crop.
    pub fn around_row(row: [u32; 4], width: u32, height: u32) -> Option<Self> {
        let [_, t, _, b] = row;
        let th = b.saturating_sub(t).max(4);
        let y0 = t.saturating_sub(th);
        let y1 = (b + th).min(height);
        let w = width / 4;
        (y1 > y0 && w > 0).then_some(Self { y0, w, h: y1 - y0 })
    }

    /// `row` in band coordinates.
    pub fn row_in_band(&self, row: [u32; 4]) -> [u32; 4] {
        let [l, t, r, b] = row;
        [l, t - self.y0.min(t), r, b - self.y0.min(b)]
    }

    /// Copies the band out of a full `width`-wide BGRA frame; `None` if it does not fit.
    pub fn copy_from(&self, bgra: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
        if self.y0 + self.h > height
            || self.w > width
            || bgra.len() != (width as usize) * (height as usize) * 4
        {
            return None;
        }
        let mut out = Vec::with_capacity((self.w * self.h * 4) as usize);
        for y in self.y0..self.y0 + self.h {
            let i = (y as usize * width as usize) * 4;
            out.extend_from_slice(&bgra[i..i + self.w as usize * 4]);
        }
        Some(out)
    }
}

/// One recorded frame.
#[derive(Debug, Clone, PartialEq)]
pub struct BurstFrame {
    /// DWM presentation time of the frame (ms), from WGC.
    pub present_ms: u64,
    pub frame_seq: u64,
    pub thumb: Vec<u8>,
    pub thumb_w: u32,
    pub thumb_h: u32,
    /// Raw HUD band rows ([`HudBand`]), when the recorder has one.
    pub hud: Option<Vec<u8>>,
    /// HUD coordinates on this frame, filled by [`read_band_positions`].
    pub xyz: Option<[i32; 3]>,
}

/// Collects frames offered from the host's polling loops. Interior mutability because the
/// loops take `Fn` clocks.
#[derive(Debug)]
pub struct BurstRecorder {
    frames: RefCell<Vec<BurstFrame>>,
    last_seq: Cell<u64>,
    max_frames: usize,
    thumb_max_w: u32,
    band: Option<HudBand>,
}

impl BurstRecorder {
    pub fn new(max_frames: usize, thumb_max_w: u32, band: Option<HudBand>) -> Self {
        Self {
            frames: RefCell::new(Vec::new()),
            last_seq: Cell::new(0),
            max_frames,
            thumb_max_w: thumb_max_w.max(1),
            band,
        }
    }

    /// Whether another frame would still be kept.
    pub fn wants_more(&self) -> bool {
        self.frames.borrow().len() < self.max_frames
    }

    /// Records `bgra` (`width` x `height`) unless it repeats the last frame's sequence number
    /// or the burst is full. Copies only; reads nothing.
    pub fn offer(&self, bgra: &[u8], width: u32, height: u32, frame_seq: u64, present_ms: u64) {
        if frame_seq != 0 && frame_seq == self.last_seq.get() || !self.wants_more() {
            return;
        }
        self.last_seq.set(frame_seq);
        let Some((thumb, thumb_w, thumb_h)) = downscale_bgra(bgra, width, height, self.thumb_max_w)
        else {
            return;
        };
        let hud = self.band.and_then(|b| b.copy_from(bgra, width, height));
        self.frames.borrow_mut().push(BurstFrame {
            present_ms,
            frame_seq,
            thumb,
            thumb_w,
            thumb_h,
            hud,
            xyz: None,
        });
    }

    /// The recorded frames, in capture order.
    pub fn into_frames(self) -> Vec<BurstFrame> {
        self.frames.into_inner()
    }
}

/// Reads the coordinates on every frame's stored HUD band with the learned font alone, kept
/// only when every glyph matched within
/// [`crate::position_hud::FONT_ALONE_MAX_DISTANCE`] (pixel-exact on live frames). `row` is
/// the coordinate row found on the trial's before frame, in frame pixels.
pub fn read_band_positions(
    frames: &mut [BurstFrame],
    band: HudBand,
    row: [u32; 4],
    font: &crate::position_hud::PositionFont,
) {
    let row = band.row_in_band(row);
    for f in frames.iter_mut() {
        let Some(hud) = f.hud.as_ref() else {
            continue;
        };
        f.xyz = crate::position_hud::row_ink_crop_within(hud, band.w, band.h, row, band.w)
            .and_then(|(crop, cw, ch)| font.read_ink_scored(&crop, cw, ch))
            .filter(|(_, worst)| *worst <= crate::position_hud::FONT_ALONE_MAX_DISTANCE)
            .map(|(xyz, _)| xyz);
    }
}

/// Nearest-neighbour downscale to at most `max_w` wide, keeping the aspect ratio. `None` when
/// the buffer does not hold `width * height * 4` bytes.
pub fn downscale_bgra(
    bgra: &[u8],
    width: u32,
    height: u32,
    max_w: u32,
) -> Option<(Vec<u8>, u32, u32)> {
    if width == 0 || height == 0 || bgra.len() != (width as usize) * (height as usize) * 4 {
        return None;
    }
    let step = width.div_ceil(max_w.max(1)).max(1);
    let (tw, th) = (width / step, height / step);
    let mut out = Vec::with_capacity((tw * th * 4) as usize);
    for ty in 0..th {
        let row = (ty * step) as usize * width as usize;
        for tx in 0..tw {
            let i = (row + (tx * step) as usize) * 4;
            out.extend_from_slice(&bgra[i..i + 4]);
        }
    }
    Some((out, tw, th))
}

/// Mean absolute RGB difference of two same-size thumbnails, or `None` if sizes differ.
pub fn thumb_mad(a: &[u8], b: &[u8]) -> Option<f64> {
    if a.len() != b.len() || a.is_empty() {
        return None;
    }
    let (mut sum, mut n) = (0u64, 0u64);
    for (pa, pb) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0.iter()) {
        for c in 0..3 {
            sum += u64::from(pa[c].abs_diff(pb[c]));
            n += 1;
        }
    }
    Some(sum as f64 / n.max(1) as f64)
}

/// What a burst shows about one trial.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct BurstSummary {
    pub frames: usize,
    /// First to last frame, by presentation time (ms).
    pub span_ms: u64,
    /// Frames per second actually recorded over `span_ms`.
    pub fps: f64,
    /// Presentation ms after the first frame at which the picture first changed by more than
    /// [`MOTION_ONSET_MAD`]; `None` if it never did.
    pub motion_onset_ms: Option<u64>,
    /// Largest thumbnail change from the first frame.
    pub peak_mad: f64,
    /// `(ms after first frame, xyz)` for every frame whose coordinates were read.
    pub positions: Vec<(u64, [i32; 3])>,
    /// Highest Y read during the burst.
    pub peak_y: Option<i32>,
    /// Horizontal blocks from the first read to the last.
    pub distance_blocks: Option<f64>,
    /// Horizontal speed between the first and last block crossing (blocks per second); `None`
    /// with fewer than two crossings.
    pub speed_bps: Option<f64>,
    /// How far the direction of travel turned between the first and last third of the
    /// crossings, in degrees, positive clockwise seen from above (Minecraft yaw: turning right).
    /// `None` without at least six block crossings. Integer coordinates make it coarse: on a
    /// 17-block walk one block of rounding is about 3 degrees.
    pub heading_change_deg: Option<f64>,
}

/// Summarises recorded frames (empty input gives a zero summary).
pub fn summarize(frames: &[BurstFrame]) -> BurstSummary {
    let t0 = frames.first().map_or(0, |f| f.present_ms);
    let span_ms = frames.last().map_or(0, |f| f.present_ms.saturating_sub(t0));
    let fps = if span_ms > 0 && frames.len() > 1 {
        (frames.len() - 1) as f64 * 1000.0 / span_ms as f64
    } else {
        0.0
    };
    let (mut motion_onset_ms, mut peak_mad) = (None, 0f64);
    if let Some(first) = frames.first() {
        for f in &frames[1..] {
            let Some(m) = thumb_mad(&first.thumb, &f.thumb) else {
                continue;
            };
            peak_mad = peak_mad.max(m);
            if motion_onset_ms.is_none() && m > MOTION_ONSET_MAD {
                motion_onset_ms = Some(f.present_ms.saturating_sub(t0));
            }
        }
    }
    let positions: Vec<(u64, [i32; 3])> = frames
        .iter()
        .filter_map(|f| f.xyz.map(|p| (f.present_ms.saturating_sub(t0), p)))
        .collect();
    let peak_y = positions.iter().map(|(_, p)| p[1]).max();
    let (distance_blocks, speed_bps) = walk_speed(&positions);
    let heading_change_deg = heading_change_deg(&positions);
    BurstSummary {
        frames: frames.len(),
        span_ms,
        fps,
        motion_onset_ms,
        peak_mad,
        positions,
        peak_y,
        distance_blocks,
        speed_bps,
        heading_change_deg,
    }
}

/// Total horizontal distance (first read to last read), and the speed between the first and
/// the last block crossing. Crossing to crossing removes the integer rounding at both ends and
/// the time spent standing before the press took effect or after it ended: the live 2 s walk
/// read 3.71 b/s timed to the end of the settle and 4.36 b/s crossing to crossing, against
/// Minecraft's 4.317 b/s walking speed.
fn walk_speed(positions: &[(u64, [i32; 3])]) -> (Option<f64>, Option<f64>) {
    let (Some(&(_, first)), Some(&(_, last))) = (positions.first(), positions.last()) else {
        return (None, None);
    };
    let horizontal =
        |a: [i32; 3], b: [i32; 3]| f64::from(b[0] - a[0]).hypot(f64::from(b[2] - a[2]));
    // A crossing: a read whose block differs from the read before it.
    let crossings: Vec<(u64, [i32; 3])> = positions
        .windows(2)
        .filter(|w| w[0].1[0] != w[1].1[0] || w[0].1[2] != w[1].1[2])
        .map(|w| w[1])
        .collect();
    let speed = match (crossings.first(), crossings.last()) {
        (Some(&(t0, a)), Some(&(t1, b))) if t1 > t0 => {
            Some(horizontal(a, b) * 1000.0 / (t1 - t0) as f64)
        }
        _ => None,
    };
    (Some(horizontal(first, last)), speed)
}

/// Signed turn of the direction of travel ([`BurstSummary::heading_change_deg`]). Heading is
/// Minecraft yaw: `atan2(-dx, dz)` (x east, z south), so turning right increases it.
fn heading_change_deg(positions: &[(u64, [i32; 3])]) -> Option<f64> {
    let crossings: Vec<[i32; 3]> = positions
        .windows(2)
        .filter(|w| w[0].1[0] != w[1].1[0] || w[0].1[2] != w[1].1[2])
        .map(|w| w[1].1)
        .collect();
    if crossings.len() < 6 {
        return None;
    }
    let third = crossings.len() / 3;
    let heading = |a: [i32; 3], b: [i32; 3]| {
        f64::from(-(b[0] - a[0]))
            .atan2(f64::from(b[2] - a[2]))
            .to_degrees()
    };
    let first = heading(crossings[0], crossings[third]);
    let last = heading(
        crossings[crossings.len() - 1 - third],
        crossings[crossings.len() - 1],
    );
    let mut d = last - first;
    while d > 180.0 {
        d -= 360.0;
    }
    while d <= -180.0 {
        d += 360.0;
    }
    Some(d)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(w: u32, h: u32, v: u8) -> Vec<u8> {
        (0..w * h).flat_map(|_| [v, v, v, 255]).collect()
    }

    /// Thumbnails stay within the width bound and keep the aspect ratio.
    #[test]
    fn downscale_bounds_width_and_rejects_bad_buffers() {
        let (t, w, h) = downscale_bgra(&flat(2560, 1380, 9), 2560, 1380, 640).unwrap();
        assert_eq!((w, h), (640, 345));
        assert_eq!(t.len(), (640 * 345 * 4) as usize);
        assert!(downscale_bgra(&[0; 10], 2560, 1380, 640).is_none());
    }

    /// Repeated frames are dropped, the cap holds, and the summary finds the onset, the frame
    /// rate and the peak Y of a jump.
    #[test]
    fn a_jump_burst_shows_onset_rate_and_peak() {
        let rec = BurstRecorder::new(5, 64, None);
        let ys = [-60, -60, -59, -59, -60, -60];
        for (i, _) in ys.iter().enumerate() {
            let v = if i >= 2 { 60 } else { 20 };
            let seq = i as u64 + 1;
            rec.offer(&flat(64, 32, v), 64, 32, seq, 1000 + 16 * i as u64);
            // The same frame offered again is ignored.
            rec.offer(&flat(64, 32, v), 64, 32, seq, 1000 + 16 * i as u64);
        }
        let mut frames = rec.into_frames();
        assert_eq!(frames.len(), 5, "capped at max_frames");
        for (f, y) in frames.iter_mut().zip(ys) {
            f.xyz = Some([0, y, 2]);
        }
        let s = summarize(&frames);
        assert_eq!(s.span_ms, 64);
        assert!((s.fps - 62.5).abs() < 0.01, "{}", s.fps);
        assert_eq!(s.motion_onset_ms, Some(32));
        assert_eq!(s.peak_y, Some(-59));
        assert_eq!(s.distance_blocks, Some(0.0));
        assert_eq!(s.speed_bps, None);
    }

    /// A walk that bends from due south (+z) to due west (-x) turned right by 90 degrees; a
    /// straight walk turned 0; too few crossings give nothing.
    #[test]
    fn heading_change_follows_the_bend_of_the_path() {
        let mut pos = Vec::new();
        let mut t = 0;
        for z in 0..=6 {
            pos.push((t, [0, -60, z]));
            t += 100;
        }
        for x in 1..=6 {
            pos.push((t, [-x, -60, 6]));
            t += 100;
        }
        let d = heading_change_deg(&pos).unwrap();
        assert!((d - 90.0).abs() < 1e-9, "{d}");
        let straight: Vec<_> = (0..10).map(|z| (z as u64 * 100, [0, -60, z])).collect();
        assert_eq!(heading_change_deg(&straight), Some(0.0));
        assert_eq!(heading_change_deg(&straight[..4]), None);
    }
    /// A walk: speed runs crossing to crossing, so standing before and after does not count.
    #[test]
    fn a_walk_burst_measures_speed() {
        let pos = [
            (0, [0, -60, 0]),
            (100, [0, -60, 0]),
            (350, [0, -60, 1]),
            (600, [0, -60, 2]),
            (1100, [0, -60, 4]),
            (1900, [0, -60, 4]),
        ];
        let (d, v) = walk_speed(&pos);
        assert_eq!(d, Some(4.0));
        assert!((v.unwrap() - 4.0).abs() < 1e-9, "{v:?}");
    }

    /// The band copy and its row translation line up with the frame.
    #[test]
    fn a_hud_band_copies_the_rows_around_the_row() {
        let band = HudBand::around_row([9, 188, 264, 212], 2560, 1380).unwrap();
        assert_eq!(
            band,
            HudBand {
                y0: 164,
                w: 640,
                h: 72
            }
        );
        assert_eq!(band.row_in_band([9, 188, 264, 212]), [9, 24, 264, 48]);
        let mut frame = flat(2560, 1380, 0);
        let i = ((170 * 2560 + 5) * 4) as usize;
        frame[i] = 77;
        let copy = band.copy_from(&frame, 2560, 1380).unwrap();
        assert_eq!(copy.len(), 640 * 72 * 4);
        assert_eq!(copy[((6 * 640 + 5) * 4) as usize], 77);
    }

    /// No frames: a zero summary, never a panic.
    #[test]
    fn an_empty_burst_summarises_to_nothing() {
        let s = summarize(&[]);
        assert_eq!((s.frames, s.span_ms, s.fps), (0, 0, 0.0));
        assert_eq!(s.motion_onset_ms, None);
        assert_eq!(s.distance_blocks, None);
    }
}
