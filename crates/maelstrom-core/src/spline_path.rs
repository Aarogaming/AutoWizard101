//! spline_path — offline, pure Catmull-Rom sampling of reviewed waypoint polylines.
//!
//! A smooth curve is a candidate geometry for local qualification, never proof of clearance,
//! reachability or movement permission. No process, window, capture or input is used here.

use crate::costmap::Vec2D;

/// Uniform Catmull-Rom interpolation through a polyline. Endpoints are duplicated so the curve
/// passes through every supplied vertex. `samples_per_segment` is bounded to keep work finite.
pub fn smooth_polyline(
    points: &[Vec2D],
    samples_per_segment: usize,
    max_curvature: Option<f64>,
) -> Result<Vec<Vec2D>, String> {
    if points.len() < 2 {
        return Err("a spline needs at least two waypoints".into());
    }
    if !(1..=64).contains(&samples_per_segment) {
        return Err("samples_per_segment must be in 1..=64".into());
    }
    if points.iter().any(|p| !p.x.is_finite() || !p.y.is_finite()) {
        return Err("waypoints must be finite".into());
    }
    if let Some(limit) = max_curvature {
        if !limit.is_finite() || limit < 0.0 {
            return Err("max_curvature must be finite and non-negative".into());
        }
    }

    let mut out = Vec::with_capacity((points.len() - 1) * samples_per_segment + 1);
    for index in 0..points.len() - 1 {
        let p0 = &points[index.saturating_sub(1)];
        let p1 = &points[index];
        let p2 = &points[index + 1];
        let p3 = &points[(index + 2).min(points.len() - 1)];
        for step in 0..samples_per_segment {
            let t = step as f64 / samples_per_segment as f64;
            out.push(catmull_rom(p0, p1, p2, p3, t));
        }
    }
    out.push(points[points.len() - 1]);

    if let Some(limit) = max_curvature {
        for (index, window) in out.windows(3).enumerate() {
            if curvature(window[0], window[1], window[2]) > limit {
                return Err(format!("curvature limit exceeded at sample {index}"));
            }
        }
    }
    Ok(out)
}

fn catmull_rom(p0: &Vec2D, p1: &Vec2D, p2: &Vec2D, p3: &Vec2D, t: f64) -> Vec2D {
    let t2 = t * t;
    let t3 = t2 * t;
    let coord = |a: f64, b: f64, c: f64, d: f64| {
        0.5 * ((2.0 * b)
            + (-a + c) * t
            + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2
            + (-a + 3.0 * b - 3.0 * c + d) * t3)
    };
    Vec2D::new(coord(p0.x, p1.x, p2.x, p3.x), coord(p0.y, p1.y, p2.y, p3.y))
}

/// Three-point discrete curvature: |cross(v1,v2)| / (|v1| |v2| |v1+v2|).
fn curvature(a: Vec2D, b: Vec2D, c: Vec2D) -> f64 {
    let v1 = Vec2D::new(b.x - a.x, b.y - a.y);
    let v2 = Vec2D::new(c.x - b.x, c.y - b.y);
    let n1 = (v1.x * v1.x + v1.y * v1.y).sqrt();
    let n2 = (v2.x * v2.x + v2.y * v2.y).sqrt();
    let sum = Vec2D::new(v1.x + v2.x, v1.y + v2.y);
    let n3 = (sum.x * sum.x + sum.y * sum.y).sqrt();
    if n1 == 0.0 || n2 == 0.0 || n3 == 0.0 {
        return 0.0;
    }
    ((v1.x * v2.y - v1.y * v2.x).abs() / (n1 * n2 * n3)).min(f64::MAX)
}

pub fn path_length(points: &[Vec2D]) -> f64 {
    points
        .windows(2)
        .map(|pair| pair[0].distance(&pair[1]))
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn straight_line_stays_straight() {
        let path = smooth_polyline(&[Vec2D::new(0.0, 0.0), Vec2D::new(100.0, 0.0)], 8, None)
            .expect("valid spline");
        assert_eq!(path.len(), 9);
        assert!(path.iter().all(|p| p.y.abs() < 1e-9));
        assert!((path_length(&path) - 100.0).abs() < 1e-6);
    }

    #[test]
    fn corner_is_rounded_and_curvature_guard_rejects_sharp_turns() {
        let corner = [
            Vec2D::new(0.0, 0.0),
            Vec2D::new(50.0, 0.0),
            Vec2D::new(50.0, 50.0),
        ];
        let smoothed = smooth_polyline(&corner, 16, None).expect("valid spline");
        assert!(smoothed.len() > corner.len());
        assert!(smooth_polyline(&corner, 16, Some(0.001)).is_err());
        assert!(smooth_polyline(&corner, 16, Some(10.0)).is_ok());
    }

    #[test]
    fn invalid_inputs_fail_closed() {
        assert!(smooth_polyline(&[Vec2D::new(0.0, 0.0)], 4, None).is_err());
        assert!(smooth_polyline(&[Vec2D::new(0.0, 0.0), Vec2D::new(1.0, 1.0)], 0, None).is_err());
        assert!(
            smooth_polyline(&[Vec2D::new(f64::NAN, 0.0), Vec2D::new(1.0, 1.0)], 4, None).is_err()
        );
        assert!(
            smooth_polyline(&[Vec2D::new(0.0, 0.0), Vec2D::new(1.0, 1.0)], 4, Some(-1.0)).is_err()
        );
    }
}
