//! Offline zone-route planning over a graph typed on the command line. It answers through the
//! data service's registry, so withdrawing the provider refuses the command. Reads no file,
//! opens no client handle and sends no input: the route is a candidate, never a live outcome.

use maelstrom_core::data_service::{
    CallSpec, Capability, CapabilityProvider, MasterRegistry, ModuleRegistry,
};
use maelstrom_navigation::planner::{visited_zones, ZoneGraph};
use serde_json::{json, Value};

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "platform.nav.zone-route",
        inputs: &["zone-edges", "start-zone", "goal-zone"],
        outputs: &["zone-path"],
        subscribes: &[],
        publishes: &[],
    }],
    calls: &[],
};

/// Most edges accepted on the command line; a hand-typed graph, not a map dump.
const MAX_EDGES: usize = 512;

/// Contract of `platform.nav.zone-route`: the shortest directed path between two zones.
pub struct PlanZoneRoute;

/// A graph and the two zones to join.
pub struct RouteRequest<'a> {
    /// Directed `(from, to)` zone edges.
    pub edges: &'a [(String, String)],
    /// Zone the route starts in.
    pub start: &'a str,
    /// Zone the route must reach.
    pub goal: &'a str,
}

impl Capability for PlanZoneRoute {
    const ID: &'static str = "platform.nav.zone-route";
    type Request<'a> = RouteRequest<'a>;
    type Response = Option<Vec<String>>;
}

/// Answers [`PlanZoneRoute`] with the navigation crate's bounded breadth-first search.
pub struct ZoneRoutePlanner;

impl CapabilityProvider<PlanZoneRoute> for ZoneRoutePlanner {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;
    fn invoke(&self, request: RouteRequest<'_>) -> Option<Vec<String>> {
        let mut graph = ZoneGraph::default();
        for (from, to) in request.edges {
            graph.add(from.as_str(), to.as_str());
        }
        graph.shortest_path(request.start, request.goal)
    }
}

/// Runs `--plan-zones "A>B,B>C" --from A --to C`, or returns `None` when it is not asked for.
pub fn run(args: &[String], registry: &MasterRegistry) -> Option<Result<Value, String>> {
    let flag = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .map(String::as_str)
    };
    let spec = flag("--plan-zones")?;
    Some(plan(registry, spec, flag("--from"), flag("--to")))
}

fn plan(
    registry: &MasterRegistry,
    spec: &str,
    start: Option<&str>,
    goal: Option<&str>,
) -> Result<Value, String> {
    let start = start.ok_or("missing --from <zone>")?;
    let goal = goal.ok_or("missing --to <zone>")?;
    let edges = spec
        .split(',')
        .map(|pair| {
            let (from, to) = pair
                .split_once('>')
                .ok_or(format!("edge '{pair}' is not A>B"))?;
            let (from, to) = (from.trim(), to.trim());
            if from.is_empty() || to.is_empty() {
                return Err(format!("edge '{pair}' names an empty zone"));
            }
            Ok((from.to_string(), to.to_string()))
        })
        .collect::<Result<Vec<_>, String>>()?;
    if edges.len() > MAX_EDGES {
        return Err(format!("more than {MAX_EDGES} edges"));
    }
    let request = RouteRequest {
        edges: &edges,
        start,
        goal,
    };
    let path = registry
        .call::<PlanZoneRoute, _>(&ZoneRoutePlanner, request)
        .map_err(|e| format!("zone routing refused: {e:?}"))?;
    Ok(match path {
        Some(path) => {
            let mut zones: Vec<String> = visited_zones(&path).into_iter().collect();
            zones.sort();
            json!({ "reachable": true, "hops": path.len() - 1, "path": path, "zones": zones })
        }
        None => json!({ "reachable": false, "note": "no directed path, or start equals goal" }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use maelstrom_core::data_service::MasterRegistry;

    fn registry() -> MasterRegistry {
        let mut r = MasterRegistry::default();
        r.register(&[&REGISTRY]).unwrap();
        r
    }

    #[test]
    fn finds_the_shortest_directed_path() {
        let out = plan(&registry(), "A>B,B>C,A>C", Some("A"), Some("C")).unwrap();
        assert_eq!(out["path"], json!(["A", "C"]));
        assert_eq!(out["hops"], 1);
    }

    #[test]
    fn edges_are_directed_and_unreachable_is_reported() {
        let out = plan(&registry(), "A>B", Some("B"), Some("A")).unwrap();
        assert_eq!(out["reachable"], false);
    }

    #[test]
    fn bad_edges_and_a_withdrawn_provider_are_refused() {
        assert!(plan(&registry(), "AB", Some("A"), Some("B")).is_err());
        assert!(plan(&registry(), "A>", Some("A"), Some("B")).is_err());
        assert!(plan(&MasterRegistry::default(), "A>B", Some("A"), Some("B")).is_err());
    }
}
