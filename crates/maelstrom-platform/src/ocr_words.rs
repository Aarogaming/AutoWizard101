//! OCR with positions: runs `Windows.Media.Ocr` on a BGRA frame and returns each recognized line
//! with its words' bounding boxes in frame pixels. Menu navigation needs where a label is, not
//! just that it exists; `winrt_ocr::recognize_bgra_text` returns text only.
//!
//! Observe-only. Fails closed: dimension mismatches, frames larger than the engine's
//! `MaxImageDimension`, and engine errors return `Err`; no guessed boxes are produced.

use maelstrom_core::data_service::{CallSpec, ModuleRegistry};
use serde::{Deserialize, Serialize};

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.vision.ocr-words",
        inputs: &["bgra-frame"],
        outputs: &["ocr-lines-with-boxes"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

/// One recognized word and its box, half-open frame pixels `[left, top, right, bottom]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OcrWord {
    /// Recognized text.
    pub text: String,
    /// Bounding box in frame pixels.
    pub bounds: [u32; 4],
}

/// One recognized line: its words in reading order and the union of their boxes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OcrLine {
    /// Words joined by single spaces.
    pub text: String,
    /// Union of the word boxes.
    pub bounds: [u32; 4],
    /// The words.
    pub words: Vec<OcrWord>,
}

/// Finds the single line whose text equals `label` (case-insensitive, whitespace-normalized)
/// and returns its center. Missing or ambiguous labels are errors, never a best guess.
pub fn label_center(lines: &[OcrLine], label: &str) -> Result<[u32; 2], String> {
    let want = label.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut hits = lines.iter().filter(|l| l.text.eq_ignore_ascii_case(&want));
    let first = hits
        .next()
        .ok_or_else(|| format!("label {want:?} not visible"))?;
    if hits.next().is_some() {
        return Err(format!("label {want:?} is ambiguous"));
    }
    let [l, t, r, b] = first.bounds;
    Ok([l + (r - l) / 2, t + (b - t) / 2])
}

/// Recognizes small UI text too: runs [`recognize_lines`] on overlapping 2x2 tiles, each
/// upscaled 2x (pixel replication), then maps boxes back to frame pixels and drops duplicate
/// lines seen in two tiles. Thin menu labels (Minecraft's gray "Play") are missed at full-frame
/// scale but read once enlarged. Tiles overlap by 12% so a label on a seam is whole in one tile.
pub fn recognize_lines_tiled(bgra: &[u8], width: u32, height: u32) -> Result<Vec<OcrLine>, String> {
    let expected = (width as usize) * (height as usize) * 4;
    if width < 8 || height < 8 || bgra.len() != expected {
        return Err(format!(
            "bgra len {} does not match {width}x{height}x4",
            bgra.len()
        ));
    }
    let (tw, th) = (width * 56 / 100, height * 56 / 100);
    let mut out: Vec<OcrLine> = Vec::new();
    for (tx, ty) in [
        (0, 0),
        (width - tw, 0),
        (0, height - th),
        (width - tw, height - th),
    ] {
        let mut tile = vec![0u8; (tw * 2 * th * 2 * 4) as usize];
        for y in 0..th * 2 {
            for x in 0..tw * 2 {
                let s = (((ty + y / 2) * width + tx + x / 2) * 4) as usize;
                let d = ((y * tw * 2 + x) * 4) as usize;
                tile[d..d + 4].copy_from_slice(&bgra[s..s + 4]);
            }
        }
        let map = |b: [u32; 4]| [tx + b[0] / 2, ty + b[1] / 2, tx + b[2] / 2, ty + b[3] / 2];
        for mut line in recognize_lines(&tile, tw * 2, th * 2)? {
            line.bounds = map(line.bounds);
            for w in &mut line.words {
                w.bounds = map(w.bounds);
            }
            let center = |b: [u32; 4]| ((b[0] + b[2]) / 2, (b[1] + b[3]) / 2);
            let (cx, cy) = center(line.bounds);
            let dup = out.iter().any(|o| {
                let (ox, oy) = center(o.bounds);
                o.text == line.text && ox.abs_diff(cx) < 16 && oy.abs_diff(cy) < 16
            });
            if !dup {
                out.push(line);
            }
        }
    }
    Ok(out)
}

/// Recognizes lines and word boxes in a `width x height` BGRA8 frame.
#[cfg(windows)]
pub fn recognize_lines(bgra: &[u8], width: u32, height: u32) -> Result<Vec<OcrLine>, String> {
    use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::DataWriter;

    let expected = (width as usize) * (height as usize) * 4;
    if width == 0 || height == 0 || bgra.len() != expected {
        return Err(format!(
            "bgra len {} does not match {width}x{height}x4",
            bgra.len()
        ));
    }
    let max = OcrEngine::MaxImageDimension().map_err(|e| format!("MaxImageDimension: {e}"))?;
    if width > max || height > max {
        return Err(format!("frame {width}x{height} exceeds OCR limit {max}"));
    }
    let writer = DataWriter::new().map_err(|e| format!("DataWriter::new: {e}"))?;
    writer
        .WriteBytes(bgra)
        .map_err(|e| format!("DataWriter::WriteBytes: {e}"))?;
    let buffer = writer
        .DetachBuffer()
        .map_err(|e| format!("DataWriter::DetachBuffer: {e}"))?;
    let bitmap = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
        &buffer,
        BitmapPixelFormat::Bgra8,
        width as i32,
        height as i32,
        BitmapAlphaMode::Premultiplied,
    )
    .map_err(|e| format!("SoftwareBitmap: {e}"))?;
    let engine = OcrEngine::TryCreateFromUserProfileLanguages()
        .map_err(|e| format!("OcrEngine::TryCreateFromUserProfileLanguages: {e}"))?;
    let result = engine
        .RecognizeAsync(&bitmap)
        .map_err(|e| format!("RecognizeAsync: {e}"))?
        .get()
        .map_err(|e| format!("OcrResult: {e}"))?;
    let clamp = |v: f32, hi: u32| (v.max(0.0) as u32).min(hi);
    let mut out = Vec::new();
    for line in result.Lines().map_err(|e| format!("Lines: {e}"))? {
        let mut words = Vec::new();
        for word in line.Words().map_err(|e| format!("Words: {e}"))? {
            let r = word
                .BoundingRect()
                .map_err(|e| format!("BoundingRect: {e}"))?;
            let text = word
                .Text()
                .map_err(|e| format!("Word::Text: {e}"))?
                .to_string_lossy();
            words.push(OcrWord {
                text,
                bounds: [
                    clamp(r.X, width),
                    clamp(r.Y, height),
                    clamp(r.X + r.Width, width),
                    clamp(r.Y + r.Height, height),
                ],
            });
        }
        if words.is_empty() {
            continue;
        }
        let bounds = words.iter().fold([u32::MAX, u32::MAX, 0, 0], |a, w| {
            [
                a[0].min(w.bounds[0]),
                a[1].min(w.bounds[1]),
                a[2].max(w.bounds[2]),
                a[3].max(w.bounds[3]),
            ]
        });
        let text = words
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        out.push(OcrLine {
            text,
            bounds,
            words,
        });
    }
    Ok(out)
}

/// Non-Windows builds have no OCR engine.
#[cfg(not(windows))]
pub fn recognize_lines(_bgra: &[u8], _width: u32, _height: u32) -> Result<Vec<OcrLine>, String> {
    Err("WinRT OCR requires Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, bounds: [u32; 4]) -> OcrLine {
        OcrLine {
            text: text.into(),
            bounds,
            words: vec![],
        }
    }

    #[test]
    fn a_unique_label_resolves_to_its_center_and_ambiguity_is_refused() {
        let lines = [
            line("Play", [100, 200, 140, 220]),
            line("Settings", [90, 240, 170, 260]),
        ];
        assert_eq!(label_center(&lines, "play").unwrap(), [120, 210]);
        assert!(label_center(&lines, "Marketplace").is_err());
        let twice = [lines[0].clone(), lines[0].clone()];
        assert!(label_center(&twice, "Play").is_err());
    }
}
