#![forbid(unsafe_code)]
//! `state_hash`: Sub-millisecond structural edge-grid perceptual hash (`u64`)
//! and directed screen-transition graph (`(prev_hash, action_id) -> next_hash`)
//! for <1 ms off-graph / unexpected-popup detection.

use crate::data_service::ModuleRegistry;

/// This module's registry, stacked into the data service.
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[crate::data_service::CallSpec {
        capability: "core.vision.state-hash",
        inputs: &["bgra-frame"],
        outputs: &["edge-phash", "transition-verdict"],
        subscribes: &[crate::data_service::DataTopic::Context],
        publishes: &[],
    }],
    calls: &[],
};

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::String;
use serde::{Deserialize, Serialize};

/// hot_path
///
/// Computes a 64-bit structural horizontal/vertical gradient hash over an 8×8
/// downsampled luma grid of a BGRA frame. Illumination-tolerant and <1 ms on 1080p.
pub fn compute_edge_grid_phash(bgra: &[u8], width: usize, height: usize) -> u64 {
    if width < 9 || height < 9 || bgra.len() < width.saturating_mul(height).saturating_mul(4) {
        return 0;
    }

    // Sample a 9×9 luma grid so we get 8×8 horizontal + diagonal structure bits.
    let mut grid = [[0u32; 9]; 9];
    for gy in 0..9 {
        let y = (gy * (height - 1)) / 8;
        let row_base = y * width * 4;
        for gx in 0..9 {
            let x = (gx * (width - 1)) / 8;
            let idx = row_base + x * 4;
            let b = bgra[idx] as u32;
            let g = bgra[idx + 1] as u32;
            let r = bgra[idx + 2] as u32;
            // Integer Rec.601 luma approximation
            grid[gy][gx] = (r * 77 + g * 150 + b * 29) >> 8;
        }
    }

    let mut hash = 0u64;
    let mut bit = 0u32;
    for y in 0..8 {
        for x in 0..8 {
            let gx = grid[y][x + 1].abs_diff(grid[y][x]);
            let gy = grid[y + 1][x].abs_diff(grid[y][x]);
            // Encode dominant structural gradient direction/polarity
            if grid[y][x] > grid[y][x + 1] || gx > gy + 12 {
                hash |= 1u64 << bit;
            }
            bit += 1;
        }
    }
    hash
}

/// hot_path
#[inline]
pub fn hamming_distance(a: u64, b: u64) -> u32 {
    (a ^ b).count_ones()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TransitionVerdict {
    KnownState,
    KnownTransition,
    OffGraphSurprise { min_hamming: u32 },
}

/// Directed perceptual state graph learned from normal transitions.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateGraphTracker {
    pub max_hamming_tolerance: u32,
    known_hashes: BTreeSet<u64>,
    edges: BTreeMap<(u64, String), BTreeSet<u64>>,
}

impl StateGraphTracker {
    pub fn new(max_hamming_tolerance: u32) -> Self {
        Self {
            max_hamming_tolerance,
            known_hashes: BTreeSet::new(),
            edges: BTreeMap::new(),
        }
    }

    pub fn record_transition(&mut self, prev_hash: u64, action_id: &str, next_hash: u64) {
        self.known_hashes.insert(prev_hash);
        self.known_hashes.insert(next_hash);
        self.edges
            .entry((prev_hash, String::from(action_id)))
            .or_default()
            .insert(next_hash);
    }

    pub fn evaluate_state(
        &self,
        prev_hash: u64,
        action_id: &str,
        current_hash: u64,
    ) -> TransitionVerdict {
        if let Some(targets) = self.edges.get(&(prev_hash, String::from(action_id))) {
            if targets
                .iter()
                .any(|&h| hamming_distance(h, current_hash) <= self.max_hamming_tolerance)
            {
                return TransitionVerdict::KnownTransition;
            }
        }
        let min_hamming = self
            .known_hashes
            .iter()
            .map(|&h| hamming_distance(h, current_hash))
            .min()
            .unwrap_or(64);
        if min_hamming <= self.max_hamming_tolerance {
            TransitionVerdict::KnownState
        } else {
            TransitionVerdict::OffGraphSurprise { min_hamming }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_bgra(w: usize, h: usize, top_r: u8, bottom_r: u8, modal: bool) -> alloc::vec::Vec<u8> {
        let mut buf = alloc::vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let idx = (y * w + x) * 4;
                let in_modal =
                    modal && x > w / 4 && x < (3 * w) / 4 && y > h / 4 && y < (3 * h) / 4;
                let r = if in_modal {
                    240
                } else if y < h / 2 {
                    top_r
                } else {
                    bottom_r
                };
                buf[idx] = 20;
                buf[idx + 1] = (x % 200) as u8;
                buf[idx + 2] = r;
                buf[idx + 3] = 255;
            }
        }
        buf
    }

    #[test]
    fn state_graph_detects_unexpected_modal_popup() {
        let inv = make_bgra(320, 180, 30, 120, false);
        let craft = make_bgra(320, 180, 180, 40, false);
        let popup = make_bgra(320, 180, 30, 120, true);

        let h_inv = compute_edge_grid_phash(&inv, 320, 180);
        let h_craft = compute_edge_grid_phash(&craft, 320, 180);
        let h_popup = compute_edge_grid_phash(&popup, 320, 180);

        let mut graph = StateGraphTracker::new(4);
        graph.record_transition(h_inv, "open_craft", h_craft);

        assert_eq!(
            graph.evaluate_state(h_inv, "open_craft", h_craft),
            TransitionVerdict::KnownTransition
        );
        assert!(matches!(
            graph.evaluate_state(h_inv, "open_craft", h_popup),
            TransitionVerdict::OffGraphSurprise { .. }
        ));
    }
}
