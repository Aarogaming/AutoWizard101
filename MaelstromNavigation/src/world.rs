//! Saved world candidates -> direction influences. Caller supplies every fact.

use crate::influence::{velocity_influences, DirectionInfluence, VelocityObstacle};

#[derive(Debug, Clone, PartialEq)]
pub struct AttractionTarget {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub strength: f64,
    pub source: String,
    pub confidence: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WorldInfluenceInput {
    pub obstacles: Vec<VelocityObstacle>,
    pub attractions: Vec<AttractionTarget>,
    pub own_x: f64,
    pub own_y: f64,
    pub own_vx: f64,
    pub own_vy: f64,
    pub horizon_ms: f64,
    pub maximum_avoidance_weight: f64,
    pub maximum_attraction_weight: f64,
}

/// Moving hazards repel; qualified objectives attract. Nothing is invented or dispatched.
pub fn build_influences(
    input: &WorldInfluenceInput,
) -> Result<Vec<DirectionInfluence>, &'static str> {
    if !input.own_x.is_finite()
        || !input.own_y.is_finite()
        || !input.own_vx.is_finite()
        || !input.own_vy.is_finite()
        || input.horizon_ms <= 0.0
        || input.maximum_avoidance_weight <= 0.0
        || input.maximum_attraction_weight <= 0.0
    {
        return Err("invalid influence budgets");
    }
    let mut result = velocity_influences(
        input.own_x,
        input.own_y,
        input.own_vx,
        input.own_vy,
        &input.obstacles,
        input.horizon_ms,
        input.maximum_avoidance_weight,
    )?;
    for target in &input.attractions {
        if target.id.trim().is_empty()
            || target.source.trim().is_empty()
            || !target.x.is_finite()
            || !target.y.is_finite()
            || !target.strength.is_finite()
            || target.strength <= 0.0
            || !target.confidence.is_finite()
            || !(0.0..=1.0).contains(&target.confidence)
        {
            return Err("attraction targets must be qualified");
        }
        let dx = target.x - input.own_x;
        let dy = target.y - input.own_y;
        if dx.abs() + dy.abs() < 1e-6 {
            continue;
        }
        result.push(DirectionInfluence {
            id: target.id.clone(),
            heading: dy.atan2(dx),
            weight: input.maximum_attraction_weight * target.strength * target.confidence,
            confidence: target.confidence,
            source: target.source.clone(),
        });
    }
    Ok(result)
}
