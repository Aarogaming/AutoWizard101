//! Bounded, input-free card comparison for the first Conjuration board profile.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "reflex.vision.conjuration-rank",
        inputs: &["card-crops"],
        outputs: &["ranked-matches"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

const PATCH_SIDE: usize = 30;
const SIDE: usize = 32;
const CHANNELS: usize = 3;
const LENGTH: usize = SIDE * SIDE * CHANNELS;
const MAX_REFERENCES: usize = 64;
const FULL_DISTANCE: u32 = LENGTH as u32 * 255;
const PATCH_DISTANCE: u32 = 8 * 8 * CHANNELS as u32 * 255;

fn coordinates(output: usize) -> (usize, usize, u32) {
    // Pixel-center bilinear sampling. The fractional denominator is 2 * SIDE.
    let numerator = ((2 * output + 1) * PATCH_SIDE).saturating_sub(SIDE);
    let left = numerator / (2 * SIDE);
    (
        left.min(PATCH_SIDE - 1),
        (left + 1).min(PATCH_SIDE - 1),
        (numerator % (2 * SIDE)) as u32,
    )
}

fn interpolate(low: u8, high: u8, fraction: u32) -> u8 {
    let denominator = (2 * SIDE) as u32;
    ((u32::from(low) * (denominator - fraction) + u32::from(high) * fraction + denominator / 2)
        / denominator) as u8
}

pub fn descriptor(rgb: &[u8; PATCH_SIDE * PATCH_SIDE * CHANNELS]) -> [u8; LENGTH] {
    let mut horizontal = [0; PATCH_SIDE * SIDE * CHANNELS];
    for y in 0..PATCH_SIDE {
        for x in 0..SIDE {
            let (left, right, fraction) = coordinates(x);
            for channel in 0..CHANNELS {
                horizontal[(y * SIDE + x) * CHANNELS + channel] = interpolate(
                    rgb[(y * PATCH_SIDE + left) * CHANNELS + channel],
                    rgb[(y * PATCH_SIDE + right) * CHANNELS + channel],
                    fraction,
                );
            }
        }
    }
    let mut result = [0; LENGTH];
    for y in 0..SIDE {
        let (top, bottom, fraction) = coordinates(y);
        for column in 0..SIDE * CHANNELS {
            result[y * SIDE * CHANNELS + column] = interpolate(
                horizontal[top * SIDE * CHANNELS + column],
                horizontal[bottom * SIDE * CHANNELS + column],
                fraction,
            );
        }
    }
    result
}

fn distance(sample: &[u8], reference: &[u8]) -> (u32, u32) {
    let mut patches = [0; 16];
    let mut total = 0;
    for (index, (&pixel, &expected)) in sample.iter().zip(reference).enumerate() {
        let difference = u32::from(pixel.abs_diff(expected));
        let cell = index / CHANNELS;
        let patch = (cell / SIDE / 8) * 4 + (cell % SIDE / 8);
        patches[patch] += difference;
        total += difference;
    }
    (total, patches.into_iter().max().unwrap_or(0))
}

fn same_appearance(first: &[u8; LENGTH], second: &[u8; LENGTH]) -> bool {
    let (total, patch) = distance(first, second);
    total * 50 <= FULL_DISTANCE && patch * 100 <= 7 * PATCH_DISTANCE
}

/// # Safety
/// Both arguments must point to at least 3072 readable descriptor bytes.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_conjuration_same_v1(first: *const u8, second: *const u8) -> i32 {
    if first.is_null() || second.is_null() {
        return 0;
    }
    // SAFETY: Null pointers were rejected above, `[u8; LENGTH]` has alignment 1, and the caller
    // guarantees `LENGTH` (3072) readable bytes at both `first` and `second`.
    let first = unsafe { &*first.cast::<[u8; LENGTH]>() };
    // SAFETY: Same non-null, alignment-1, and 3072-byte readability invariant for `second`.
    let second = unsafe { &*second.cast::<[u8; LENGTH]>() };
    i32::from(same_appearance(first, second))
}

/// # Safety
/// Both arguments must point to at least 3072 readable descriptor bytes.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_conjuration_group_v1(
    first: *const u8,
    second: *const u8,
) -> i32 {
    if first.is_null() || second.is_null() {
        return 0;
    }
    // SAFETY: Null pointers were rejected above, `[u8; LENGTH]` has alignment 1, and the caller
    // guarantees `LENGTH` (3072) readable bytes at `first`.
    let first = unsafe { &*first.cast::<[u8; LENGTH]>() };
    // SAFETY: Same non-null, alignment-1, and 3072-byte readability invariant for `second`.
    let second = unsafe { &*second.cast::<[u8; LENGTH]>() };
    // Independently rasterized copies of the same artwork differ by slot.
    // Same-slot verification uses a separate, stricter bound.
    i32::from(group_appearance(first, second))
}

fn group_appearance(first: &[u8; LENGTH], second: &[u8; LENGTH]) -> bool {
    let (total, patch) = distance(first, second);
    if total * 25 <= 3 * FULL_DISTANCE && patch * 20 <= 9 * PATCH_DISTANCE {
        return true;
    }
    if total * 5 > FULL_DISTANCE {
        return false;
    }
    // Small changes in card rasterization can shift the artwork by two
    // pixels. Compare the shared area to avoid matching edge padding.
    (-2..=2).any(|dy| {
        (-2..=2).any(|dx| (dx != 0 || dy != 0) && aligned_appearance(first, second, dx, dy))
    })
}

fn aligned_appearance(first: &[u8; LENGTH], second: &[u8; LENGTH], dx: isize, dy: isize) -> bool {
    let limit = (SIDE - dx.unsigned_abs()) * (SIDE - dy.unsigned_abs()) * CHANNELS * 255 * 7 / 100;
    let mut total = 0;
    let width = (SIDE - dx.unsigned_abs()) * CHANNELS;
    let left = dx.unsigned_abs() * CHANNELS;
    for y in 0..(SIDE - dy.unsigned_abs()) {
        let first_row = (y + if dy < 0 { dy.unsigned_abs() } else { 0 }) * SIDE * CHANNELS;
        let second_row = (y + if dy > 0 { dy.unsigned_abs() } else { 0 }) * SIDE * CHANNELS;
        let a = first_row + if dx < 0 { left } else { 0 };
        let b = second_row + if dx > 0 { left } else { 0 };
        for (a, b) in first[a..a + width].iter().zip(&second[b..b + width]) {
            total += usize::from(a.abs_diff(*b));
        }
        if total > limit {
            return false;
        }
    }
    true
}

pub fn rank(sample: &[u8; LENGTH], gallery: &[u8], labels: &[u8]) -> Option<u8> {
    if !(2..=MAX_REFERENCES).contains(&labels.len()) || gallery.len() != labels.len() * LENGTH {
        return None;
    }
    let mut best_for_label = [(u32::MAX, u32::MAX); MAX_REFERENCES + 1];
    for (index, &label) in labels.iter().enumerate() {
        if label == 0 || usize::from(label) > MAX_REFERENCES {
            return None;
        }
        let reference = &gallery[index * LENGTH..(index + 1) * LENGTH];
        let quality = distance(sample, reference);
        let best = &mut best_for_label[usize::from(label)];
        if quality.0 < best.0 {
            *best = quality;
        }
    }
    let mut ranked: Vec<_> = best_for_label
        .into_iter()
        .enumerate()
        .filter(|(_, (distance, _))| *distance != u32::MAX)
        .collect();
    ranked.sort_unstable_by_key(|(label, (distance, _))| (*distance, *label));
    let [(label, (best, patch)), (_, (second, _)), ..] = ranked.as_slice() else {
        return None;
    };
    (*best * 25 <= FULL_DISTANCE
        && (*second - *best) * 100 >= 3 * FULL_DISTANCE
        && *patch * 50 <= 7 * PATCH_DISTANCE)
        .then_some(*label as u8)
}

/// # Safety
/// Input must expose 2700 readable bytes and output 3072 writable bytes, with no overlap.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_conjuration_descriptor_v1(
    input: *const u8,
    output: *mut u8,
) -> i32 {
    if input.is_null() || output.is_null() {
        return -1;
    }
    // SAFETY: `input` is non-null, `[u8; 2700]` has alignment 1, and caller guarantees 2700 readable bytes.
    let input = unsafe { &*input.cast::<[u8; PATCH_SIDE * PATCH_SIDE * CHANNELS]>() };
    let descriptor = descriptor(input);
    // SAFETY: `descriptor` is a stack-local `[u8; 3072]` disjoint from caller `output`, which is non-null
    // and guaranteed writable for `LENGTH` (3072) bytes.
    unsafe { std::ptr::copy_nonoverlapping(descriptor.as_ptr(), output, LENGTH) };
    0
}

/// # Safety
/// The caller supplies a 3072-byte descriptor, count labels and count descriptors.
#[no_mangle]
pub unsafe extern "C" fn maelstrom_conjuration_rank_v1(
    sample: *const u8,
    gallery: *const u8,
    labels: *const u8,
    count: usize,
) -> i32 {
    if sample.is_null()
        || gallery.is_null()
        || labels.is_null()
        || !(2..=MAX_REFERENCES).contains(&count)
    {
        return -1;
    }
    // SAFETY: `sample` is non-null, alignment is 1, and caller guarantees `LENGTH` (3072) readable bytes.
    let sample = unsafe { &*sample.cast::<[u8; LENGTH]>() };
    // SAFETY: `gallery` is non-null, `count <= MAX_REFERENCES` prevents overflow of `count * LENGTH`,
    // and caller guarantees `count * LENGTH` readable bytes.
    let gallery = unsafe { std::slice::from_raw_parts(gallery, count * LENGTH) };
    // SAFETY: `labels` is non-null and caller guarantees `count` readable label bytes.
    let labels = unsafe { std::slice::from_raw_parts(labels, count) };
    rank(sample, gallery, labels).map_or(-1, i32::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_art_can_shift_between_grid_cells_without_dropping_same_slot_stability() {
        let mut art = [0; LENGTH];
        let mut shifted = [0; LENGTH];
        for y in 0..SIDE {
            for x in 0..SIDE {
                let index = (y * SIDE + x) * CHANNELS;
                let value = if (y / 2 + x / 8) % 2 == 0 { 70 } else { 108 };
                art[index..index + CHANNELS].fill(value);
                shifted[index..index + CHANNELS].fill(178 - value);
            }
        }
        assert!(!same_appearance(&art, &shifted));
        assert!(group_appearance(&art, &shifted));
        assert!(group_appearance(&shifted, &art));
        assert!(!group_appearance(&art, &[200; LENGTH]));
    }

    #[test]
    fn identical_labels_do_not_count_as_competing_labels() {
        let sample = [100; LENGTH];
        let gallery = [sample, sample, [200; LENGTH]].concat();
        assert_eq!(rank(&sample, &gallery, &[1, 1, 2]), Some(1));
        assert_eq!(rank(&sample, &gallery, &[1, 2, 3]), None);
        assert_eq!(rank(&sample, &gallery, &[1, 1, 1]), None);
    }

    #[test]
    fn local_damage_and_unknown_patches_are_rejected() {
        let reference = [80; LENGTH];
        let gallery = [reference, [220; LENGTH]].concat();
        let mut partial = reference;
        for y in 0..8 {
            partial[y * SIDE * 3..y * SIDE * 3 + 8 * 3].fill(128);
        }
        assert_eq!(rank(&partial, &gallery, &[1, 2]), None);
        assert_eq!(rank(&[150; LENGTH], &gallery, &[1, 2]), None);
    }

    #[test]
    fn descriptor_keeps_constant_patches_and_clamps_edges() {
        assert_eq!(descriptor(&[43; 2700]), [43; LENGTH]);
        let mut source = [0; 2700];
        source[2697..].fill(255);
        assert_eq!(&descriptor(&source)[LENGTH - 3..], &[255; 3]);
    }
}
