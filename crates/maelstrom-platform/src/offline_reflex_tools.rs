//! Offline reflex tools over saved WAV files, typed arguments and synthetic samples: Goertzel
//! cue energy and cue-pack matching, Lucas-Kanade flow on generated frames, a kinetic-ring
//! replay, and a hypervector bind/similarity check. Each answer is obtained through the data
//! service's registry, so withdrawing a provider refuses its command. GlassBox boundary: no
//! audio device, capture source, input, network or live bus is opened; a verdict here is a
//! candidate computed from supplied data, never a live game outcome.

use std::io::Read;

use maelstrom_core::data_service::{CallSpec, MasterRegistry, ModuleRegistry};
use maelstrom_core::ternary_hdc::TernaryHv10k;
use maelstrom_reflex::audio_capture::{CueEnergyMeter, CueEnergyRequest, MeasureCueEnergy};
use maelstrom_reflex::audio_reflex::{
    decode_wav_pcm16_mono, AudioCueSpec, CueMatchRequest, CuePackMatcher, MatchAudioCues,
};
use maelstrom_reflex::kinetic_bus::{
    KineticReplayRequest, KineticReplayer, KineticTickFrame, ReplayKineticRing,
};
use maelstrom_reflex::optical_flow::{ClassifyFlow, FlowClassifier, FlowMotionClass, FlowRequest};
use maelstrom_reflex::simd_hdc::{BindAndCompare, HdcComparer, HdcPair};
use serde_json::{json, Value};

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.reflex.offline-tools",
        inputs: &["command-line", "saved-wav-files"],
        outputs: &["reflex-report"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[
        "reflex.audio.cue-energy",
        "reflex.audio.goertzel-cues",
        "reflex.vision.optical-flow",
        "reflex.transport.kinetic-ring",
        "reflex.classify.simd-hdc",
    ],
};

/// Largest WAV read: 16 MiB is about 8 minutes of 16 kHz mono, far above any cue fixture.
const MAX_WAV_BYTES: u64 = 16 * 1024 * 1024;
/// Largest synthetic frame side; keeps Lucas-Kanade work bounded for a hand-typed size.
const MAX_FRAME_SIDE: u32 = 512;
/// Smallest frame side the corner detector and 9 px tracking window can use.
const MIN_FRAME_SIDE: u32 = 32;
/// Most synthetic kinetic frames generated; a typed count, not a recording.
const MAX_KINETIC_FRAMES: usize = 4096;
/// Default stagnation threshold in pixels: a starting value for inspection, not measured.
const DEFAULT_STAGNANT_PX: f32 = 0.5;
/// Default minimum tracked corners for a confident flow verdict; a starting value.
const DEFAULT_MIN_FEATURES: usize = 4;

/// Runs the reflex command named in `args`, or returns `None` when there is none.
pub fn run(args: &[String], registry: &MasterRegistry) -> Option<Result<Value, String>> {
    let flag = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .map(String::as_str)
    };
    let cues: Vec<&str> = args
        .iter()
        .enumerate()
        .filter(|(i, _)| *i > 0 && args[*i - 1] == "--cue")
        .map(|(_, a)| a.as_str())
        .collect();
    if let Some(wav) = flag("--cue-energy") {
        Some(cue_energy(registry, wav, flag("--hz")))
    } else if let Some(wav) = flag("--audio-cues") {
        Some(audio_cues(registry, wav, &cues))
    } else if let Some(size) = flag("--flow-synthetic") {
        Some(flow_synthetic(
            registry,
            size,
            flag("--shift"),
            flag("--threshold"),
        ))
    } else if let Some(count) = flag("--kinetic-replay") {
        Some(kinetic_replay(registry, count, flag("--capacity")))
    } else {
        let seeds = flag("--hdc-compare")?;
        Some(hdc_compare(registry, seeds))
    }
}

fn parse<T: std::str::FromStr>(text: &str, what: &str) -> Result<T, String> {
    text.trim()
        .parse()
        .map_err(|_| format!("{what} '{text}' is not valid"))
}

fn load_wav(path: &str) -> Result<(f32, Vec<f32>), String> {
    let file = std::fs::File::open(path).map_err(|e| format!("cannot open {path}: {e}"))?;
    let mut bytes = Vec::new();
    file.take(MAX_WAV_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("cannot read {path}: {e}"))?;
    if bytes.len() as u64 > MAX_WAV_BYTES {
        return Err(format!("{path} exceeds {MAX_WAV_BYTES} bytes"));
    }
    decode_wav_pcm16_mono(&bytes)
}

fn cue_energy(registry: &MasterRegistry, wav: &str, hz: Option<&str>) -> Result<Value, String> {
    let target_hz: f32 = parse(hz.ok_or("missing --hz <frequency>")?, "--hz")?;
    let (sample_rate, samples) = load_wav(wav)?;
    let request = CueEnergyRequest {
        samples: &samples,
        sample_rate,
        target_hz,
    };
    let energy = registry
        .call::<MeasureCueEnergy, _>(&CueEnergyMeter, request)
        .map_err(|e| format!("cue energy refused: {e:?}"))?;
    Ok(
        json!({ "sample_rate": sample_rate, "samples": samples.len(), "target_hz": target_hz, "energy": energy }),
    )
}

/// Parses `id:target_hz:offband_hz:min_power:min_snr`.
fn parse_cue(text: &str) -> Result<AudioCueSpec, String> {
    let parts: Vec<&str> = text.split(':').collect();
    if parts.len() != 5 || parts[0].trim().is_empty() {
        return Err(format!(
            "cue '{text}' is not id:target_hz:offband_hz:min_power:min_snr"
        ));
    }
    Ok(AudioCueSpec {
        cue_id: parts[0].trim().to_string(),
        target_freq_hz: parse(parts[1], "target_hz")?,
        reference_offband_hz: parse(parts[2], "offband_hz")?,
        min_power: parse(parts[3], "min_power")?,
        min_snr_ratio: parse(parts[4], "min_snr")?,
    })
}

fn audio_cues(registry: &MasterRegistry, wav: &str, cues: &[&str]) -> Result<Value, String> {
    if cues.is_empty() {
        return Err("give at least one --cue id:target_hz:offband_hz:min_power:min_snr".into());
    }
    let specs = cues
        .iter()
        .map(|c| parse_cue(c))
        .collect::<Result<Vec<_>, _>>()?;
    let (sample_rate_hz, samples) = load_wav(wav)?;
    let request = CueMatchRequest {
        samples: &samples,
        sample_rate_hz,
        cues: &specs,
    };
    let hit = registry
        .call::<MatchAudioCues, _>(&CuePackMatcher, request)
        .map_err(|e| format!("cue matching refused: {e:?}"))?;
    Ok(match hit {
        Some(m) => {
            json!({ "matched": true, "cue_id": m.cue_id, "target_power": m.target_power, "snr_ratio": m.snr_ratio })
        }
        None => json!({ "matched": false, "note": "no cue met its power and SNR floor" }),
    })
}

/// Smooth deterministic texture with plenty of corners; `dx` shifts it right by whole pixels.
fn synthetic_luma(width: u32, height: u32, dx: f32) -> Vec<f32> {
    let mut out = Vec::with_capacity((width * height) as usize);
    for y in 0..height {
        for x in 0..width {
            let u = x as f32 - dx;
            let v = y as f32;
            out.push(
                0.5 + 0.25 * (u * 0.45).sin() * (v * 0.37).cos()
                    + 0.25 * (u * 0.13 + v * 0.21).sin(),
            );
        }
    }
    out
}

fn flow_synthetic(
    registry: &MasterRegistry,
    size: &str,
    shift: Option<&str>,
    threshold: Option<&str>,
) -> Result<Value, String> {
    let (w, h) = size
        .split_once('x')
        .ok_or("--flow-synthetic wants WxH, e.g. 64x64")?;
    let (width, height): (u32, u32) = (parse(w, "width")?, parse(h, "height")?);
    if !(MIN_FRAME_SIDE..=MAX_FRAME_SIDE).contains(&width)
        || !(MIN_FRAME_SIDE..=MAX_FRAME_SIDE).contains(&height)
    {
        return Err(format!(
            "frame sides must be {MIN_FRAME_SIDE}..={MAX_FRAME_SIDE}"
        ));
    }
    let shift: f32 = shift.map_or(Ok(0.0), |s| parse(s, "--shift"))?;
    let stagnant_threshold_px: f32 =
        threshold.map_or(Ok(DEFAULT_STAGNANT_PX), |s| parse(s, "--threshold"))?;
    let prev = synthetic_luma(width, height, 0.0);
    let next = synthetic_luma(width, height, shift);
    let request = FlowRequest {
        prev_luma: &prev,
        next_luma: &next,
        width,
        height,
        stagnant_threshold_px,
        min_tracked_features: DEFAULT_MIN_FEATURES,
    };
    let (est, class) = registry
        .call::<ClassifyFlow, _>(&FlowClassifier, request)
        .map_err(|e| format!("flow classification refused: {e:?}"))?
        .map_err(|e| format!("flow failed: {e}"))?;
    let class = match class {
        FlowMotionClass::Moving => "moving",
        FlowMotionClass::StuckHighTexture => "stuck-high-texture",
        FlowMotionClass::LowTextureUncertain => "low-texture-uncertain",
    };
    Ok(
        json!({ "class": class, "mean_dx": est.mean_dx, "mean_dy": est.mean_dy, "tracked_count": est.tracked_count, "stagnant": est.stagnant, "note": "synthetic frames; not a live outcome" }),
    )
}

fn kinetic_replay(
    registry: &MasterRegistry,
    count: &str,
    capacity: Option<&str>,
) -> Result<Value, String> {
    let count: usize = parse(count, "--kinetic-replay")?;
    if count > MAX_KINETIC_FRAMES {
        return Err(format!("more than {MAX_KINETIC_FRAMES} frames"));
    }
    let capacity: usize = capacity.map_or(Ok(count.max(1)), |c| parse(c, "--capacity"))?;
    if capacity > MAX_KINETIC_FRAMES {
        return Err(format!("capacity above {MAX_KINETIC_FRAMES}"));
    }
    // 16 ms is one 60 Hz tick; meters are arbitrary synthetic values.
    let frames: Vec<KineticTickFrame> = (1..=count as u64)
        .map(|i| KineticTickFrame {
            frame_seq: i,
            timestamp_ms: i * 16,
            flow_magnitude: (i % 7) as f32 * 0.1,
            primary_meter: 1.0 - (i % 10) as f32 * 0.05,
            state_hash: i.wrapping_mul(0x9E37_79B9_7F4A_7C15),
        })
        .collect();
    let out = registry
        .call::<ReplayKineticRing, _>(
            &KineticReplayer,
            KineticReplayRequest {
                capacity,
                frames: &frames,
            },
        )
        .map_err(|e| format!("kinetic replay refused: {e:?}"))?;
    Ok(json!({
        "offered": count,
        "capacity": capacity,
        "drained": out.drained.len(),
        "dropped": out.dropped,
        "in_order": out.drained.windows(2).all(|w| w[0].frame_seq < w[1].frame_seq),
        "last_frame_seq": out.snapshot.last_frame_seq,
        "drive_mode": out.snapshot.drive_mode,
    }))
}

fn hdc_compare(registry: &MasterRegistry, seeds: &str) -> Result<Value, String> {
    let (a, b) = seeds
        .split_once(',')
        .ok_or("--hdc-compare wants SEED_A,SEED_B")?;
    let (a, b): (u64, u64) = (parse(a, "seed A")?, parse(b, "seed B")?);
    let (va, vb) = (TernaryHv10k::from_seed(a), TernaryHv10k::from_seed(b));
    let out = registry
        .call::<BindAndCompare, _>(&HdcComparer, HdcPair { a: &va, b: &vb })
        .map_err(|e| format!("hypervector comparison refused: {e:?}"))?;
    Ok(
        json!({ "dot": out.dot, "scalar_dot": out.scalar_dot, "bind_matches_scalar": out.bind_matches_scalar, "agrees": out.dot == out.scalar_dot && out.bind_matches_scalar }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use maelstrom_reflex::audio_reflex::encode_wav_pcm16_mono;

    fn registry() -> MasterRegistry {
        let mut r = MasterRegistry::default();
        r.register(&[
            &REGISTRY,
            &maelstrom_reflex::audio_capture::REGISTRY,
            &maelstrom_reflex::audio_reflex::REGISTRY,
            &maelstrom_reflex::optical_flow::REGISTRY,
            &maelstrom_reflex::kinetic_bus::REGISTRY,
            &maelstrom_reflex::simd_hdc::REGISTRY,
        ])
        .unwrap();
        r
    }

    fn tone_wav(name: &str, hz: f32) -> String {
        let sr = 16_000.0f32;
        let s: Vec<f32> = (0..1024)
            .map(|i| 0.5 * (2.0 * std::f32::consts::PI * hz * i as f32 / sr).sin())
            .collect();
        let path =
            std::env::temp_dir().join(format!("reflex_tools_{name}_{}.wav", std::process::id()));
        std::fs::write(&path, encode_wav_pcm16_mono(16_000, &s)).unwrap();
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn cue_energy_is_high_on_tone_and_low_off_tone() {
        let wav = tone_wav("energy", 880.0);
        let hit = cue_energy(&registry(), &wav, Some("880")).unwrap();
        let miss = cue_energy(&registry(), &wav, Some("440")).unwrap();
        assert!(hit["energy"].as_f64().unwrap() > 10.0 * miss["energy"].as_f64().unwrap());
        assert!(cue_energy(&registry(), &wav, None).is_err());
        let _ = std::fs::remove_file(wav);
    }

    #[test]
    fn cue_pack_matches_the_right_cue_and_rejects_bad_specs() {
        let wav = tone_wav("pack", 880.0);
        let ok = audio_cues(&registry(), &wav, &["chime:880:1500:0.001:5"]).unwrap();
        assert_eq!(ok["matched"], true);
        let none = audio_cues(&registry(), &wav, &["other:3000:1500:0.5:5"]).unwrap();
        assert_eq!(none["matched"], false);
        assert!(audio_cues(&registry(), &wav, &["bad"]).is_err());
        assert!(audio_cues(&registry(), &wav, &[]).is_err());
        let _ = std::fs::remove_file(wav);
    }

    #[test]
    fn flow_on_identical_frames_is_never_moving_and_sizes_are_bounded() {
        let still = flow_synthetic(&registry(), "64x64", Some("0"), None).unwrap();
        assert_ne!(still["class"], "moving");
        assert!(flow_synthetic(&registry(), "8x8", None, None).is_err());
        assert!(flow_synthetic(&registry(), "9999x64", None, None).is_err());
        assert!(flow_synthetic(&registry(), "64", None, None).is_err());
    }

    #[test]
    fn kinetic_replay_counts_drops_and_keeps_order() {
        let out = kinetic_replay(&registry(), "10", Some("4")).unwrap();
        assert_eq!(out["drained"], 4);
        assert_eq!(out["dropped"], 6);
        assert_eq!(out["in_order"], true);
        assert_eq!(out["last_frame_seq"], 4);
        assert!(kinetic_replay(&registry(), "999999", None).is_err());
    }

    #[test]
    fn hdc_fast_path_agrees_with_scalar_and_self_similarity_is_full() {
        let out = hdc_compare(&registry(), "1,2").unwrap();
        assert_eq!(out["agrees"], true);
        let same = hdc_compare(&registry(), "7,7").unwrap();
        assert!(same["dot"].as_i64().unwrap() > 1000);
        assert!(hdc_compare(&registry(), "1").is_err());
    }

    #[test]
    fn a_withdrawn_provider_is_refused_and_run_ignores_other_commands() {
        let empty = MasterRegistry::default();
        assert!(hdc_compare(&empty, "1,2").is_err());
        assert!(kinetic_replay(&empty, "3", None).is_err());
        assert!(run(&["--unrelated".to_string()], &registry()).is_none());
        let args: Vec<String> = ["--hdc-compare", "1,2"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert!(run(&args, &registry()).unwrap().is_ok());
    }
}
