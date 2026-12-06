use maelstrom_navigation::ffi::{mn_direction_heading, mn_route_validate};

#[test]
fn route_validation_crosses_the_c_abi() {
    let (xs, ys, zs, clearances) = ([0.0, 100.0], [0.0, 0.0], [0.0, 0.0], [25.0, 25.0]);
    assert_eq!(
        mn_route_validate(
            2,
            xs.as_ptr(),
            ys.as_ptr(),
            zs.as_ptr(),
            clearances.as_ptr()
        ),
        1
    );
    assert_eq!(
        mn_route_validate(
            0,
            xs.as_ptr(),
            ys.as_ptr(),
            zs.as_ptr(),
            clearances.as_ptr()
        ),
        0
    );
}

#[test]
fn direction_heading_crosses_the_c_abi() {
    let (headings, weights, confidences) = ([1.5708], [1.0], [0.8]);
    let heading = mn_direction_heading(
        0.0,
        1,
        headings.as_ptr(),
        weights.as_ptr(),
        confidences.as_ptr(),
        0.0,
        0,
    );
    assert!(heading.is_finite());
    assert!(heading.abs() <= std::f64::consts::PI);
}
