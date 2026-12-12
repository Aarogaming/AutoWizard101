#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `frame_sensors`: the sensor adapter that fills the multi-radix shared frame.
//!
//! `multi_radix_frame` defines one 64×64 state frame, but until now only a caller's hand-written
//! `ro_updates` ever filled it. This module owns the cell map: each sensor reading has one fixed
//! address and radix inside its spatial band, so any runtime or model that reads the frame (or
//! its patch-aligned canvas) finds every known fact in the same place.
//!
//! # Boundaries
//! - Writes go through [`Ring0TruthWriter`] only: readings are deterministic truth, never model
//!   proposals. The 64 read-write proposal slots are untouched.
//! - A reading outside its field's range is clamped to the field's maximum and counted in
//!   [`SensorReport::clamped`], never written out of range; an unknown reading fails closed to `0`.
//! - Pure and offline: no clock, I/O, input or capture. The caller supplies already-observed
//!   values; this module never claims a live outcome.

use crate::data_service::{CallSpec, Capability, CapabilityProvider, ModuleRegistry};
use crate::multi_radix_frame::{MultiRadixCodec, MultiRadixStateFrame, Trit, GRID_SIDE};
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "core.state.sensor-adapter",
        inputs: &["sensor-readings"],
        outputs: &["truth-writes", "ternary-planes"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &["core.state.shared-frame"],
};

/// First row of the navigation band (`SpatialCanvasZone::NavigationAndCostmap`, rows 16..32).
const NAV_ROW: usize = 16;
/// First row of the sensor band (rows 32..48).
const SENSOR_ROW: usize = 32;
/// First row of the PLC band (rows 48..64).
const PLC_ROW: usize = 48;
/// Costmap cells use rows 17..32 of the navigation band; row 16 holds scalar navigation facts.
const COSTMAP_FIRST_ROW: usize = NAV_ROW + 1;
/// Rows available to the costmap: 17..32.
const COSTMAP_ROWS: usize = 15;

/// One observed fact, already measured by a deterministic source.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "sensor", rename_all = "kebab-case")]
pub enum SensorReading {
    /// Input lease, pause and stop state; cells (0,0), (1,0), (2,0) as base 2.
    Lease {
        /// Whether the single input owner holds the lease.
        held: bool,
        /// Whether dispatch is paused.
        paused: bool,
        /// Whether a stop latch is set.
        stopped: bool,
    },
    /// Resource budget health `0..=15` at (3,0), base 16.
    Budget {
        /// Health level, `0` exhausted to `15` full.
        level: u8,
    },
    /// Compass heading at (0,16), quantized to a base-12 sector.
    Heading {
        /// Heading in degrees; non-finite reads as sector 0.
        degrees: f64,
    },
    /// Zone-route length at (1,16): `0` unknown or unreachable, else hops capped at 15 (base 16).
    ZoneRoute {
        /// Hops of the planned route, or `None` when none was found.
        hops: Option<u16>,
    },
    /// One costmap cell as a balanced trit at `(x, y)` inside the 64×15 costmap region.
    Costmap {
        /// Column `0..64`.
        x: usize,
        /// Row `0..15` within the costmap region.
        y: usize,
        /// Hazard `-1`, unknown `0` or clear/goal `+1` as the plane defines it.
        trit: i8,
    },
    /// Audio cue strength at (0,32), a 4-bit quantized level, base 16.
    AudioCue {
        /// Strength `0..=15`.
        level: u8,
    },
    /// Optical-flow class at (1,32): `0` still, `1` moving, `2` unknown.
    Flow {
        /// Class code.
        class: u8,
    },
    /// Tracked hand slots at (2,32), capped at 15.
    HandSlots {
        /// Number of tracked card slots.
        count: u8,
    },
    /// Watchdog state at (0,48): `0` healthy, `1` warning, `2` tripped, `3` unknown.
    Watchdog {
        /// State code.
        state: u8,
    },
}

/// What one batch of readings did to the frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SensorReport {
    /// Readings applied.
    pub written: u32,
    /// Readings whose value was out of range and clamped.
    pub clamped: u32,
    /// Cells whose value changed (dirty bits raised) after the batch.
    pub dirty_cells: u32,
}

/// Contract of `core.state.sensor-adapter`: apply readings to the shared frame as truth writes.
pub struct ApplySensors;

/// A frame and the readings to write into it.
pub struct SensorBatch<'a> {
    /// The shared frame, written through its Ring-0 truth writer.
    pub frame: &'a mut MultiRadixStateFrame,
    /// Tick the batch belongs to; clears the previous tick's dirty bits.
    pub tick: u64,
    /// Readings in the order they were observed.
    pub readings: &'a [SensorReading],
}

impl Capability for ApplySensors {
    const ID: &'static str = "core.state.sensor-adapter";
    type Request<'a> = SensorBatch<'a>;
    type Response = SensorReport;
}

/// Answers [`ApplySensors`] with the fixed cell map in this module.
pub struct FrameSensors;

impl CapabilityProvider<ApplySensors> for FrameSensors {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;
    fn invoke(&self, batch: SensorBatch<'_>) -> SensorReport {
        apply(batch.frame, batch.tick, batch.readings)
    }
}

fn nibble(value: u8, clamped: &mut u32) -> u16 {
    if value > 15 {
        *clamped += 1;
    }
    u16::from(value.min(15))
}

/// Writes `readings` into `frame` as deterministic truth and reports what changed.
#[must_use]
pub fn apply(
    frame: &mut MultiRadixStateFrame,
    tick: u64,
    readings: &[SensorReading],
) -> SensorReport {
    let mut report = SensorReport::default();
    let mut writer = frame.truth_writer();
    writer.begin_tick(tick);
    for reading in readings {
        report.written += 1;
        let c = &mut report.clamped;
        match *reading {
            SensorReading::Lease {
                held,
                paused,
                stopped,
            } => {
                writer.write_ro_cell(0, 0, u16::from(held));
                writer.write_ro_cell(1, 0, u16::from(paused));
                writer.write_ro_cell(2, 0, u16::from(stopped));
            }
            SensorReading::Budget { level } => writer.write_ro_cell(3, 0, nibble(level, c)),
            SensorReading::Heading { degrees } => writer.write_ro_cell(
                0,
                NAV_ROW,
                u16::from(MultiRadixCodec::heading_deg_to_sector12(degrees)),
            ),
            SensorReading::ZoneRoute { hops } => {
                let word = hops.map_or(0, |h| {
                    if h > 15 {
                        *c += 1;
                    }
                    h.min(15)
                });
                writer.write_ro_cell(1, NAV_ROW, word);
            }
            SensorReading::Costmap { x, y, trit } => {
                if x >= GRID_SIDE || y >= COSTMAP_ROWS {
                    *c += 1;
                    continue;
                }
                // Cell words are unsigned: store -1/0/+1 as 2/0/1 so a zeroed frame reads "unknown".
                let word = match trit {
                    1 => Trit::Pos.to_bits2(),
                    -1 => Trit::Neg.to_bits2(),
                    _ => Trit::Zero.to_bits2(),
                };
                writer.write_ro_cell(x, COSTMAP_FIRST_ROW + y, word);
            }
            SensorReading::AudioCue { level } => {
                writer.write_ro_cell(0, SENSOR_ROW, nibble(level, c))
            }
            SensorReading::Flow { class } => {
                if class > 2 {
                    *c += 1;
                }
                writer.write_ro_cell(1, SENSOR_ROW, u16::from(class.min(2)));
            }
            SensorReading::HandSlots { count } => {
                writer.write_ro_cell(2, SENSOR_ROW, nibble(count, c))
            }
            SensorReading::Watchdog { state } => {
                if state > 3 {
                    *c += 1;
                }
                writer.write_ro_cell(0, PLC_ROW, u16::from(state.min(3)));
            }
        }
    }
    report.dirty_cells = frame.popcnt_dirty_ro_cells();
    report
}

/// Cells changed by the last batch, as `(gx, gy)` pairs, for a runtime that wants only the delta.
#[must_use]
pub fn changed_cells(frame: &MultiRadixStateFrame) -> Vec<(usize, usize)> {
    (0..GRID_SIDE * GRID_SIDE)
        .map(|i| (i % GRID_SIDE, i / GRID_SIDE))
        .filter(|&(x, y)| frame.is_ro_cell_dirty(x, y))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readings_land_at_their_fixed_cells_and_only_changes_are_dirty() {
        let mut frame = MultiRadixStateFrame::new();
        let batch = [
            SensorReading::Lease {
                held: true,
                paused: false,
                stopped: false,
            },
            SensorReading::Heading { degrees: 95.0 },
            SensorReading::Flow { class: 1 },
        ];
        let r = apply(&mut frame, 1, &batch);
        assert_eq!((r.written, r.clamped, r.dirty_cells), (3, 0, 3));
        assert_eq!(frame.ro_cells()[0], 1);
        assert_eq!(frame.ro_cells()[NAV_ROW * GRID_SIDE], 3);
        assert_eq!(frame.ro_cells()[SENSOR_ROW * GRID_SIDE + 1], 1);
        // Same facts next tick: nothing changed, nothing dirty.
        assert_eq!(apply(&mut frame, 2, &batch).dirty_cells, 0);
        assert!(changed_cells(&frame).is_empty());
    }

    #[test]
    fn out_of_range_values_are_clamped_and_counted_never_wrapped() {
        let mut frame = MultiRadixStateFrame::new();
        let r = apply(
            &mut frame,
            1,
            &[
                SensorReading::Budget { level: 200 },
                SensorReading::ZoneRoute { hops: Some(999) },
                SensorReading::Costmap {
                    x: 64,
                    y: 0,
                    trit: 1,
                },
                SensorReading::Costmap {
                    x: 0,
                    y: 99,
                    trit: 1,
                },
            ],
        );
        assert_eq!(r.clamped, 4);
        assert_eq!(frame.ro_cells()[3], 15);
        assert_eq!(frame.ro_cells()[NAV_ROW * GRID_SIDE + 1], 15);
    }

    #[test]
    fn costmap_trits_round_trip_and_unknown_is_zero() {
        let mut frame = MultiRadixStateFrame::new();
        let _ = apply(
            &mut frame,
            1,
            &[
                SensorReading::Costmap {
                    x: 2,
                    y: 0,
                    trit: 1,
                },
                SensorReading::Costmap {
                    x: 3,
                    y: 0,
                    trit: -1,
                },
                SensorReading::Costmap {
                    x: 4,
                    y: 0,
                    trit: 0,
                },
            ],
        );
        let row = COSTMAP_FIRST_ROW * GRID_SIDE;
        assert_eq!(&frame.ro_cells()[row + 2..row + 5], &[1, 2, 0]);
    }

    #[test]
    fn proposals_are_never_touched() {
        let mut frame = MultiRadixStateFrame::new();
        let _ = apply(&mut frame, 1, &[SensorReading::Watchdog { state: 2 }]);
        assert_eq!(frame.rw_dirty_mask(), 0);
        assert!(frame.rw_proposals().iter().all(|w| *w == 0));
    }
}
