//! MaelstromNavigation — one game-neutral Rust core for routes, steering, influences and arrival.
//!
//! All inputs are candidate evidence supplied by the caller. This crate sends no input, opens no
//! client handle and never claims a live outcome; it only computes bounded, explainable results.

pub mod arrival;
pub mod ffi;
pub mod geometry;
pub mod influence;
pub mod location;
pub mod planner;
pub mod prompt;
pub mod qualification;
pub mod steering;
pub mod world;

pub use arrival::{
    evaluate as evaluate_arrival, ArrivalContract, ArrivalKind, ArrivalObservation, ArrivalResult,
};
pub use geometry::{EvidenceGrade, Route, Waypoint};
pub use influence::{
    velocity_influences, DirectionField, DirectionFieldOptions, DirectionInfluence,
    DirectionResolution, VelocityObstacle,
};
pub use location::{join_location, CurrentLocation, ZoneFact};
pub use planner::{choose_connector, route_legs, visited_zones, ConnectorCandidate, ZoneGraph};
pub use prompt::{PromptDefinition, PromptRegistry};
pub use qualification::{qualify, ConnectorEvidence, ConnectorQualification};
pub use steering::{MovingTargetState, Pose2D, PurePursuit, SteeringCommand, MAX_MOVING_TARGET_LEAD_S};
pub use world::{build_influences, AttractionTarget, WorldInfluenceInput};
