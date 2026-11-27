//! One direction-field and moving-hazard contract, replacing the C#/Rust twins.

#[derive(Debug, Clone, PartialEq)]
pub struct DirectionInfluence {
    pub id: String,
    pub heading: f64,
    pub weight: f64,
    pub confidence: f64,
    pub source: String,
}

impl DirectionInfluence {
    fn valid(&self) -> bool {
        !self.id.trim().is_empty()
            && !self.source.trim().is_empty()
            && self.heading.is_finite()
            && self.weight.is_finite()
            && self.weight > 0.0
            && self.confidence.is_finite()
            && (0.0..=1.0).contains(&self.confidence)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DirectionFieldOptions {
    pub goal_deviation_limit: f64,
    pub smoothing_alpha: f64,
    pub deadband: f64,
}

impl Default for DirectionFieldOptions {
    fn default() -> Self {
        Self {
            goal_deviation_limit: 0.9,
            smoothing_alpha: 0.6,
            deadband: 0.05,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DirectionResolution {
    pub heading: f64,
    pub score: f64,
    pub rationale: Vec<String>,
}

fn wrap(angle: f64) -> f64 {
    let mut value = angle;
    while value > std::f64::consts::PI {
        value -= 2.0 * std::f64::consts::PI;
    }
    while value < -std::f64::consts::PI {
        value += 2.0 * std::f64::consts::PI;
    }
    value
}

pub struct DirectionField;

impl DirectionField {
    pub fn resolve(
        goal: f64,
        influences: &[DirectionInfluence],
        options: DirectionFieldOptions,
        previous: Option<f64>,
    ) -> Result<DirectionResolution, &'static str> {
        if !goal.is_finite()
            || !options.goal_deviation_limit.is_finite()
            || options.goal_deviation_limit < 0.0
            || !options.smoothing_alpha.is_finite()
            || !(0.0..=1.0).contains(&options.smoothing_alpha)
            || !options.deadband.is_finite()
            || options.deadband < 0.0
        {
            return Err("invalid direction field inputs");
        }
        if !influences.iter().all(DirectionInfluence::valid) {
            return Err("influences must be qualified");
        }
        let mut x = goal.cos();
        let mut y = goal.sin();
        let mut rationale = Vec::new();
        for influence in influences {
            let weight = influence.weight * influence.confidence;
            x += weight * influence.heading.cos();
            y += weight * influence.heading.sin();
            if influence.confidence >= 0.5 {
                rationale.push(influence.id.clone());
            }
        }
        let score = x.hypot(y);
        let mut heading = if score <= options.deadband {
            goal
        } else {
            y.atan2(x)
        };
        let deviation =
            wrap(heading - goal).clamp(-options.goal_deviation_limit, options.goal_deviation_limit);
        heading = wrap(goal + deviation);
        if let Some(previous) = previous {
            if previous.is_finite() {
                heading = wrap(previous + options.smoothing_alpha * wrap(heading - previous));
            }
        }
        Ok(DirectionResolution {
            heading,
            score,
            rationale,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct VelocityObstacle {
    pub id: String,
    pub x: f64,
    pub y: f64,
    pub vx: f64,
    pub vy: f64,
    pub radius: f64,
    pub confidence: f64,
    pub source: String,
}

/// Moving hazards repel; the caller supplies the clock horizon and weight budget.
pub fn velocity_influences(
    own_x: f64,
    own_y: f64,
    own_vx: f64,
    own_vy: f64,
    obstacles: &[VelocityObstacle],
    horizon_ms: f64,
    maximum_weight: f64,
) -> Result<Vec<DirectionInfluence>, &'static str> {
    if ![own_x, own_y, own_vx, own_vy, horizon_ms, maximum_weight]
        .iter()
        .all(|v| v.is_finite())
        || horizon_ms <= 0.0
        || maximum_weight <= 0.0
    {
        return Err("invalid influence budgets");
    }
    let horizon_s = horizon_ms / 1000.0;
    let mut result = Vec::new();
    for obstacle in obstacles {
        if obstacle.id.trim().is_empty()
            || obstacle.source.trim().is_empty()
            || ![
                obstacle.x,
                obstacle.y,
                obstacle.vx,
                obstacle.vy,
                obstacle.radius,
                obstacle.confidence,
            ]
            .iter()
            .all(|v| v.is_finite())
            || obstacle.radius < 0.0
            || !(0.0..=1.0).contains(&obstacle.confidence)
        {
            return Err("obstacles must be qualified");
        }
        let rx = obstacle.x - own_x;
        let ry = obstacle.y - own_y;
        let rvx = obstacle.vx - own_vx;
        let rvy = obstacle.vy - own_vy;
        let speed2 = rvx * rvx + rvy * rvy;
        let time = if speed2 > 1e-9 {
            (-(rx * rvx + ry * rvy) / speed2).clamp(0.0, horizon_s)
        } else {
            0.0
        };
        let dx = rx + rvx * time;
        let dy = ry + rvy * time;
        let distance = dx.hypot(dy);
        if distance > obstacle.radius || distance < 1e-6 {
            continue;
        }
        let proximity = 1.0 - distance / obstacle.radius;
        result.push(DirectionInfluence {
            id: obstacle.id.clone(),
            heading: (-dy).atan2(-dx),
            weight: maximum_weight * proximity,
            confidence: obstacle.confidence,
            source: obstacle.source.clone(),
        });
    }
    Ok(result)
}
