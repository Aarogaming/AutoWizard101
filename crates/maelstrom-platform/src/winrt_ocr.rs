//! `winrt_ocr`: Native Windows Runtime OCR (`Windows.Media.Ocr.OcrEngine`) over BGRA8 frames,
//! replacing C#'s `Windows.Media.Ocr` dependency in `MaelstromVision.cs`.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OcrRecognitionResult {
    pub text: String,
    pub lines: Vec<String>,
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

/// Runs `Windows.Media.Ocr` on an `width x height` BGRA8 pixel slice.
#[cfg(windows)]
pub fn recognize_bgra_text(
    bgra: &[u8],
    width: u32,
    height: u32,
) -> Result<OcrRecognitionResult, String> {
    use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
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

    let engine = OcrEngine::TryCreateFromUserProfileLanguages()
        .map_err(|e| format!("OcrEngine::TryCreateFromUserProfileLanguages: {e}"))?;
    let async_op = engine
        .RecognizeAsync(&bitmap)
        .map_err(|e| format!("OcrEngine::RecognizeAsync: {e}"))?;
    let res = async_op
        .get()
        .map_err(|e| format!("OcrResult::get: {e}"))?;

    let text = res
        .Text()
        .map_err(|e| format!("OcrResult::Text: {e}"))?
        .to_string_lossy();
    let lines = text.lines().map(|s| s.to_string()).collect();

    Ok(OcrRecognitionResult { text, lines })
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
    fn winrt_ocr_validates_bounds_and_runs_on_blank_frame() {
        assert!(recognize_bgra_text(&[0u8; 4], 2, 2).is_err());

        #[cfg(windows)]
        {
            assert!(is_winrt_ocr_available());
            let blank = vec![255u8; 64 * 32 * 4];
            let res = recognize_bgra_text(&blank, 64, 32).expect("ocr blank frame");
            assert!(res.text.trim().is_empty());
        }
    }
}
