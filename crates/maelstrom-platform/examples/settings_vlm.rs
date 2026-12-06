#[path = "../src/menu_vlm.rs"]
mod menu_vlm;
use maelstrom_core::data_service::{DataTopic, DataTopicMask};
use maelstrom_platform::{
    data_server::MaelstromDataServer, wgc_capture::WgcWindowCapturer,
    winrt_ocr::recognize_bgra_text,
};
use maelstrom_reflex::menu_controls::{light_control_faces, option_rows, ControlFace};
use serde_json::json;
use std::{
    env,
    error::Error,
    fs, thread,
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;
#[derive(PartialEq)]
struct Row {
    faces: Vec<ControlFace>,
    pixels: Vec<u8>,
    w: usize,
    h: usize,
}
fn row(bytes: &[u8], w: usize, h: usize) -> Result<Row> {
    let mut rows = option_rows(&light_control_faces(bytes, w, h)?, 5);
    if rows.len() != 1 {
        return Err("requires one visible option row".into());
    }
    let faces = rows.pop().unwrap();
    let left = faces[0].left;
    let right = faces[4].right;
    let top = faces.iter().map(|f| f.top).min().unwrap();
    let bottom = faces.iter().map(|f| f.bottom).max().unwrap();
    let mut pixels = Vec::new();
    for y in top..bottom {
        pixels.extend_from_slice(&bytes[4 * (y * w + left)..4 * (y * w + right)])
    }
    Ok(Row {
        faces,
        pixels,
        w: right - left,
        h: bottom - top,
    })
}
impl Row {
    fn face(&self, f: &ControlFace) -> (Vec<u8>, usize, usize) {
        let x0 = self.faces[0].left;
        let y0 = self.faces.iter().map(|r| r.top).min().unwrap();
        let dx = (f.right - f.left) / 12;
        let dy = (f.bottom - f.top) / 5;
        let mut p = Vec::new();
        for y in f.top + dy - y0..f.bottom - dy - y0 {
            p.extend_from_slice(
                &self.pixels
                    [4 * (y * self.w + f.left + dx - x0)..4 * (y * self.w + f.right - dx - x0)],
            )
        }
        (p, f.right - f.left - 2 * dx, f.bottom - f.top - 2 * dy)
    }
}
fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    // The fixture provider is explicit; its observations never carry local-model provenance.
    let [mode, source, backend, model] = args.as_slice() else {
        return Err(
            "expected live HWND or replay BGRA followed by fixture LABELS_JSON or local MODEL"
                .into(),
        );
    };
    let cap = match mode.as_str() {
        "live" => Some(WgcWindowCapturer::open_hwnd(source.parse()?)?),
        "replay" => None,
        _ => return Err("unknown source".into()),
    };
    let (initial, time) = if let Some(c) = &cap {
        let f = c
            .grab_frame_with_timeout(5000)?
            .0
            .ok_or("missing first frame")?;
        (
            row(&f.bgra, f.width as usize, f.height as usize)?,
            f.frame_timestamp_ms,
        )
    } else {
        (row(&fs::read(source)?, 2048, 1104)?, 0)
    };
    let mut ocr = Vec::new();
    let mut blank = Vec::new();
    let mut consensus = true;
    for f in &initial.faces {
        let (p, w, h) = initial.face(f);
        let ink = p
            .chunks_exact(4)
            .filter(|c| c[..3].iter().min().copied().unwrap_or(255) < 220)
            .count();
        blank.push(ink < 3);
        let first = recognize_bgra_text(&p, w as u32, h as u32)?
            .text
            .trim()
            .to_lowercase();
        if ink >= 3 {
            let (large, lw, lh) = maelstrom_platform::winrt_ocr::pad_and_scale_bgra_for_ocr(
                &p, w as u32, h as u32, 12, 2,
            )?;
            let second = recognize_bgra_text(&large, lw, lh)?
                .text
                .trim()
                .to_lowercase();
            consensus &= !first.is_empty() && first == second;
        }
        ocr.push(first);
    }
    let start = Instant::now();
    let mut stale = false;
    let provider = if consensus { "ocr" } else { backend.as_str() };
    let labels = if consensus {
        menu_vlm::Labels {
            labels: ocr
                .iter()
                .zip(&blank)
                .map(|(s, b)| if *b { None } else { Some(s.clone()) })
                .collect(),
        }
    } else if backend == "fixture" || backend == "local" {
        let bytes = initial.pixels.clone();
        let (w, h) = (initial.w, initial.h);
        let m = model.clone();
        let fixture = backend == "fixture";
        let delay = if fixture {
            env::var("MAELSTROM_FIXTURE_DELAY_MS")
                .ok()
                .map(|v| v.parse::<u64>())
                .transpose()?
                .unwrap_or(0)
                .min(90000)
        } else {
            0
        };
        eprintln!("observation pending; source={mode}, provider={backend}, captured_ms={time}");
        let worker = thread::spawn(move || -> Result<menu_vlm::Labels> {
            if fixture {
                let labels = serde_json::from_slice(&fs::read(m)?)?;
                thread::sleep(Duration::from_millis(delay));
                Ok(labels)
            } else {
                menu_vlm::transcribe(&m, &bytes, w as u32, h as u32, 5)
            }
        });
        while !worker.is_finished() {
            if let Some(c) = &cap {
                match c.try_grab_frame() {
                    Ok(Some(f)) => {
                        stale |= row(&f.bgra, f.width as usize, f.height as usize)
                            .ok()
                            .as_ref()
                            != Some(&initial)
                    }
                    Err(_) => stale = true,
                    _ => {}
                }
            }
            thread::sleep(Duration::from_millis(20))
        }
        worker.join().map_err(|_| "model worker failed")??
    } else {
        return Err("unknown provider".into());
    };
    if labels.labels.len() != 5 {
        return Err("incomplete transcription".into());
    }
    if let Some(c) = &cap {
        let fresh = c.grab_frame_with_timeout(1500)?.0;
        stale |= fresh
            .as_ref()
            .and_then(|f| {
                (f.frame_timestamp_ms > time)
                    .then(|| row(&f.bgra, f.width as usize, f.height as usize).ok())
                    .flatten()
            })
            .as_ref()
            != Some(&initial);
    } else if let Some(path) = env::var_os("MAELSTROM_REPLAY_AFTER_FRAME") {
        stale |= row(&fs::read(path)?, 2048, 1104).ok().as_ref() != Some(&initial)
    }
    let selection =
        menu_vlm::unique_candidate("12 chunks", &labels.labels, &blank, &initial.faces, stale);
    let observation = json!({"source":mode,"provider":provider,"model":if provider=="local"{Some(model)}else{None},"frame_source":source,"captured_ms":time,"stale":stale,"labels":if stale{None}else{Some(labels.labels)},"ocr":if stale{None}else{Some(ocr)},"blank":blank,"advisory_bounds":selection,"may_dispatch":false,"elapsed_ms":start.elapsed().as_millis()});
    let mut server = MaelstromDataServer::new("menu-qualification");
    let rx = server.subscribe_topics(DataTopicMask::from_topic(DataTopic::Context));
    rx.recv()?;
    let supported = menu_vlm::publish_advisory(&mut server, &observation)?;
    let received = if supported {
        serde_json::to_value(rx.recv_timeout(Duration::from_secs(1))?)?["context"]
            ["menu_text_observation"]
            == observation
    } else {
        false
    };
    println!(
        "{}",
        json!({"observation":observation,"subscriber_received":received,"schema_supported":supported,"input_count":0})
    );
    if !received {
        return Err("DataService context schema did not preserve observation".into());
    }
    Ok(())
}
