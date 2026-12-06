//! `onnx_detector`: pure decoder for normalized ONNX UI/entity bounding-box rows plus
//! a runtime availability probe. No inference session runner is wired yet; keeping that
//! path absent avoids claiming an unqualified 5-15 ms host integration.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "reflex.vision.detection-decode",
        inputs: &["detection-rows"],
        outputs: &["ui-boxes", "runtime-availability"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UiDetectionBox {
    pub class_id: usize,
    pub cx: f32,
    pub cy: f32,
    pub width: f32,
    pub height: f32,
    pub confidence: f32,
}

/// Decodes flat `[cx, cy, w, h, conf, class_id]` rows (normalized `[0, 1]`)
/// into filtered `UiDetectionBox` detections.
pub fn decode_detection_rows(
    flat_rows: &[f32],
    stride: usize,
    min_confidence: f32,
) -> Vec<UiDetectionBox> {
    if stride < 6 || flat_rows.len() < stride {
        return Vec::new();
    }
    flat_rows
        .chunks_exact(stride)
        .filter_map(|row| {
            let conf = row[4];
            if conf < min_confidence || !conf.is_finite() {
                return None;
            }
            Some(UiDetectionBox {
                class_id: row[5].max(0.0).round() as usize,
                cx: row[0].clamp(0.0, 1.0),
                cy: row[1].clamp(0.0, 1.0),
                width: row[2].clamp(0.0, 1.0),
                height: row[3].clamp(0.0, 1.0),
                confidence: conf,
            })
        })
        .collect()
}

/// Checks whether dynamic ONNX Runtime initialization succeeds on this host
/// (`onnxruntime.dll` available via `ORT_DYLIB_PATH` or `PATH`).
pub fn is_onnx_runtime_available() -> bool {
    ort::init().with_name("maelstrom").build().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_and_filters_normalized_detection_rows() {
        let rows = [
            0.50f32, 0.60, 0.12, 0.08, 0.92, 3.0, // keep
            0.10, 0.20, 0.05, 0.05, 0.30, 1.0, // below threshold
        ];
        let hits = decode_detection_rows(&rows, 6, 0.75);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].class_id, 3);
        assert!((hits[0].confidence - 0.92).abs() < 1e-5);
    }

    #[test]
    fn rejects_short_strides_and_non_finite_confidence() {
        assert!(decode_detection_rows(&[], 6, 0.5).is_empty());
        assert!(decode_detection_rows(&[0.1; 5], 6, 0.5).is_empty());
        assert!(decode_detection_rows(&[0.1; 12], 5, 0.5).is_empty());
        let nan_row = [0.5, 0.5, 0.1, 0.1, f32::NAN, 1.0];
        let infinite_row = [0.5, 0.5, 0.1, 0.1, f32::INFINITY, 1.0];
        let rows: Vec<f32> = nan_row.into_iter().chain(infinite_row).collect();
        assert!(decode_detection_rows(&rows, 6, 0.5).is_empty());
    }

    #[test]
    fn clamps_geometry_and_negative_class_ids() {
        let rows = [-1.0, 2.0, 3.0, -2.0, 0.90, -4.0];
        let hits = decode_detection_rows(&rows, 6, 0.5);
        assert_eq!(1, hits.len());
        assert_eq!(0.0, hits[0].cx);
        assert_eq!(1.0, hits[0].cy);
        assert_eq!(1.0, hits[0].width);
        assert_eq!(0.0, hits[0].height);
        assert_eq!(0, hits[0].class_id);
    }
}
