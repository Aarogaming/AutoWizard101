//! Offline commands for menu reading: resolve a control label to a click point from observed
//! controls, and transcribe a saved BGRA menu region through a local model on loopback. Both
//! answer through the data service's registry. Neither sends input: a click point and a
//! transcription are observation candidates, never dispatch authority.

use std::io::Read;

use maelstrom_core::data_service::{CallSpec, MasterRegistry, ModuleRegistry};
use serde_json::{json, Value};

use crate::menu_vlm::{LoopbackTranscriber, MenuRegion, TranscribeMenu, LOCAL_MODEL_ENDPOINT};
use crate::observed_control::{ControlQuery, ControlResolver, ResolveControl};

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.inspect.menu-tools",
        inputs: &["command-line", "saved-region"],
        outputs: &["menu-report"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[
        "platform.vision.control-resolve",
        "platform.vision.menu-transcribe",
    ],
};

/// Largest raw BGRA region read; 1,200,000 pixels is the transcriber's own limit.
const MAX_REGION_BYTES: u64 = 4 * 1_200_000;

/// Runs `--resolve-control` or `--transcribe-menu`, or returns `None` when neither is asked for.
pub fn run(args: &[String], registry: &MasterRegistry) -> Option<Result<Value, String>> {
    let flag = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .map(String::as_str)
    };
    if let Some(label) = flag("--resolve-control") {
        Some(resolve(registry, label, flag("--controls"), flag("--size")))
    } else if let Some(path) = flag("--transcribe-menu") {
        Some(transcribe(
            registry,
            path,
            flag("--width"),
            flag("--height"),
            flag("--count"),
            flag("--model"),
        ))
    } else {
        None
    }
}

fn number<T: std::str::FromStr>(value: Option<&str>, name: &str) -> Result<T, String> {
    value
        .ok_or_else(|| format!("missing {name}"))?
        .parse()
        .map_err(|_| format!("{name} is not a number"))
}

fn resolve(
    registry: &MasterRegistry,
    label: &str,
    controls: Option<&str>,
    size: Option<&str>,
) -> Result<Value, String> {
    let controls: Vec<(String, [u32; 4])> =
        serde_json::from_str(controls.ok_or("missing --controls '[[label,[l,t,r,b]],...]'")?)
            .map_err(|e| format!("--controls is not valid: {e}"))?;
    if controls.len() > 256 {
        return Err("more than 256 controls".into());
    }
    let (w, h) = size
        .and_then(|s| s.split_once('x'))
        .ok_or("--size must be WxH")?;
    let size = [number(Some(w), "width")?, number(Some(h), "height")?];
    let borrowed: Vec<(&str, [u32; 4])> = controls.iter().map(|(l, b)| (l.as_str(), *b)).collect();
    let point = registry
        .call::<ResolveControl, _>(
            &ControlResolver,
            ControlQuery {
                controls: &borrowed,
                size,
                label,
            },
        )
        .map_err(|e| format!("control resolution refused: {e:?}"))??;
    Ok(
        json!({ "label": label, "click_point": point, "note": "candidate only; nothing was clicked" }),
    )
}

fn transcribe(
    registry: &MasterRegistry,
    path: &str,
    width: Option<&str>,
    height: Option<&str>,
    count: Option<&str>,
    model: Option<&str>,
) -> Result<Value, String> {
    let (width, height, count): (u32, u32, usize) = (
        number(width, "--width")?,
        number(height, "--height")?,
        number(count, "--count")?,
    );
    let model = model.ok_or("missing --model <name>")?;
    let mut pixels = Vec::new();
    std::fs::File::open(path)
        .map_err(|e| format!("open '{path}': {e}"))?
        .take(MAX_REGION_BYTES + 1)
        .read_to_end(&mut pixels)
        .map_err(|e| format!("read '{path}': {e}"))?;
    let region = MenuRegion {
        model,
        pixels: &pixels,
        width,
        height,
        count,
    };
    let labels = registry
        .call::<TranscribeMenu, _>(&LoopbackTranscriber, (LOCAL_MODEL_ENDPOINT, region))
        .map_err(|e| format!("transcription refused: {e:?}"))??;
    Ok(json!({ "labels": labels.labels, "note": "observation candidate; not an input" }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registry() -> MasterRegistry {
        let mut r = MasterRegistry::default();
        r.register(&[
            &REGISTRY,
            &crate::observed_control::REGISTRY,
            &crate::menu_vlm::REGISTRY,
        ])
        .unwrap();
        r
    }

    #[test]
    fn a_unique_label_resolves_to_its_center_and_nothing_is_clicked() {
        let controls = r#"[["Resume Game",[100,200,300,240]],["Options",[100,260,300,300]]]"#;
        let out = resolve(&registry(), "resume game", Some(controls), Some("800x600")).unwrap();
        assert_eq!(out["click_point"], json!([200, 220]));
    }

    #[test]
    fn missing_ambiguous_and_out_of_bounds_controls_are_refused() {
        let r = registry();
        let dup = r#"[["Back",[0,0,10,10]],["back",[20,0,30,10]]]"#;
        assert!(resolve(&r, "Back", Some(dup), Some("800x600")).is_err());
        assert!(resolve(&r, "Quit", Some(dup), Some("800x600")).is_err());
        let wide = r#"[["Back",[0,0,900,10]]]"#;
        assert!(resolve(&r, "Back", Some(wide), Some("800x600")).is_err());
        assert!(resolve(
            &MasterRegistry::default(),
            "Back",
            Some(dup),
            Some("800x600")
        )
        .is_err());
    }
}
