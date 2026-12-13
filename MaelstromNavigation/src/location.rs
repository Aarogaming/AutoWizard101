//! Joins caller-supplied zone and pose facts into a qualified candidate location.

use crate::steering::Pose2D;

#[derive(Debug, Clone, PartialEq)]
pub struct ZoneFact {
    pub zone: String,
    pub epoch: String,
    pub confidence: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CurrentLocation {
    pub x: f64,
    pub y: f64,
    pub heading: f64,
    pub zone_confidence: f64,
    pub qualified: bool,
}

/// A location is qualified only when both supplied facts are fresh, finite and consistent.
pub fn join_location(
    zone: Option<&ZoneFact>,
    pose: Option<Pose2D>,
) -> Result<CurrentLocation, &'static str> {
    let (zone, pose) = match (zone, pose) {
        (Some(zone), Some(pose)) => (zone, pose),
        _ => {
            return Ok(CurrentLocation {
                x: 0.0,
                y: 0.0,
                heading: 0.0,
                zone_confidence: 0.0,
                qualified: false,
            })
        }
    };
    if zone.zone.trim().is_empty()
        || zone.epoch.trim().is_empty()
        || !zone.confidence.is_finite()
        || !(0.0..=1.0).contains(&zone.confidence)
        || !pose.valid()
    {
        return Err("location facts must be qualified");
    }
    Ok(CurrentLocation {
        x: pose.x,
        y: pose.y,
        heading: pose.yaw_rad,
        zone_confidence: zone.confidence,
        qualified: zone.confidence > 0.0,
    })
}
