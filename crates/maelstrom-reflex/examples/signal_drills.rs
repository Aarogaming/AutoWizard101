//! Screen-only player for the Signal drills. Input is full viewport BGRA; the
//! controller receives only the requested mode and viewport dimensions.
use maelstrom_reflex::template_finder::{connected_pixel_regions, PixelRect};
use std::io::{self, Read, Write};

#[derive(Clone, PartialEq, Eq)]
struct Tile {
    x: usize,
    y: usize,
    active: bool,
    glyph: Vec<u8>,
    area: usize,
    ink: usize,
}

fn observe(frame: &[u8], width: usize, height: usize) -> Option<Vec<Tile>> {
    let mut boxes = connected_pixel_regions(
        frame,
        width,
        height,
        |b, g, r, _| {
            (b == 82 && g == 64 && r == 38)
                || ((59..=67).contains(&b) && (45..=52).contains(&g) && (25..=31).contains(&r))
        },
        |w, h, count| w >= 60 && h >= 35 && w < 3 * h && w > h && count > w * h / 2,
    );
    if boxes.len() != 12 {
        return None;
    }
    boxes.sort_by_key(|r| (r.top, r.left));
    let mut tiles = Vec::new();
    for PixelRect {
        left,
        top,
        right,
        bottom,
    } in boxes
    {
        let (x, y) = ((left + right) / 2, (top + bottom) / 2);
        let active = frame[4 * ((top + 8) * width + left + 8)] == 82;
        let mut pts = Vec::new();
        for yy in y.saturating_sub(20)..height.min(y + 20) {
            for xx in x.saturating_sub(20)..width.min(x + 20) {
                if frame[4 * (yy * width + xx) + 2] > if active { 170 } else { 100 } {
                    pts.push((xx, yy));
                }
            }
        }
        let xmin = pts.iter().map(|p| p.0).min()?;
        let xmax = pts.iter().map(|p| p.0).max()?;
        let ymin = pts.iter().map(|p| p.1).min()?;
        let ymax = pts.iter().map(|p| p.1).max()?;
        let (w, h) = (xmax - xmin + 1, ymax - ymin + 1);
        let mut glyph = vec![0; w * h];
        for &(xx, yy) in &pts {
            glyph[(yy - ymin) * w + xx - xmin] = 1;
        }
        tiles.push(Tile {
            x,
            y,
            active,
            glyph,
            area: w * h,
            ink: pts.len(),
        });
    }
    Some(tiles)
}

#[derive(Default)]
struct Player {
    hidden: Option<Vec<u8>>,
    memory: [Option<Vec<u8>>; 12],
    last: Vec<Tile>,
    repeats: u8,
}

impl Player {
    fn decide(&mut self, t: Vec<Tile>, relay: bool) -> String {
        let active: Vec<_> = (0..12).filter(|&i| t[i].active).collect();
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
        let hidden = self.hidden.get_or_insert_with(|| t[0].glyph.clone());
        let shown: Vec<_> = active
            .iter()
            .copied()
            .filter(|&i| t[i].glyph != *hidden)
            .collect();
        for &i in &shown {
            self.memory[i] = Some(t[i].glyph.clone());
        }
        let same =
            |i: usize, j: usize| self.memory[i].is_some() && self.memory[i] == self.memory[j];
        let (chosen, reason) = if let [i] = shown.as_slice() {
            if let Some(j) = active.iter().copied().find(|&j| j != *i && same(*i, j)) {
                (Some(j), "remembered-mate")
            } else {
                (
                    active.iter().copied().find(|&j| self.memory[j].is_none()),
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
                active.iter().copied().find(|&i| self.memory[i].is_none()),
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
