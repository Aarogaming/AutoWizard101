//! Discover rectangular light control faces on a BGRA frame. Bounds are half-open
//! and describe the visible face; hit testing and dispatch belong to the adapter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// A visible control face; bounds are half-open client pixels.
pub struct ControlFace {
    pub left: usize,
    pub top: usize,
    pub right: usize,
    pub bottom: usize,
}

pub fn light_control_faces(
    bgra: &[u8],
    w: usize,
    h: usize,
) -> Result<Vec<ControlFace>, &'static str> {
    let n = w
        .checked_mul(h)
        .filter(|&v| v > 0 && v <= 16_777_216)
        .ok_or("invalid frame size")?;
    if n.checked_mul(4) != Some(bgra.len()) {
        return Err("invalid frame length");
    }
    let mut mask: Vec<bool> = bgra
        .chunks_exact(4)
        .map(|p| p[..3].iter().all(|&c| c >= 224))
        .collect();
    let mut stack = Vec::new();
    let mut faces = Vec::new();
    for seed in 0..n {
        if !mask[seed] {
            continue;
        }
        mask[seed] = false;
        stack.push(seed);
        let (mut l, mut t, mut r, mut b, mut area) = (w, h, 0, 0, 0usize);
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            l = l.min(x);
            t = t.min(y);
            r = r.max(x + 1);
            b = b.max(y + 1);
            area += 1;
            let mut visit = |j: usize| {
                if mask[j] {
                    mask[j] = false;
                    stack.push(j);
                }
            };
            if x > 0 {
                visit(i - 1)
            }
            if x + 1 < w {
                visit(i + 1)
            }
            if y > 0 {
                visit(i - w)
            }
            if y + 1 < h {
                visit(i + w)
            }
        }
        let (width, height) = (r - l, b - t);
        if width >= 32
            && height >= 12
            && width >= height
            && width <= height * 12
            && area * 100 >= 82 * width * height
        {
            faces.push(ControlFace {
                left: l,
                top: t,
                right: r,
                bottom: b,
            });
        }
    }
    Ok(faces)
}

/// Return aligned, adjacent controls with comparable dimensions, sorted from left to right.
pub fn option_rows(faces: &[ControlFace], count: usize) -> Vec<Vec<ControlFace>> {
    if count < 2 {
        return vec![];
    }
    let mut rows = Vec::new();
    for &first in faces {
        let w = first.right - first.left;
        let h = first.bottom - first.top;
        let mut row = vec![first];
        let mut end = first.right;
        loop {
            let next = faces
                .iter()
                .filter(|f| {
                    f.left >= end
                        && f.left - end <= w / 8
                        && f.top.abs_diff(first.top) <= h / 8
                        && f.bottom.abs_diff(first.bottom) <= h / 8
                        && (f.right - f.left).abs_diff(w) <= w / 6
                })
                .min_by_key(|f| f.left);
            if let Some(&f) = next {
                row.push(f);
                end = f.right
            } else {
                break;
            }
        }
        if row.len() == count
            && !faces.iter().any(|p| {
                p.right <= first.left
                    && first.left - p.right <= w / 8
                    && p.top.abs_diff(first.top) <= h / 8
                    && p.bottom.abs_diff(first.bottom) <= h / 8
                    && (p.right - p.left).abs_diff(w) <= w / 6
            })
        {
            rows.push(row)
        }
    }
    rows
}
