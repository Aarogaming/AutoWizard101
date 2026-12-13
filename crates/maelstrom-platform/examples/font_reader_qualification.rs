//! Vocabulary-free cross-game qualification of the production Windows OCR reader.
//! Input is a JSON list of (BGRA file, width, height); labels belong to the scorer.
use maelstrom_platform::winrt_ocr::{pad_and_scale_bgra_for_ocr, recognize_bgra_text};
use serde_json::json;
use std::{env, fs, path::PathBuf, time::Instant};

fn normalize(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let input = PathBuf::from(env::args_os().nth(1).ok_or("expected input manifest")?);
    let entries: Vec<(String, u32, u32)> = serde_json::from_slice(&fs::read(&input)?)?;
    for (index, (file, w, h)) in entries.into_iter().enumerate() {
        let pixels = fs::read(input.with_file_name(file))?;
        if w == 0 || h == 0 || w > 4096 || h > 4096 || pixels.len() != w as usize * h as usize * 4 {
            return Err("invalid crop".into());
        }
        let t = Instant::now();
        let mut outputs = Vec::new();
        for scale in [1, 2, 3] {
            let (p, pw, ph) = pad_and_scale_bgra_for_ocr(&pixels, w, h, 12, scale)?;
            outputs.push(normalize(&recognize_bgra_text(&p, pw, ph)?.text));
        }
        let selected = outputs
            .iter()
            .find(|s| !s.is_empty() && outputs.iter().filter(|other| other == s).count() >= 2);
        println!(
            "{}",
            json!({"index":index,"text":selected,"readings":outputs,"ocr_us":t.elapsed().as_micros()})
        );
    }
    Ok(())
}
