//! Zone/path solving and connector choice, consolidated from the Python graph walkers.

use crate::geometry::{EvidenceGrade, Route, Waypoint};
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Debug, Clone, Default)]
pub struct ZoneGraph {
    edges: Vec<(String, String)>,
}

impl ZoneGraph {
    pub fn add(&mut self, from: impl Into<String>, to: impl Into<String>) {
        self.edges.push((from.into(), to.into()));
    }

    /// Bounded directed BFS over named zones. Returns `None` for unknown or unreachable zones.
    pub fn shortest_path(&self, start: &str, goal: &str) -> Option<Vec<String>> {
        if start.trim().is_empty() || goal.trim().is_empty() || start == goal {
            return None;
        }
        let mut queue = VecDeque::from([start.to_string()]);
        let mut parents: HashMap<String, Option<String>> =
            HashMap::from([(start.to_string(), None)]);
        while let Some(zone) = queue.pop_front() {
            for (from, to) in &self.edges {
                if from != &zone || parents.contains_key(to) {
                    continue;
                }
                parents.insert(to.clone(), Some(zone.clone()));
                if to == goal {
                    let mut path = vec![to.clone()];
                    let mut cursor = Some(zone.clone());
                    while let Some(current) = cursor {
                        path.push(current.clone());
                        cursor = parents.get(&current).cloned().flatten();
                    }
                    path.reverse();
                    return Some(path);
                }
                queue.push_back(to.clone());
            }
        }
        None
    }
}

/// Converts a candidate route to 2D legs; no coordinates are invented.
pub fn route_legs(route: &Route) -> Result<Vec<(f64, f64)>, &'static str> {
    route.validate()?;
    Ok(route
        .waypoints
        .iter()
        .map(|Waypoint { x, y, .. }| (*x, *y))
        .collect())
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConnectorCandidate {
    pub id: String,
    pub grade: EvidenceGrade,
    pub cost: f64,
}

/// Chooses the best qualified connector; unknown evidence never wins.
pub fn choose_connector(candidates: &[ConnectorCandidate]) -> Result<Option<String>, &'static str> {
    if candidates.iter().any(|candidate| {
        candidate.id.trim().is_empty()
            || !candidate.cost.is_finite()
            || candidate.cost < 0.0
            || candidate.grade == EvidenceGrade::Unknown
    }) {
        return Err("connector candidate is not qualified");
    }
    Ok(candidates
        .iter()
        .min_by(|a, b| b.grade.cmp(&a.grade).then(a.cost.total_cmp(&b.cost)))
        .map(|candidate| candidate.id.clone()))
}

/// Bounded set of named zones actually visited; used to reject fabricated routes.
pub fn visited_zones(path: &[String]) -> HashSet<String> {
    path.iter().cloned().collect()
}
