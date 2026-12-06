//! Screen-only player for the Signal drills. Input is full viewport BGRA; the
//! controller receives only the requested mode and viewport dimensions.
use maelstrom_reflex::template_finder::{connected_pixel_regions, PixelRect};
use std::io::{self, Read, Write};

#[derive(Clone, PartialEq, Eq)]
struct Tile {
    x: usize,
    y: usize,
    fill: [u8; 3],
    glyph: Vec<u8>,
    area: usize,
    ink: usize,
}

fn observe(frame: &[u8], width: usize, height: usize) -> Option<Vec<Tile>> {
    let background = &frame[..3];
    let mut boxes = connected_pixel_regions(
        frame,
        width,
        height,
        |b, g, r, _| [b, g, r] != background,
        |w, h, count| w >= 60 && h >= 35 && w < 2 * h && w > h && count > w * h * 3 / 4,
    );
    boxes.sort_by_key(|r| (r.top, r.left));
    // Other controls may also have a rectangular border. Require three aligned rows of four.
    let grids: Vec<_> = boxes
        .windows(12)
        .filter(|grid| {
            let first = grid[0];
            grid.iter().enumerate().all(|(i, r)| {
                r.width().abs_diff(first.width()) <= 2
                    && r.height().abs_diff(first.height()) <= 2
                    && r.left.abs_diff(grid[i % 4].left) <= 2
                    && r.top.abs_diff(grid[i / 4 * 4].top) <= 2
                    && (i % 4 == 0 || r.left > grid[i - 1].right)
                    && (i < 4 || r.top > grid[i - 4].bottom)
            })
        })
        .collect();
    let [grid] = grids.as_slice() else {
        return None;
    };
    let mut tiles = Vec::new();
    for PixelRect {
        left,
        top,
        right,
        bottom,
    } in grid.iter().copied()
    {
        let (x, y) = ((left + right) / 2, (top + bottom) / 2);
        let offset = 4 * (y * width + left + (right - left) / 4);
        let fill: [u8; 3] = frame[offset..offset + 3].try_into().ok()?;
        let mut contrast = Vec::new();
        let radius = (bottom - top) / 3;
        let mut peak = 0;
        for yy in y.saturating_sub(radius)..height.min(y + radius) {
            for xx in x.saturating_sub(radius)..width.min(x + radius) {
                let i = 4 * (yy * width + xx);
                let d = (0..3).map(|c| frame[i + c].abs_diff(fill[c])).max()?;
                peak = peak.max(d);
                contrast.push((xx, yy, d));
            }
        }
        if peak < 10 {
            return None;
        }
        let pts: Vec<_> = contrast
            .into_iter()
            .filter(|p| p.2 > peak / 2)
            .map(|(x, y, _)| (x, y))
            .collect();
        let xmin = pts.iter().map(|p| p.0).min()?;
        let xmax = pts.iter().map(|p| p.0).max()?;
        let ymin = pts.iter().map(|p| p.1).min()?;
        let ymax = pts.iter().map(|p| p.1).max()?;
        let (w, h) = (xmax - xmin + 1, ymax - ymin + 1);
        // Compare occupancy in a common glyph space across antialiasing and fractional placements.
        let mut ink = vec![0u8; w * h];
        for &(xx, yy) in &pts {
            ink[(yy - ymin) * w + xx - xmin] = 1;
        }
        let mut glyph = Vec::with_capacity(16 * 24);
        for row in 0..24 {
            for col in 0..16 {
                let mut occupied = 0;
                for dy in 0..2 {
                    for dx in 0..2 {
                        let sx = (4 * col + 2 * dx + 1) * w / 64;
                        let sy = (4 * row + 2 * dy + 1) * h / 96;
                        occupied += ink[sy * w + sx];
                    }
                }
                glyph.push(occupied);
            }
        }
        tiles.push(Tile {
            x,
            y,
            fill,
            glyph,
            area: w * h,
            ink: pts.len(),
        });
    }
    Some(tiles)
}

fn glyph_matches(a: &[u8], b: &[u8]) -> bool {
    // A short distinctive stroke (such as the foot of E) can disappear in a whole-face average.
    // Require comparable ink coverage within each horizontal quarter as well.
    a.len() == b.len()
        && a.chunks(96).zip(b.chunks(96)).all(|(left, right)| {
            let coverage = |band: &[u8]| band.iter().map(|&v| usize::from(v)).sum::<usize>();
            coverage(left).abs_diff(coverage(right)) <= left.len() / 3
        })
        && a.iter()
            .zip(b)
            .map(|(x, y)| x.abs_diff(*y) as usize)
            .sum::<usize>()
            <= a.len() / 4
}

#[derive(Default)]
struct Player {
    active_fill: Option<[u8; 3]>,
    hidden: Option<[Vec<u8>; 12]>,
    memory: [Option<Vec<u8>>; 12],
    distinct: [[bool; 12]; 12],
    last: Vec<Tile>,
    repeats: u8,
}

impl Player {
    fn decide(&mut self, t: Vec<Tile>, relay: bool) -> String {
        let fill = *self.active_fill.get_or_insert(t[0].fill);
        let active: Vec<_> = (0..12).filter(|&i| t[i].fill == fill).collect();
        if active.is_empty() {
            return "done".into();
        }
        if t == self.last && self.repeats < 2 {
            self.repeats += 1;
            return "wait unchanged".into();
        }
        self.last = t.clone();
        self.repeats = 0;
        if relay {
            let mut marks: Vec<_> = active.into_iter().filter(|&i| t[i].area > 70).collect();
            if marks.len() != 2 {
                return "wait markers".into();
            }
            marks.sort_by_key(|&i| t[i].ink * 1000 / t[i].area);
            let (a, b) = (&t[marks[1]], &t[marks[0]]);
            return format!("swipe {} {} {} {}", a.x, a.y, b.x, b.y);
        }
        let hidden = self
            .hidden
            .get_or_insert_with(|| std::array::from_fn(|i| t[i].glyph.clone()));
        let shown: Vec<_> = active
            .iter()
            .copied()
            .filter(|&i| t[i].glyph != hidden[i])
            .collect();
        for &i in &shown {
            self.memory[i] = Some(t[i].glyph.clone());
        }
        if let [i, j] = shown.as_slice() {
            // Both faces stayed active after the reveal, so the game rejected this pair.
            self.distinct[*i][*j] = true;
            self.distinct[*j][*i] = true;
        }
        let same = |i: usize, j: usize| {
            if self.distinct[i][j] {
                return false;
            }
            self.memory[i]
                .as_ref()
                .zip(self.memory[j].as_ref())
                .is_some_and(|(a, b)| glyph_matches(a, b))
        };
        let (chosen, reason) = if let [i] = shown.as_slice() {
            if let Some(j) = active.iter().copied().find(|&j| j != *i && same(*i, j)) {
                (Some(j), "remembered-mate")
            } else {
                (
                    active
                        .iter()
                        .copied()
                        .find(|&j| self.memory[j].is_none())
                        .or_else(|| {
                            active
                                .iter()
                                .copied()
                                .filter(|&j| j != *i && !self.distinct[*i][j])
                                .min_by_key(|&j| {
                                    self.memory[j].as_ref().map(|g| {
                                        g.iter()
                                            .zip(&t[*i].glyph)
                                            .map(|(a, b)| a.abs_diff(*b) as usize)
                                            .sum::<usize>()
                                    })
                                })
                        }),
                    "explore-second",
                )
            }
        } else if let Some(i) = active
            .iter()
            .copied()
            .find(|&i| active.iter().any(|&j| i != j && same(i, j)))
        {
            (Some(i), "remembered-first")
        } else {
            (
                active
                    .iter()
                    .copied()
                    .find(|&i| self.memory[i].is_none())
                    .or_else(|| {
                        active
                            .iter()
                            .copied()
                            .find(|&i| active.iter().any(|&j| j != i && !self.distinct[i][j]))
                    }),
                "explore-first",
            )
        };
        match chosen {
            Some(i) => format!("click {} {} {reason}", t[i].x, t[i].y),
            None => "wait no-match".into(),
        }
    }
}

fn main() -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut out = io::stdout().lock();
    let mut player = Player::default();
    let (mut width, mut height, mut relay) = (0, 0, false);
    let mut pixels = Vec::new();
    let mut command = [0u8; 1];
    while input.read(&mut command)? == 1 {
        match command[0] {
            b'P' | b'R' => {
                let mut dimensions = [0; 4];
                input.read_exact(&mut dimensions)?;
                width = u16::from_le_bytes([dimensions[0], dimensions[1]]) as usize;
                height = u16::from_le_bytes([dimensions[2], dimensions[3]]) as usize;
                if !(320..=1920).contains(&width) || !(400..=1440).contains(&height) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "unsupported viewport",
                    ));
                }
                relay = command[0] == b'R';
                pixels.resize(width * height * 4, 0);
                player = Player::default();
            }
            b'F' if !pixels.is_empty() => {
                input.read_exact(&mut pixels)?;
                let action = observe(&pixels, width, height)
                    .map(|t| player.decide(t, relay))
                    .unwrap_or_else(|| "wait board".into());
                writeln!(out, "{action}")?;
                out.flush()?;
            }
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid drill command",
                ))
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod glyph_tests {
    use super::glyph_matches;

    #[test]
    fn a_short_distinguishing_stroke_survives_whole_face_averaging() {
        let mut shared = vec![0; 16 * 24];
        for row in 0..24 {
            shared[row * 16 + 2] = 4;
        }
        let mut extra_foot = shared.clone();
        extra_foot[22 * 16 + 3..22 * 16 + 14].fill(4);
        assert!(!glyph_matches(&shared, &extra_foot));
        let mut antialiased = shared.clone();
        antialiased[22 * 16 + 2] = 3;
        assert!(glyph_matches(&shared, &antialiased));
    }
}
