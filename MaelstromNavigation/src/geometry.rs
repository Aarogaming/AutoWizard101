//! One waypoint/route contract for every navigation caller. Candidate geometry only.

/// Game-neutral point. `clearance` is caller-supplied evidence, never an invented guarantee.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Waypoint {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub clearance: f64,
}

impl Waypoint {
    pub fn new(x: f64, y: f64) -> Self {
        Self {
            x,
            y,
            z: 0.0,
            clearance: 0.0,
        }
    }

    pub fn from_2d(points: &[(f64, f64)]) -> Vec<Self> {
        points.iter().map(|(x, y)| Self::new(*x, *y)).collect()
    }

    pub fn is_finite(&self) -> bool {
        [self.x, self.y, self.z, self.clearance]
            .iter()
            .all(|v| v.is_finite())
    }

    pub fn distance_2d(&self, other: &Self) -> f64 {
        (self.x - other.x).hypot(self.y - other.y)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum EvidenceGrade {
    Unknown,
    Candidate,
    Repeatable,
}

impl EvidenceGrade {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Candidate => "candidate",
            Self::Repeatable => "repeatable",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "unknown" => Some(Self::Unknown),
            "candidate" => Some(Self::Candidate),
            "repeatable" => Some(Self::Repeatable),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Route {
    pub id: String,
    pub game_id: String,
    pub build_sha256: String,
    pub grade: EvidenceGrade,
    pub source: String,
    pub waypoints: Vec<Waypoint>,
}

impl Route {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.id.trim().is_empty()
            || self.game_id.trim().is_empty()
            || self.source.trim().is_empty()
        {
            return Err("route needs id, game and source");
        }
        if self.build_sha256.len() != 64
            || !self.build_sha256.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err("route needs a 64-character hex build digest");
        }
        if self.waypoints.is_empty() || self.waypoints.len() > 4096 {
            return Err("route needs 1-4096 waypoints");
        }
        if !self.waypoints.iter().all(Waypoint::is_finite) {
            return Err("waypoints must be finite");
        }
        if self.waypoints.iter().any(|w| w.clearance < 0.0) {
            return Err("clearance must be non-negative");
        }
        Ok(())
    }
}
