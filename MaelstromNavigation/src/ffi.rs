//! Minimal C ABI for language bridges. Pointer inputs are caller-owned and validated.

use crate::influence::{DirectionField, DirectionFieldOptions, DirectionInfluence};

/// 1 when all supplied waypoint numbers are finite and clearances are non-negative.
///
/// # Safety
/// `xs`, `ys`, `zs`, and `clearances` must each be non-null and point to at least `count`
/// readable `f64` elements when `1 <= count <= 4096`.
#[no_mangle]
pub unsafe extern "C" fn mn_route_validate(
    count: usize,
    xs: *const f64,
    ys: *const f64,
    zs: *const f64,
    clearances: *const f64,
) -> i32 {
    if count == 0
        || count > 4096
        || xs.is_null()
        || ys.is_null()
        || zs.is_null()
        || clearances.is_null()
    {
        return 0;
    }
    // SAFETY: Non-null and `count <= 4096` checked above; caller guarantees `count` initialized `f64`s.
    unsafe {
        for index in 0..count {
            let values = [
                *xs.add(index),
                *ys.add(index),
                *zs.add(index),
                *clearances.add(index),
            ];
            if !values.iter().all(|value| value.is_finite()) || values[3] < 0.0 {
                return 0;
            }
        }
    }
    1
}

/// Weighted desired heading; NaN on invalid input. Caller supplies every influence.
///
/// # Safety
/// `headings`, `weights`, and `confidences` must be non-null and point to `count <= 4096`
/// readable `f64` elements.
#[no_mangle]
pub unsafe extern "C" fn mn_direction_heading(
    goal: f64,
    count: usize,
    headings: *const f64,
    weights: *const f64,
    confidences: *const f64,
    previous: f64,
    has_previous: i32,
) -> f64 {
    if count > 4096 || headings.is_null() || weights.is_null() || confidences.is_null() {
        return f64::NAN;
    }
    let mut influences = Vec::with_capacity(count);
    // SAFETY: Non-null pointers and bounded `count <= 4096` verified above.
    unsafe {
        for index in 0..count {
            influences.push(DirectionInfluence {
                id: format!("bridge-{index}"),
                heading: *headings.add(index),
                weight: *weights.add(index),
                confidence: *confidences.add(index),
                source: "language-bridge".into(),
            });
        }
    }
    let previous = if has_previous != 0 {
        Some(previous)
    } else {
        None
    };
    DirectionField::resolve(
        goal,
        &influences,
        DirectionFieldOptions::default(),
        previous,
    )
    .map(|resolution| resolution.heading)
    .unwrap_or(f64::NAN)
}
