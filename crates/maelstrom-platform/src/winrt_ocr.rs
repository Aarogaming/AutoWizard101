//! `winrt_ocr`: Native Windows Runtime OCR (`Windows.Media.Ocr.OcrEngine`) over BGRA8 frames,
//! replacing C#'s `Windows.Media.Ocr` dependency in `MaelstromVision.cs`.
//!
//! Tight HUD/label crops without surrounding quiet margins or with small glyph height often cause
//! `Windows.Media.Ocr.OcrEngine` to return empty text on the first pass. When an initial pass
//! returns empty text, [`recognize_bgra_text`] automatically retries once with a border-sampled
//! quiet margin (`OCR_QUIET_PAD_PX`) and 2x nearest-neighbor upscale for compact crops so tight
//! positive crops read reliably while blank frames continue to return empty text.

use maelstrom_core::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[maelstrom_core::data_service::CallSpec {
        capability: "platform.vision.ocr",
        inputs: &["bgra-frame"],
        outputs: &["recognized-text"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

/// Quiet border width (in destination pixels per side) added on tight-crop OCR retry.
/// 24 px provides enough whitespace around compact HUD labels for WinRT line segmentation.
pub const OCR_QUIET_PAD_PX: u32 = 24;

/// Crops narrower than this width or shorter than this height are upscaled 2x on retry so
/// WinRT OCR sees readable glyph heights (~>= 24 px).
pub const OCR_UPSCALE_MIN_WIDTH: u32 = 160;
pub const OCR_UPSCALE_MIN_HEIGHT: u32 = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OcrRecognitionResult {
    pub text: String,
    pub lines: Vec<String>,
}

/// Samples perimeter pixels of a BGRA8 image to estimate the quiet border fill color `(b, g, r, a)`.
fn average_border_bgra(bgra: &[u8], width: u32, height: u32) -> [u8; 4] {
    let mut sum_b = 0u64;
    let mut sum_g = 0u64;
    let mut sum_r = 0u64;
    let mut count = 0u64;

    let mut sample = |x: u32, y: u32| {
        let idx = ((y as usize) * (width as usize) + (x as usize)) * 4;
        if idx + 3 < bgra.len() {
            sum_b += u64::from(bgra[idx]);
            sum_g += u64::from(bgra[idx + 1]);
            sum_r += u64::from(bgra[idx + 2]);
            count += 1;
        }
    };

    for x in 0..width {
        sample(x, 0);
        if height > 1 {
            sample(x, height - 1);
        }
    }
    for y in 1..height.saturating_sub(1) {
        sample(0, y);
        if width > 1 {
            sample(width - 1, y);
        }
    }

    if count == 0 {
        [0, 0, 0, 255]
    } else {
        [
            (sum_b / count) as u8,
            (sum_g / count) as u8,
            (sum_r / count) as u8,
            255,
        ]
    }
}

/// Pads and optionally nearest-neighbor upscales a BGRA8 crop for tight-crop WinRT OCR retry.
///
/// Fails closed on zero dimensions, scale 0, overflow, or mismatched `bgra.len()`.
pub fn pad_and_scale_bgra_for_ocr(
    bgra: &[u8],
    width: u32,
    height: u32,
    pad_px: u32,
    scale: u32,
) -> Result<(Vec<u8>, u32, u32), String> {
    if width == 0 || height == 0 || scale == 0 {
        return Err("pad_and_scale_bgra_for_ocr requires non-zero dimensions and scale".into());
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "image dimensions overflow".to_string())?;
    if bgra.len() != expected {
        return Err(format!(
            "bgra len {} does not match {}x{}x4",
            bgra.len(),
            width,
            height
        ));
    }

    let scaled_w = width
        .checked_mul(scale)
        .ok_or_else(|| "scaled width overflow".to_string())?;
    let scaled_h = height
        .checked_mul(scale)
        .ok_or_else(|| "scaled height overflow".to_string())?;
    let pad2 = pad_px
        .checked_mul(2)
        .ok_or_else(|| "pad overflow".to_string())?;
    let out_w = scaled_w
        .checked_add(pad2)
        .ok_or_else(|| "padded width overflow".to_string())?;
    let out_h = scaled_h
        .checked_add(pad2)
        .ok_or_else(|| "padded height overflow".to_string())?;
    let out_len = (out_w as usize)
        .checked_mul(out_h as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "padded buffer size overflow".to_string())?;

    let fill = average_border_bgra(bgra, width, height);
    let mut out = vec![0u8; out_len];
    for px in out.chunks_exact_mut(4) {
        px.copy_from_slice(&fill);
    }

    for sy in 0..height {
        for sx in 0..width {
            let src_idx = ((sy as usize) * (width as usize) + (sx as usize)) * 4;
            let pixel = [bgra[src_idx], bgra[src_idx + 1], bgra[src_idx + 2], 255u8];
            let base_y = pad_px + sy * scale;
            let base_x = pad_px + sx * scale;
            for oy in 0..scale {
                let dst_row = ((base_y + oy) as usize) * (out_w as usize);
                for ox in 0..scale {
                    let dst_idx = (dst_row + (base_x + ox) as usize) * 4;
                    out[dst_idx..dst_idx + 4].copy_from_slice(&pixel);
                }
            }
        }
    }

    Ok((out, out_w, out_h))
}

/// Returns `true` if `Windows.Media.Ocr.OcrEngine` can be initialized for the user's profile languages.
#[cfg(windows)]
pub fn is_winrt_ocr_available() -> bool {
    windows::Media::Ocr::OcrEngine::TryCreateFromUserProfileLanguages().is_ok()
}

#[cfg(not(windows))]
pub fn is_winrt_ocr_available() -> bool {
    false
}

/// Fast pure-Rust ink/contrast pre-gate (`< 10 us` on typical HUD ROIs) returning `false` when a
/// BGRA8 crop has near-uniform luminance or lacks horizontal glyph stroke transitions.
///
/// Skipping WinRT `OcrEngine` on blank/uniform actionbar crops avoids both the initial COM OCR
/// invocation and the 2x padded upscale retry (~95% of normal gameplay frames).
pub fn has_ocr_candidate_ink(bgra: &[u8], width: u32, height: u32) -> bool {
    if width == 0 || height == 0 {
        return false;
    }
    let Some(expected) = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4))
    else {
        return false;
    };
    if bgra.len() != expected {
        return false;
    }

    let mut min_luma = u8::MAX;
    let mut max_luma = 0u8;
    let mut transitions = 0usize;
    let row_stride = (width as usize) * 4;

    for y in 0..(height as usize) {
        let row = &bgra[y * row_stride..(y + 1) * row_stride];
        let mut prev_luma: Option<u8> = None;
        for px in row.chunks_exact(4) {
            let luma = ((299 * u32::from(px[2]) + 587 * u32::from(px[1]) + 114 * u32::from(px[0]))
                / 1000) as u8;
            min_luma = min_luma.min(luma);
            max_luma = max_luma.max(luma);
            if let Some(prev) = prev_luma {
                if luma.abs_diff(prev) >= 16 {
                    transitions += 1;
                }
            }
            prev_luma = Some(luma);
        }
    }

    max_luma.saturating_sub(min_luma) >= 18 && transitions >= 4
}

#[cfg(windows)]
thread_local! {
    static CACHED_OCR_ENGINE: std::cell::RefCell<Option<windows::Media::Ocr::OcrEngine>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(windows)]
fn thread_local_ocr_engine() -> Result<windows::Media::Ocr::OcrEngine, String> {
    CACHED_OCR_ENGINE.with(|slot| {
        if let Some(existing) = slot.borrow().as_ref() {
            return Ok(existing.clone());
        }
        let created = windows::Media::Ocr::OcrEngine::TryCreateFromUserProfileLanguages()
            .map_err(|e| format!("OcrEngine::TryCreateFromUserProfileLanguages: {e}"))?;
        *slot.borrow_mut() = Some(created.clone());
        Ok(created)
    })
}

#[cfg(windows)]
fn recognize_bgra_once(
    bgra: &[u8],
    width: u32,
    height: u32,
) -> Result<OcrRecognitionResult, String> {
    use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
    use windows::Storage::Streams::DataWriter;

    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "image dimensions overflow".to_string())?;
    if bgra.len() != expected || width == 0 || height == 0 {
        return Err(format!(
            "bgra len {} does not match {}x{}x4",
            bgra.len(),
            width,
            height
        ));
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
    .map_err(|e| format!("SoftwareBitmap::CreateCopyWithAlphaFromBuffer: {e}"))?;

    let engine = thread_local_ocr_engine()?;
    let async_op = engine
        .RecognizeAsync(&bitmap)
        .map_err(|e| format!("OcrEngine::RecognizeAsync: {e}"))?;
    let res = async_op.get().map_err(|e| format!("OcrResult::get: {e}"))?;

    let text = res
        .Text()
        .map_err(|e| format!("OcrResult::Text: {e}"))?
        .to_string_lossy();
    let lines = text.lines().map(|s| s.to_string()).collect();

    Ok(OcrRecognitionResult { text, lines })
}

/// Runs `Windows.Media.Ocr` on an `width x height` BGRA8 pixel slice, short-circuiting uniform /
/// ink-free crops via [`has_ocr_candidate_ink`] and applying one quiet-border padded (+2x upscaled
/// for compact crops) retry when a non-blank crop's raw pass returns empty text.
#[cfg(windows)]
pub fn recognize_bgra_text(
    bgra: &[u8],
    width: u32,
    height: u32,
) -> Result<OcrRecognitionResult, String> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| "image dimensions overflow".to_string())?;
    if bgra.len() != expected || width == 0 || height == 0 {
        return Err(format!(
            "bgra len {} does not match {}x{}x4",
            bgra.len(),
            width,
            height
        ));
    }
    if !has_ocr_candidate_ink(bgra, width, height) {
        return Ok(OcrRecognitionResult {
            text: String::new(),
            lines: Vec::new(),
        });
    }
    let first = recognize_bgra_once(bgra, width, height)?;
    if !first.text.trim().is_empty() {
        return Ok(first);
    }
    let scale = if width < OCR_UPSCALE_MIN_WIDTH || height < OCR_UPSCALE_MIN_HEIGHT {
        2
    } else {
        1
    };
    let (padded, out_w, out_h) =
        pad_and_scale_bgra_for_ocr(bgra, width, height, OCR_QUIET_PAD_PX, scale)?;
    recognize_bgra_once(&padded, out_w, out_h)
}

#[cfg(not(windows))]
pub fn recognize_bgra_text(
    _bgra: &[u8],
    _width: u32,
    _height: u32,
) -> Result<OcrRecognitionResult, String> {
    Err("WinRT OCR requires Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pad_and_scale_bgra_extends_border_color_and_scales_cleanly() {
        // 4x2 crop with white border and a black pixel inside.
        let mut src = vec![255u8; 4 * 2 * 4];
        // Pixel (1, 0) dark.
        src[4] = 0;
        src[5] = 0;
        src[6] = 0;
        src[7] = 255;

        let (out, w, h) = pad_and_scale_bgra_for_ocr(&src, 4, 2, 4, 2).expect("pad and scale");
        assert_eq!(w, 4 * 2 + 8);
        assert_eq!(h, 2 * 2 + 8);
        assert_eq!(out.len(), (w * h * 4) as usize);
        // Top-left corner pad pixel should be bright (average of 7 white + 1 black border pixels).
        assert!(out[0] > 200 && out[1] > 200 && out[2] > 200 && out[3] == 255);
        // Scaled dark pixel at (pad + 2, pad + 0) should be black.
        let idx = ((4 * w + 6) as usize) * 4;
        assert_eq!(&out[idx..idx + 4], &[0, 0, 0, 255]);
    }

    #[test]
    fn winrt_ocr_validates_bounds_and_runs_on_blank_frame() {
        assert!(recognize_bgra_text(&[0u8; 4], 2, 2).is_err());

        #[cfg(windows)]
        {
            assert!(is_winrt_ocr_available());
            let blank = vec![255u8; 64 * 32 * 4];
            assert!(!has_ocr_candidate_ink(&blank, 64, 32));
            let res = recognize_bgra_text(&blank, 64, 32).expect("ocr blank frame");
            assert!(res.text.trim().is_empty());
        }

        // Synthetic glyph strokes pass the ink pre-gate.
        let mut glyph = vec![240u8; 16 * 4 * 4];
        for x in [2usize, 5, 8, 11] {
            let idx = (16 + x) * 4;
            glyph[idx] = 10;
            glyph[idx + 1] = 10;
            glyph[idx + 2] = 10;
        }
        assert!(has_ocr_candidate_ink(&glyph, 16, 4));
    }
}
