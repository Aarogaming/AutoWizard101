use maelstrom_navigation::ffi::{mn_direction_heading, mn_route_validate};

#[test]
fn route_validation_crosses_the_c_abi() {
    let (xs, ys, zs, clearances) = ([0.0, 100.0], [0.0, 0.0], [0.0, 0.0], [25.0, 25.0]);
    // SAFETY: Each slice has `2` initialized `f64` elements and outlives both calls.
    assert_eq!(
        unsafe {
            mn_route_validate(
                2,
                xs.as_ptr(),
                ys.as_ptr(),
                zs.as_ptr(),
                clearances.as_ptr(),
            )
        },
        1
    );
    // SAFETY: Zero count returns early without dereferencing pointers.
    assert_eq!(
        unsafe {
            mn_route_validate(
                0,
                xs.as_ptr(),
                ys.as_ptr(),
                zs.as_ptr(),
                clearances.as_ptr(),
            )
        },
        0
    );
}

#[test]
fn direction_heading_crosses_the_c_abi() {
    let (headings, weights, confidences) = ([1.5708], [1.0], [0.8]);
    // SAFETY: Each slice has `1` initialized `f64` element and outlives the call.
    let heading = unsafe {
        mn_direction_heading(
            0.0,
            1,
            headings.as_ptr(),
            weights.as_ptr(),
            confidences.as_ptr(),
            0.0,
            0,
        )
    };
    assert!(heading.is_finite());
    assert!(heading.abs() <= std::f64::consts::PI);
}
