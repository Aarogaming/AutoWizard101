use maelstrom_platform::winrt_ocr::{pad_and_scale_bgra_for_ocr, recognize_bgra_text};
use maelstrom_reflex::menu_controls::{light_control_faces, option_rows};
use serde_json::json;
use std::{env, error::Error, fs};

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args().skip(1).collect();
    let (frame, w, h, stamp) = match args.as_slice() {
        [mode, id] if mode == "--hwnd" => {
            let cap = maelstrom_platform::wgc_capture::WgcWindowCapturer::open_hwnd(id.parse()?)?;
            let f = cap
                .grab_frame_with_timeout(5000)?
                .0
                .ok_or("no fresh frame")?;
            (
                f.bgra,
                f.width as usize,
                f.height as usize,
                Some(f.frame_timestamp_ms),
            )
        }
        [mode, path, w, h] if mode == "--frame" => (fs::read(path)?, w.parse()?, h.parse()?, None),
        _ => return Err("expected --hwnd ID or --frame BGRA WIDTH HEIGHT".into()),
    };
    let mut observations = Vec::new();
    for row in option_rows(&light_control_faces(&frame, w, h)?, 5) {
        for face in row {
            let (fw, fh) = (face.right - face.left, face.bottom - face.top);
            let (dx, dy) = (fw / 12, fh / 5);
            let (cw, ch) = (fw - 2 * dx, fh - 2 * dy);
            let mut crop = Vec::with_capacity(cw * ch * 4);
            for y in face.top + dy..face.bottom - dy {
                for x in face.left + dx..face.right - dx {
                    let i = 4 * (y * w + x);
                    let diff = 255 - frame[i..i + 3].iter().min().unwrap();
                    let level = 255 - diff.saturating_sub(6).saturating_mul(7);
                    crop.extend_from_slice(&[level, level, level, 255]);
                }
            }
            // Normalize large UI controls to a consistent text height before OCR.
            // Area averaging retains thin numeral strokes that nearest-neighbor can drop.
            let nh = ch.min(41);
            let nw = (cw * nh / ch).max(1);
            let crop = if nh == ch {
                crop
            } else {
                let mut out = Vec::with_capacity(nw * nh * 4);
                for y in 0..nh {
                    for x in 0..nw {
                        let (mut sum, mut weight) = (0usize, 0usize);
                        for sy in y * ch / nh..((y + 1) * ch).div_ceil(nh) {
                            let wy = ((y + 1) * ch).min((sy + 1) * nh) - (y * ch).max(sy * nh);
                            for sx in x * cw / nw..((x + 1) * cw).div_ceil(nw) {
                                let wx = ((x + 1) * cw).min((sx + 1) * nw) - (x * cw).max(sx * nw);
                                sum += crop[4 * (sy * cw + sx)] as usize * wy * wx;
                                weight += wy * wx;
                            }
                        }
                        let g = (sum / weight) as u8;
                        out.extend_from_slice(&[g, g, g, 255]);
                    }
                }
                out
            };
            let (cw, ch) = (nw, nh);
            let mut reads = Vec::new();
            for scale in [1, 2, 3] {
                let (buf, ow, oh) =
                    pad_and_scale_bgra_for_ocr(&crop, cw as u32, ch as u32, 12, scale)?;
                reads.push(
                    recognize_bgra_text(&buf, ow, oh)?
                        .text
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                        .to_lowercase(),
                );
            }
            let exact = reads.iter().filter(|s| s.as_str() == "12 chunks").count() >= 2;
            observations.push(json!({"bounds":[face.left,face.top,face.right,face.bottom],"reads":reads,"exact":exact}));
        }
    }
    let hits: Vec<_> = observations.iter().filter(|o| o["exact"] == true).collect();
    println!(
        "{}",
        json!({"size":[w,h],"frame_timestamp_ms":stamp,"faces":observations,"selection":if hits.len()==1 {Some(&hits[0]["bounds"])} else {None},"input_count":0})
    );
    Ok(())
}
