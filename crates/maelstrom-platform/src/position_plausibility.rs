//! Motion-plausibility check for position reads: an out-of-loop veto, never an approval.
//!
//! What it owns: given timestamped coordinate reads in order (measured-step receipts, or any
//! JSON-lines file with `t_ms` and `xyz`), it flags each consecutive pair whose change is
//! faster than a player can move. A misread that still parses shows up as a jump, usually on
//! the way back: the P-35 respawn read 225, 108, -54 as 225, 18, -54 between correct reads.
//! A 90-block drop in two seconds is a possible fall (gravity is about 0.08 blocks/tick², 32
//! blocks/s², Minecraft Wiki "Entity": about 64 blocks from rest, more if
//! already falling), but climbing 90 back up in two seconds is not.
//!
//! Why out of loop: the live reader already needs two independent readers to agree
//! (`position_hud::read_position_checked`). This check runs on request over saved records, to
//! find reads both readers got wrong the same way and to audit receipts. It can only mark a
//! read suspect; a pair it passes is not thereby proven right.
//!
//! Fails closed: a pair with time going backwards or a gap of zero ms is suspect. A record
//! marked `"discontinuity": true` (respawn, dimension change, a teleport the game provides)
//! starts a new chain, so a legitimate jump is not flagged; nothing else excuses one.

use maelstrom_core::data_service::{CallSpec, ModuleRegistry};

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.vision.position-plausibility",
        inputs: &["timed-xyz-reads"],
        outputs: &["suspect-pairs"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

/// Fastest horizontal travel accepted, blocks per second. The Minecraft Wiki ("Sprinting",
/// Java figures; Bedrock is close)
/// gives about 5.6 m/s sprinting and about 7.1 sprint-jumping; 8 leaves headroom. Riding,
/// elytra or ice boats are faster and would need their own limit.
pub const MAX_HORIZONTAL_BLOCKS_PER_S: f64 = 8.0;
/// Fastest climb accepted, blocks per second: walking up stairs or jumping up blocks stays
/// under walking speed (about 4.3 m/s, Minecraft Wiki "Walking"); 8 leaves headroom.
pub const MAX_RISE_BLOCKS_PER_S: f64 = 8.0;
/// Fastest fall accepted, blocks per second: terminal falling speed is about 78 m/s
/// (Minecraft Wiki "Falling"); 80 leaves headroom.
pub const MAX_FALL_BLOCKS_PER_S: f64 = 80.0;
/// The HUD shows floored block coordinates, so a standing player near a block edge can read
/// one block apart on each axis with no real motion.
pub const ROUNDING_SLACK_BLOCKS: f64 = 1.0;

/// One timestamped coordinate read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimedRead {
    pub t_ms: u64,
    pub xyz: [i32; 3],
    /// A legitimate jump happened before this read (respawn, teleport); it starts a new chain.
    pub discontinuity: bool,
}

/// The verdict for one consecutive pair of reads.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PairVerdict {
    pub from: [i32; 3],
    pub to: [i32; 3],
    pub dt_ms: i64,
    pub horizontal_blocks: f64,
    pub dy: i32,
    /// Empty when the pair is within limits; otherwise why it is suspect.
    pub suspect: Vec<String>,
}

/// Checks every consecutive pair of `reads`, skipping pairs across a discontinuity.
pub fn check_reads(reads: &[TimedRead]) -> Vec<PairVerdict> {
    reads
        .windows(2)
        .filter(|w| !w[1].discontinuity)
        .map(|w| judge(&w[0], &w[1]))
        .collect()
}

fn judge(a: &TimedRead, b: &TimedRead) -> PairVerdict {
    let dt_ms = b.t_ms as i64 - a.t_ms as i64;
    let (dx, dz) = (
        f64::from(b.xyz[0] - a.xyz[0]),
        f64::from(b.xyz[2] - a.xyz[2]),
    );
    let horizontal_blocks = (dx * dx + dz * dz).sqrt();
    let dy = b.xyz[1] - a.xyz[1];
    let mut suspect = Vec::new();
    if dt_ms <= 0 {
        suspect.push(format!("time does not advance ({dt_ms} ms)"));
    } else {
        let s = dt_ms as f64 / 1000.0;
        // Slack on both horizontal axes: the diagonal of a 1x1 rounding square.
        let h_max = MAX_HORIZONTAL_BLOCKS_PER_S * s + ROUNDING_SLACK_BLOCKS * 2f64.sqrt();
        if horizontal_blocks > h_max {
            suspect.push(format!(
                "moved {horizontal_blocks:.1} blocks across in {dt_ms} ms (limit {h_max:.1})"
            ));
        }
        let (limit, what) = if dy >= 0 {
            (MAX_RISE_BLOCKS_PER_S * s + ROUNDING_SLACK_BLOCKS, "rose")
        } else {
            (MAX_FALL_BLOCKS_PER_S * s + ROUNDING_SLACK_BLOCKS, "fell")
        };
        if f64::from(dy.abs()) > limit {
            suspect.push(format!(
                "{what} {} blocks in {dt_ms} ms (limit {limit:.1})",
                dy.abs()
            ));
        }
    }
    PairVerdict {
        from: a.xyz,
        to: b.xyz,
        dt_ms,
        horizontal_blocks,
        dy,
        suspect,
    }
}

/// The reads in a JSON-lines text, in file order: every line with a `t_ms` number and an
/// `xyz` array of three integers (measured-step `start_xyz`/`end_xyz` receipts have both).
/// Lines without them are skipped; an unparsable line is an error, as in the receipt log.
pub fn reads_from_jsonl(text: &str) -> Result<Vec<TimedRead>, String> {
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let v: serde_json::Value =
            serde_json::from_str(line).map_err(|e| format!("line {}: {e}", n + 1))?;
        let xyz = v.get("xyz").and_then(|a| a.as_array()).and_then(|a| {
            let p: Vec<i32> = a
                .iter()
                .filter_map(|c| c.as_i64().and_then(|c| i32::try_from(c).ok()))
                .collect();
            <[i32; 3]>::try_from(p).ok()
        });
        if let (Some(t_ms), Some(xyz)) = (v.get("t_ms").and_then(|t| t.as_u64()), xyz) {
            let discontinuity = v.get("discontinuity").and_then(|d| d.as_bool()) == Some(true);
            out.push(TimedRead {
                t_ms,
                xyz,
                discontinuity,
            });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(t_ms: u64, xyz: [i32; 3]) -> TimedRead {
        TimedRead {
            t_ms,
            xyz,
            discontinuity: false,
        }
    }

    #[test]
    fn a_walk_step_passes_and_the_dropped_digit_misread_is_flagged() {
        // P-35: 291,92,14 -> 292,92,15 in under a second passes.
        let v = check_reads(&[r(0, [291, 92, 14]), r(900, [292, 92, 15])]);
        assert!(v[0].suspect.is_empty(), "{:?}", v[0].suspect);
        // The respawn misread: 108 read as 18 between correct reads two seconds apart. The
        // drop could be a fall; the climb back cannot.
        let v = check_reads(&[
            r(0, [225, 108, -54]),
            r(2_000, [225, 18, -54]),
            r(4_000, [225, 108, -54]),
        ]);
        assert!(v[0].suspect.is_empty(), "{:?}", v[0].suspect);
        assert_eq!(v[1].suspect.len(), 1);
        assert!(v[1].suspect[0].starts_with("rose 90 blocks"));
        // At a short gap the drop itself is too fast even for terminal speed.
        let v = check_reads(&[r(0, [225, 108, -54]), r(500, [225, 18, -54])]);
        assert!(v[0].suspect[0].starts_with("fell 90 blocks"));
    }

    #[test]
    fn rounding_jitter_passes_but_a_horizontal_teleport_does_not() {
        let v = check_reads(&[r(0, [10, 64, 10]), r(10, [11, 65, 11])]);
        assert!(v[0].suspect.is_empty(), "{:?}", v[0].suspect);
        let v = check_reads(&[r(0, [10, 64, 10]), r(1_000, [30, 64, 10])]);
        assert!(v[0].suspect[0].starts_with("moved 20.0 blocks"));
        let v = check_reads(&[r(0, [10, 64, 10]), r(1_000, [10, 80, 10])]);
        assert!(v[0].suspect[0].starts_with("rose 16"));
    }

    #[test]
    fn a_marked_discontinuity_starts_a_new_chain_and_time_must_advance() {
        let mut spawn = r(1_000, [0, 70, 0]);
        spawn.discontinuity = true;
        assert!(check_reads(&[r(0, [500, 64, 500]), spawn]).is_empty());
        let v = check_reads(&[r(5, [0, 64, 0]), r(5, [0, 64, 0])]);
        assert_eq!(
            v[0].suspect,
            vec!["time does not advance (0 ms)".to_string()]
        );
    }

    #[test]
    fn receipts_parse_into_reads_and_other_lines_are_skipped() {
        let text = concat!(
            r#"{"step_id":"s1","phase":"start_xyz","t_ms":10,"xyz":[291,92,14]}"#,
            "\n",
            r#"{"step_id":"s1","phase":"dispatch_begin","t_ms":20,"hold_ms":200}"#,
            "\n\n",
            r#"{"step_id":"s1","phase":"end_xyz","t_ms":900,"xyz":[292,92,15]}"#,
            "\n",
            r#"{"phase":"respawn","t_ms":950,"xyz":[225,108,-54],"discontinuity":true}"#,
        );
        let reads = reads_from_jsonl(text).unwrap();
        assert_eq!(reads.len(), 3);
        assert_eq!(reads[1], r(900, [292, 92, 15]));
        assert!(reads[2].discontinuity);
        assert!(reads_from_jsonl("{not json").is_err());
    }
}
