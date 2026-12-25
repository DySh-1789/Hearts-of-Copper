use std::collections::BTreeMap;

use bevy_ecs::prelude::Resource;
use pathfinding::prelude::astar;
use serde::{Deserialize, Serialize};

/// Unique identifier for a land province or sea zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ProvinceId(pub u32);

/// Adjacency graph used for deterministic movement and supply pathfinding.
/// Uses `BTreeMap` to guarantee deterministic neighbor iteration order.
#[derive(Debug, Clone, Default, Resource, Serialize, Deserialize)]
pub struct ProvinceGraph {
    neighbors: BTreeMap<ProvinceId, Vec<ProvinceId>>,
}

impl ProvinceGraph {
    /// Builds the deterministic adjacency graph from validated map metadata.
    pub fn from_world_map(map: &hoc_data::map::WorldMapData) -> Self {
        let mut graph = Self::default();
        for prov in &map.provinces {
            let a = ProvinceId(prov.id);
            graph.neighbors.entry(a).or_default();
            for &n in &prov.neighbors {
                graph.add_undirected_edge(a, ProvinceId(n));
            }
        }
        graph
    }

    pub fn add_undirected_edge(&mut self, a: ProvinceId, b: ProvinceId) {
        let entry_a = self.neighbors.entry(a).or_default();
        if !entry_a.contains(&b) {
            entry_a.push(b);
            entry_a.sort();
        }
        let entry_b = self.neighbors.entry(b).or_default();
        if !entry_b.contains(&a) {
            entry_b.push(a);
            entry_b.sort();
        }
    }

    pub fn neighbors(&self, id: ProvinceId) -> &[ProvinceId] {
        self.neighbors.get(&id).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Computes a deterministic shortest path using A* with integer edge costs.
    pub fn find_path(&self, start: ProvinceId, goal: ProvinceId) -> Option<(Vec<ProvinceId>, u32)> {
        astar(
            &start,
            |&node| self.neighbors(node).iter().copied().map(|n| (n, 1u32)),
            |&node| u32::from(node != goal),
            |&node| node == goal,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_shortest_path_deterministically() {
        let mut graph = ProvinceGraph::default();
        graph.add_undirected_edge(ProvinceId(1), ProvinceId(2));
        graph.add_undirected_edge(ProvinceId(2), ProvinceId(3));
        graph.add_undirected_edge(ProvinceId(1), ProvinceId(4));
        graph.add_undirected_edge(ProvinceId(4), ProvinceId(3));

        let (path, cost) = graph
            .find_path(ProvinceId(1), ProvinceId(3))
            .expect("path must exist");
        assert_eq!(cost, 2);
        assert_eq!(path, vec![ProvinceId(1), ProvinceId(2), ProvinceId(3)]);
    }

    #[test]
    fn pathfinds_berlin_to_moscow_on_world_map() {
        let map = hoc_data::map::WorldMapData::from_ron_str(include_str!(
            "../../../assets/map/world_map.ron"
        ))
        .expect("valid world_map.ron");
        let ger_cap = map
            .countries
            .iter()
            .find(|c| c.tag == "GER")
            .and_then(|c| c.capital_province)
            .expect("GER capital");
        let sov_cap = map
            .countries
            .iter()
            .find(|c| c.tag == "SOV")
            .and_then(|c| c.capital_province)
            .expect("SOV capital");

        let graph = ProvinceGraph::from_world_map(&map);
        let (path, cost) = graph
            .find_path(ProvinceId(ger_cap), ProvinceId(sov_cap))
            .expect("path from Berlin to Moscow must exist");
        assert!((5..250).contains(&cost));
        assert_eq!(path.first().copied(), Some(ProvinceId(ger_cap)));
        assert_eq!(path.last().copied(), Some(ProvinceId(sov_cap)));
    }
}
