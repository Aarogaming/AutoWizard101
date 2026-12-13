//! Signal Arena offline pixel qualification. Pass one or more raw 1500x900 BGRA screenshot paths.
//! The scorer runs separately. This observer accepts pixels only, with no game state or deal seed.
use maelstrom_core::data_service::{ContextDomainState, DataTopic, DataTopicMask};
use maelstrom_platform::{data_server::MaelstromDataServer, winrt_ocr::recognize_bgra_text};
use serde_json::json;
use std::{env, fs, time::Instant};
const W: usize = 1500;
const H: usize = 900;
/// Components of the light card faces, detected without predetermined slot coordinates.
fn faces(frame: &[u8], w: usize, h: usize) -> Vec<(usize, usize, usize, usize)> {
    let mut mask: Vec<bool> = frame
        .chunks_exact(4)
        .map(|p| p[..3].iter().all(|v| *v > 120))
        .collect();
    let mut boxes = Vec::new();
    let mut stack = Vec::new();
    for i in 0..mask.len() {
        if !mask[i] {
            continue;
        }
        mask[i] = false;
        stack.push(i);
        let (mut x0, mut x1, mut y0, mut y1) = (w, 0, h, 0);
        while let Some(k) = stack.pop() {
            let x = k % w;
            let y = k / w;
            x0 = x0.min(x);
            x1 = x1.max(x);
            y0 = y0.min(y);
            y1 = y1.max(y);
            for nb in [
                (x > 0).then(|| k - 1),
                (x + 1 < w).then(|| k + 1),
                (y > 0).then(|| k - w),
                (y + 1 < h).then(|| k + w),
            ]
            .into_iter()
            .flatten()
            {
                if mask[nb] {
                    mask[nb] = false;
                    stack.push(nb)
                }
            }
        }
        if x1 - x0 > 35 && y1 - y0 > 65 {
            boxes.push((x0, y0, x1 + 1, y1 + 1))
        }
    }
    boxes.sort_unstable();
    boxes
}
// Adapter vocabulary, independent of the deal and hidden instance identifiers.
// Only a unique single substitution is repaired; unrelated text remains unknown.
fn arena_title(text: &str) -> Option<&'static str> {
    let word = text
        .split_whitespace()
        .next()?
        .trim_matches(|c: char| !c.is_ascii_alphabetic())
        .to_ascii_lowercase();
    let vocab = ["Spark", "Flare", "Surge", "Mend", "Screen", "Focus"];
    if let Some(title) = vocab.iter().find(|t| t.eq_ignore_ascii_case(&word)) {
        return Some(*title);
    }
    let mut nearby = vocab.into_iter().filter(|t| {
        t.chars().count() == word.chars().count()
            && t.to_ascii_lowercase()
                .chars()
                .zip(word.chars())
                .filter(|(a, b)| a != b)
                .count()
                == 1
    });
    let title = nearby.next()?;
    nearby.next().is_none().then_some(title)
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut host = MaelstromDataServer::new("signal-arena-offline");
    let topic = DataTopic::Context;
    let rx = host.subscribe_topics(DataTopicMask::from_topic(topic));
    rx.recv()?;
    let args: Vec<String> = env::args().skip(1).collect();
    let attached = Instant::now();
    let capture = if args.first().map(String::as_str) == Some("--hwnd") {
        if !(2..=3).contains(&args.len()) {
            return Err("expected --hwnd HANDLE [deal-count]".into());
        }
        Some(maelstrom_platform::wgc_capture::WgcWindowCapturer::open_hwnd(args[1].parse()?)?)
    } else {
        None
    };
    let count = if capture.is_some() {
        args.get(2)
            .map(|n| n.parse::<usize>())
            .transpose()?
            .unwrap_or(1)
    } else {
        args.len()
    };
    for index in 0..count {
        let (frame, w, h) = if let Some(owner) = &capture {
            if index > 0 && std::io::stdin().read_line(&mut String::new())? == 0 {
                return Err("missing capture request".into());
            }
            let mut f = owner
                .grab_frame_with_timeout(5000)?
                .0
                .ok_or("capture timed out")?;
            if index > 0 {
                for _ in 0..8 {
                    match owner.try_grab_frame()? {
                        Some(next) => f = next,
                        None => break,
                    }
                }
            }
            if !f.is_usable() {
                return Err("invalid window frame".into());
            }
            (f.bgra, f.width as usize, f.height as usize)
        } else {
            (fs::read(&args[index])?, W, H)
        };
        let start = Instant::now();
        let first_frame_us = start.duration_since(attached).as_micros();
        if frame.len() != w * h * 4 {
            return Err("invalid BGRA frame".into());
        }
        let mut tags = Vec::new();
        for (slot, (x, y, right, bottom)) in faces(&frame, w, h).into_iter().enumerate() {
            let mut crop = Vec::new();
            for row in y..bottom {
                crop.extend_from_slice(&frame[(row * w + x) * 4..(row * w + right) * 4])
            }
            let scale = if bottom - y < 110 { 3 } else { 1 };
            let mut text = String::new();
            for factor in [scale, if scale == 3 { 2 } else { 3 }] {
                let (pixels, width, height) =
                    maelstrom_platform::winrt_ocr::pad_and_scale_bgra_for_ocr(
                        &crop,
                        (right - x) as u32,
                        (bottom - y) as u32,
                        12,
                        factor,
                    )?;
                text = recognize_bgra_text(&pixels, width, height)?.text;
                if arena_title(&text).is_some() {
                    break;
                }
            }
            tags.push(json!({"slot":slot+1,"title":arena_title(&text),"text":text}).to_string());
        }
        let ns = format!("replay::signal-arena/{index}");
        let ctx = ContextDomainState {
            replay_namespace: Some(ns.clone()),
            meta_tags: tags,
            ..Default::default()
        };
        let (revision, notified) =
            host.publish_domain_json_with_delivery(topic as u32, &serde_json::to_string(&ctx)?)?;
        let delivered = rx.recv_timeout(std::time::Duration::from_secs(2))?;
        let elapsed = start.elapsed();
        let received = delivered.context.ok_or("missing context")?;
        if received.replay_namespace.as_deref() != Some(ns.as_str())
            || notified != 1
            || !matches!(rx.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty))
        {
            return Err("delivery mismatch".into());
        }
        let slots = received
            .meta_tags
            .iter()
            .map(|s| serde_json::from_str::<serde_json::Value>(s))
            .collect::<Result<Vec<_>, _>>()?;
        println!(
            "{}",
            json!({"width":w,"height":h,"attach_to_frame_us":capture.as_ref().map(|_|first_frame_us),"attach_to_delivery_us":capture.as_ref().map(|_|first_frame_us+elapsed.as_micros()),"frame":index,"revision":revision,"subscribers_notified":notified,"ingress_to_receive_us":elapsed.as_micros(),"slots":slots})
        );
    }
    Ok(())
}
