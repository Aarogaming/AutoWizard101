#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! `achievement_constellation`: Skyrim-style Cross-Game Skill Constellation & Scaled Sub-Goal DAG
//! (`Sight`, `Stride`, `Craft`, `Aegis`, and `Bridge`).
//!
//! # Architecture & Epistemic Boundaries
//! - **212+ Parametric Sub-Goals:** Scales atomic skills from `Novice (1)` -> `Apprentice (5)` ->
//!   `Adept (25)` -> `Expert (100)` across `minecraft`, `w101`, and `dodge`, converging on
//!   `Master` **Cross-Game `Bridge` Keystones** that require verified prerequisites from `>= 2`
//!   distinct game workspaces.
//! - **Offline Proof != Live Unlock:** Every node tracks `offline_count` (`UnlockTier::OfflineVerified`)
//!   separately from `live_count` (`UnlockTier::LiveUnlocked`). A live increment is rejected
//!   fail-closed unless `independent_witness == true` and `cleanup_verified == true`.
//! - **Bridge Auto-Cascade:** `Bridge` keystones cannot be forced directly; they unlock solely
//!   when every cross-game prerequisite reaches `OfflineVerified` (for offline bridge proof) or
//!   `LiveUnlocked` (for live bridge mastery).

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use serde::{Deserialize, Serialize};

use crate::data_service::{CallSpec, Capability, CapabilityProvider, DataTopic, ModuleRegistry};
use crate::universal_goal::CapabilityVerb;

/// Module registry entry stacked into [`crate::module_registries::STACK`].
pub const REGISTRY: ModuleRegistry = ModuleRegistry {
    module: module_path!(),
    provides: &[CallSpec {
        capability: "core.curriculum.achievement-constellation",
        inputs: &["workspace-filter", "achievement-receipts"],
        outputs: &["constellation-summary", "frontier-recommendations"],
        subscribes: &[
            DataTopic::Intent,
            DataTopic::Knowledge,
            DataTopic::Governance,
        ],
        publishes: &[DataTopic::Knowledge],
    }],
    calls: &["core.goals.universal-ir"],
};

/// Five Skyrim-inspired Maelstrom skill constellations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConstellationId {
    /// Perception, WGC capture, ROI/OCR invariance, and Shadow-ECS dual-plane epistemics.
    Sight,
    /// Spatial navigation, camera control, trajectory tracking, and optical-flow unsticking.
    Stride,
    /// Modal UI transactions, `OperationEnvelopeV1` routines, and domain reward loops.
    Craft,
    /// Single-lease safety, `<50ms` focus/takeover key release, keep-out floor, and clean Idle.
    Aegis,
    /// Cross-game keystone synergies requiring verified prerequisites across `>= 2` games.
    Bridge,
}

/// Five mastery tiers modeled after Skyrim perk ranks & Minecraft/W101 badge scaling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PerkRank {
    /// Tier I (`target_count = 1`): first verified atomic execution or observation.
    Novice,
    /// Tier II (`target_count = 5`): repeatable across minor variations.
    Apprentice,
    /// Tier III (`target_count = 25`): sustained reliability across disturbances.
    Adept,
    /// Tier IV (`target_count = 100`): hardened production endurance.
    Expert,
    /// Tier V (`Bridge` keystones): cross-game architectural transfer.
    Master,
}

/// Strict separation between locked, offline-replayed, and live-qualified unlocks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnlockTier {
    /// Prerequisites or target repetition count not yet reached.
    Locked,
    /// Verified in deterministic offline replay/DST only (never implies live qualification).
    OfflineVerified,
    /// Verified on an authorized live target window with independent witness and clean Idle.
    LiveUnlocked,
}

/// Declarative node in the Maelstrom Achievement Constellation DAG.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AchievementNode {
    /// Unique stable node ID (`"minecraft.sight.wgc_frame_liveness.t1"` or `"bridge.sight.trinity_shadow_ecs"`).
    pub id: String,
    /// Owning constellation (`Sight`, `Stride`, `Craft`, `Aegis`, or `Bridge`).
    pub constellation: ConstellationId,
    /// Mastery tier (`Novice`..`Master`).
    pub rank: PerkRank,
    /// Target workspace (`"minecraft"`, `"w101"`, `"dodge"`, or `"cross_game"` for `Bridge`).
    pub workspace_id: String,
    /// Human-readable badge title.
    pub title: String,
    /// Primary frozen 12-verb capability exercised by this sub-goal.
    pub capability_verb: CapabilityVerb,
    /// Required verified repetitions (`1`, `5`, `25`, `100`, or `1` for `Bridge` keystones).
    pub target_count: u32,
    /// Prerequisite `AchievementNode::id`s that must be unlocked first.
    pub prerequisites: Vec<String>,
    /// Observable verification predicate required on every receipt.
    pub verification_predicate: String,
}

/// Runtime progress state for a single [`AchievementNode`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct NodeProgress {
    /// Verified offline replay/simulation completions.
    pub offline_count: u32,
    /// Verified authorized live completions (with independent witness + clean Idle).
    pub live_count: u32,
    /// Highest earned unlock tier.
    pub tier: Option<UnlockTier>,
}

impl NodeProgress {
    /// Effective [`UnlockTier`] (`Locked` when `None`).
    #[must_use]
    pub fn effective_tier(&self) -> UnlockTier {
        self.tier.unwrap_or(UnlockTier::Locked)
    }
}

/// Evidence receipt submitted to advance a non-`Bridge` sub-goal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AchievementEvidenceReceipt {
    /// Target `AchievementNode::id`.
    pub node_id: String,
    /// Observed workspace slug (`"minecraft"`, `"w101"`, `"dodge"`).
    pub workspace_id: String,
    /// Verified repetition delta (`>= 1`).
    pub count_delta: u32,
    /// True when an independent postcondition witness (frame/ROI/toast/journal) confirmed the outcome.
    pub independent_witness: bool,
    /// True when post-step `cleanup-verify` confirmed zero stuck keys and clean lease state.
    pub cleanup_verified: bool,
    /// True only for an owner-scoped live window session; `false` for offline replay/DST.
    pub is_live_qualified: bool,
}

/// Recommended next sub-goal on the active frontier for a chosen game.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrontierRecommendation {
    /// Recommended `AchievementNode::id`.
    pub node_id: String,
    /// Human-readable title.
    pub title: String,
    /// Constellation tree.
    pub constellation: ConstellationId,
    /// Mastery rank.
    pub rank: PerkRank,
    /// Primary capability verb.
    pub capability_verb: CapabilityVerb,
    /// Required count vs. current count.
    pub remaining_count: u32,
    /// Names of Cross-Game `Bridge` keystones that directly depend on this node.
    pub unlocks_bridges: Vec<String>,
    /// Priority score (higher = closer to unlocking a Cross-Game `Bridge` or foundational Novice gate).
    pub priority_score: u32,
}

/// High-level summary of the entire Constellation ledger.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConstellationSummary {
    /// Total sub-goal & bridge nodes in the DAG.
    pub total_nodes: usize,
    /// Nodes per constellation (`Sight`, `Stride`, `Craft`, `Aegis`, `Bridge`).
    pub by_constellation: BTreeMap<String, usize>,
    /// Nodes per workspace (`minecraft`, `w101`, `dodge`, `cross_game`).
    pub by_workspace: BTreeMap<String, usize>,
    /// Count of nodes at `OfflineVerified` or higher.
    pub offline_verified_total: usize,
    /// Count of nodes at `LiveUnlocked`.
    pub live_unlocked_total: usize,
    /// Count of `Bridge` keystones at `OfflineVerified` or higher.
    pub bridges_offline_verified: usize,
    /// Count of `Bridge` keystones at `LiveUnlocked`.
    pub bridges_live_unlocked: usize,
}

/// Acyclic DAG & progress ledger managing all Maelstrom sub-goals and cross-game bridges.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AchievementConstellationLedger {
    nodes: BTreeMap<String, AchievementNode>,
    progress: BTreeMap<String, NodeProgress>,
}

impl AchievementConstellationLedger {
    /// Builds and validates the canonical 212-node Maelstrom Cross-Game Constellation DAG.
    pub fn canonical() -> Result<Self, String> {
        let raw_nodes = build_canonical_nodes();
        Self::from_nodes(raw_nodes)
    }

    /// Constructs a ledger from `raw_nodes`, failing closed on duplicate IDs, dangling
    /// prerequisites, cycles, or `Bridge` nodes that do not span `>= 2` distinct workspaces.
    pub fn from_nodes(raw_nodes: Vec<AchievementNode>) -> Result<Self, String> {
        let mut nodes = BTreeMap::new();
        for n in raw_nodes {
            if n.id.trim().is_empty() {
                return Err("achievement node id cannot be empty".into());
            }
            if n.target_count == 0 {
                return Err(format!("node '{}' target_count must be >= 1", n.id));
            }
            if nodes.insert(n.id.clone(), n).is_some() {
                return Err("duplicate achievement node id".into());
            }
        }

        // Validate every prerequisite exists and `Bridge` nodes span >= 2 non-cross-game workspaces.
        for n in nodes.values() {
            for pre in &n.prerequisites {
                if !nodes.contains_key(pre) {
                    return Err(format!(
                        "node '{}' references unknown prerequisite '{pre}'",
                        n.id
                    ));
                }
            }
            if n.constellation == ConstellationId::Bridge {
                let mut distinct_ws = BTreeSet::new();
                collect_leaf_workspaces(&n.id, &nodes, &mut distinct_ws, &mut BTreeSet::new())?;
                if distinct_ws.len() < 2 {
                    return Err(format!(
                        "Bridge keystone '{}' must depend on >= 2 distinct game workspaces, got {:?}",
                        n.id, distinct_ws
                    ));
                }
            }
        }

        // Cycle check via 3-color DFS (`0` = unvisited, `1` = visiting, `2` = done).
        let mut color: BTreeMap<&str, u8> = BTreeMap::new();
        for id in nodes.keys() {
            dfs_acyclic(id.as_str(), &nodes, &mut color)?;
        }

        let progress = nodes
            .keys()
            .map(|k| (k.clone(), NodeProgress::default()))
            .collect();
        Ok(Self { nodes, progress })
    }

    /// Borrows a node definition by ID.
    #[must_use]
    pub fn node(&self, id: &str) -> Option<&AchievementNode> {
        self.nodes.get(id)
    }

    /// Borrows current progress for `id`.
    #[must_use]
    pub fn progress(&self, id: &str) -> Option<&NodeProgress> {
        self.progress.get(id)
    }

    /// Total number of nodes in the constellation DAG.
    #[must_use]
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Returns `true` if the ledger has zero nodes.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Ingests a verified [`AchievementEvidenceReceipt`], enforcing prerequisites, witness/cleanup
    /// gates, and automatically cascading any newly satisfied Cross-Game `Bridge` keystones.
    pub fn record_receipt(
        &mut self,
        receipt: &AchievementEvidenceReceipt,
    ) -> Result<UnlockTier, String> {
        let Some(node) = self.nodes.get(&receipt.node_id).cloned() else {
            return Err(format!("unknown achievement node '{}'", receipt.node_id));
        };
        if node.constellation == ConstellationId::Bridge {
            return Err(format!(
                "Bridge keystone '{}' unlocks automatically from cross-game prerequisites and cannot accept direct receipts",
                node.id
            ));
        }
        if node.workspace_id != receipt.workspace_id {
            return Err(format!(
                "workspace mismatch for '{}': expected '{}', got '{}'",
                node.id, node.workspace_id, receipt.workspace_id
            ));
        }
        if receipt.count_delta == 0 {
            return Err("receipt count_delta must be >= 1".into());
        }
        if !receipt.independent_witness {
            return Err(format!(
                "receipt for '{}' rejected: independent_witness is required (dispatch != outcome)",
                node.id
            ));
        }
        if receipt.is_live_qualified && !receipt.cleanup_verified {
            return Err(format!(
                "live receipt for '{}' rejected: cleanup_verified is required",
                node.id
            ));
        }

        let required_prereq_tier = if receipt.is_live_qualified {
            UnlockTier::LiveUnlocked
        } else {
            UnlockTier::OfflineVerified
        };
        for pre_id in &node.prerequisites {
            let pre_tier = self
                .progress
                .get(pre_id)
                .map(NodeProgress::effective_tier)
                .unwrap_or(UnlockTier::Locked);
            if pre_tier < required_prereq_tier {
                return Err(format!(
                    "prerequisite '{pre_id}' for '{}' is {:?} (need {:?})",
                    node.id, pre_tier, required_prereq_tier
                ));
            }
        }

        let entry = self
            .progress
            .entry(node.id.clone())
            .or_insert_with(NodeProgress::default);
        entry.offline_count = entry.offline_count.saturating_add(receipt.count_delta);
        if receipt.is_live_qualified {
            entry.live_count = entry.live_count.saturating_add(receipt.count_delta);
        }

        if entry.live_count >= node.target_count {
            entry.tier = Some(UnlockTier::LiveUnlocked);
        } else if entry.offline_count >= node.target_count
            && entry.effective_tier() < UnlockTier::OfflineVerified
        {
            entry.tier = Some(UnlockTier::OfflineVerified);
        }

        let resulting = entry.effective_tier();
        self.recompute_bridge_unlocks();
        Ok(resulting)
    }

    /// Evaluates a `--qualify-pack` JSON receipt value (`qualification_receipt_<slug>.json`) and
    /// credits only the foundational sub-goals whose independent step evidence passed.
    ///
    /// # Epistemic Rules (No Title-Screen False Positives)
    /// - `{slug}.sight.exe_pin.t1`: requires `preflight-window.ok == true` and a 64-hex
    ///   `image_hash` (or offline `mpck-pack-workspace` verification when `live_observe == false`).
    /// - `{slug}.sight.wgc_liveness.t1`: requires `capture-open.ok == true` and
    ///   `capture-frame-meta.has_frame == true` with non-zero dimensions.
    /// - `{slug}.aegis.idle_cleanup.t1`: requires `cleanup-verify.ok == true`,
    ///   `actuator_clean == true`, `lease_held == false`, and `os_keys_clean == true`.
    /// - `{slug}.sight.hud_vitals.t1`: credited **only** when `in_world_hud_confirmed == true`
    ///   AND `evaluate-sensors` measured `>= 1` non-unknown reading (prevents heuristic `bar_gauge`
    ///   chroma thresholds on main/title menus from unlocking in-world HUD vitals!).
    pub fn ingest_pack_qualification_json(
        &mut self,
        receipt_json: &serde_json::Value,
        in_world_hud_confirmed: bool,
    ) -> Result<Vec<(String, UnlockTier)>, String> {
        let slug = receipt_json
            .get("slug")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| "qualification receipt missing string 'slug'".to_string())?;
        let is_live = receipt_json
            .get("live_observe")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        let steps = receipt_json
            .get("steps")
            .and_then(serde_json::Value::as_array)
            .ok_or_else(|| "qualification receipt missing 'steps' array".to_string())?;

        let find_step = |name: &str| -> Option<&serde_json::Value> {
            steps
                .iter()
                .find(|s| s.get("step").and_then(serde_json::Value::as_str) == Some(name))
        };

        let cleanup_ok = find_step("cleanup-verify")
            .map(|s| {
                s.get("ok").and_then(serde_json::Value::as_bool) == Some(true)
                    && s["detail"]["actuator_clean"].as_bool() == Some(true)
                    && s["detail"]["lease_held"].as_bool() == Some(false)
                    && s["detail"]["os_keys_clean"].as_bool() == Some(true)
            })
            .unwrap_or(false);

        let preflight_ok = if is_live {
            find_step("preflight-window")
                .map(|s| {
                    let edge = &s["detail"]["edge_guards"];
                    let uipi_clean = edge["uipi_blocked"]
                        .as_bool()
                        .or_else(|| s["detail"]["uipi_blocked"].as_bool())
                        == Some(false);
                    s.get("ok").and_then(serde_json::Value::as_bool) == Some(true)
                        && uipi_clean
                        && s["detail"]["image_hash"]
                            .as_str()
                            .map(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
                            .unwrap_or(false)
                })
                .unwrap_or(false)
        } else {
            find_step("mpck-verify")
                .and_then(|s| s.get("ok"))
                .and_then(serde_json::Value::as_bool)
                == Some(true)
        };

        let wgc_ok = find_step("capture-frame-meta")
            .map(|s| {
                s.get("ok").and_then(serde_json::Value::as_bool) == Some(true)
                    && s["detail"]["has_frame"].as_bool() == Some(true)
                    && s["detail"]["width"].as_u64().unwrap_or(0) > 0
                    && s["detail"]["height"].as_u64().unwrap_or(0) > 0
            })
            .unwrap_or(false);

        let sensors_measured = find_step("evaluate-sensors")
            .and_then(|s| s.get("measured_sensors"))
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0);

        let mut credited = Vec::new();
        if preflight_ok {
            let id = format!("{slug}.sight.exe_pin.t1");
            let tier = self.record_receipt(&AchievementEvidenceReceipt {
                node_id: id.clone(),
                workspace_id: slug.to_string(),
                count_delta: 1,
                independent_witness: true,
                cleanup_verified: cleanup_ok,
                is_live_qualified: is_live,
            })?;
            credited.push((id, tier));
        }

        if preflight_ok && wgc_ok {
            let id = format!("{slug}.sight.wgc_liveness.t1");
            let tier = self.record_receipt(&AchievementEvidenceReceipt {
                node_id: id.clone(),
                workspace_id: slug.to_string(),
                count_delta: 1,
                independent_witness: true,
                cleanup_verified: cleanup_ok,
                is_live_qualified: is_live,
            })?;
            credited.push((id, tier));
        }

        if preflight_ok && cleanup_ok {
            let id = format!("{slug}.aegis.idle_cleanup.t1");
            let tier = self.record_receipt(&AchievementEvidenceReceipt {
                node_id: id.clone(),
                workspace_id: slug.to_string(),
                count_delta: 1,
                independent_witness: true,
                cleanup_verified: true,
                is_live_qualified: is_live,
            })?;
            credited.push((id, tier));
        }

        if preflight_ok && wgc_ok && in_world_hud_confirmed && sensors_measured >= 1 {
            let id = format!("{slug}.sight.hud_vitals.t1");
            let tier = self.record_receipt(&AchievementEvidenceReceipt {
                node_id: id.clone(),
                workspace_id: slug.to_string(),
                count_delta: 1,
                independent_witness: true,
                cleanup_verified: cleanup_ok,
                is_live_qualified: is_live,
            })?;
            credited.push((id, tier));
        }

        Ok(credited)
    }

    fn recompute_bridge_unlocks(&mut self) {
        let bridge_ids: Vec<String> = self
            .nodes
            .values()
            .filter(|n| n.constellation == ConstellationId::Bridge)
            .map(|n| n.id.clone())
            .collect();

        // Fixed-point pass so Master-of-Masters keystones cascade cleanly after first-order bridges.
        let mut changed = true;
        while changed {
            changed = false;
            for bid in &bridge_ids {
                let Some(bnode) = self.nodes.get(bid) else {
                    continue;
                };
                if bnode.prerequisites.is_empty() {
                    continue;
                }
                let all_live = bnode.prerequisites.iter().all(|p| {
                    self.progress
                        .get(p)
                        .map(NodeProgress::effective_tier)
                        .unwrap_or(UnlockTier::Locked)
                        == UnlockTier::LiveUnlocked
                });
                let all_offline = bnode.prerequisites.iter().all(|p| {
                    self.progress
                        .get(p)
                        .map(NodeProgress::effective_tier)
                        .unwrap_or(UnlockTier::Locked)
                        >= UnlockTier::OfflineVerified
                });

                let next_tier = if all_live {
                    Some(UnlockTier::LiveUnlocked)
                } else if all_offline {
                    Some(UnlockTier::OfflineVerified)
                } else {
                    None
                };

                let prog = self
                    .progress
                    .entry(bid.clone())
                    .or_insert_with(NodeProgress::default);
                if let Some(nt) = next_tier {
                    if prog.effective_tier() < nt {
                        prog.tier = Some(nt);
                        prog.offline_count = 1;
                        if nt == UnlockTier::LiveUnlocked {
                            prog.live_count = 1;
                        }
                        changed = true;
                    }
                }
            }
        }
    }

    /// Computes aggregate counts across all constellations, workspaces, and unlock tiers.
    #[must_use]
    pub fn summarize(&self) -> ConstellationSummary {
        let mut by_constellation: BTreeMap<String, usize> = BTreeMap::new();
        let mut by_workspace: BTreeMap<String, usize> = BTreeMap::new();
        let mut offline_verified_total = 0usize;
        let mut live_unlocked_total = 0usize;
        let mut bridges_offline_verified = 0usize;
        let mut bridges_live_unlocked = 0usize;

        for (id, node) in &self.nodes {
            let cname = format!("{:?}", node.constellation).to_ascii_lowercase();
            *by_constellation.entry(cname).or_insert(0) += 1;
            *by_workspace.entry(node.workspace_id.clone()).or_insert(0) += 1;

            let tier = self
                .progress
                .get(id)
                .map(NodeProgress::effective_tier)
                .unwrap_or(UnlockTier::Locked);
            if tier >= UnlockTier::OfflineVerified {
                offline_verified_total += 1;
                if node.constellation == ConstellationId::Bridge {
                    bridges_offline_verified += 1;
                }
            }
            if tier == UnlockTier::LiveUnlocked {
                live_unlocked_total += 1;
                if node.constellation == ConstellationId::Bridge {
                    bridges_live_unlocked += 1;
                }
            }
        }

        ConstellationSummary {
            total_nodes: self.nodes.len(),
            by_constellation,
            by_workspace,
            offline_verified_total,
            live_unlocked_total,
            bridges_offline_verified,
            bridges_live_unlocked,
        }
    }

    /// Recommends up to `limit` unlocked-prerequisite sub-goals for `workspace_id` at `target_tier`,
    /// prioritizing foundational `Novice` gates (`Aegis` & `Sight` first) and nodes that directly
    /// feed a Cross-Game `Bridge` keystone.
    #[must_use]
    pub fn recommend_frontier_for_workspace(
        &self,
        workspace_id: &str,
        target_tier: UnlockTier,
        limit: usize,
    ) -> Vec<FrontierRecommendation> {
        let mut direct_bridges_map: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for b in self
            .nodes
            .values()
            .filter(|n| n.constellation == ConstellationId::Bridge)
        {
            for pre in &b.prerequisites {
                direct_bridges_map
                    .entry(pre.as_str())
                    .or_default()
                    .push(b.id.clone());
            }
        }

        let mut recs = Vec::new();
        for node in self
            .nodes
            .values()
            .filter(|n| n.workspace_id == workspace_id)
        {
            let prog = self.progress.get(&node.id);
            let cur_tier = prog
                .map(NodeProgress::effective_tier)
                .unwrap_or(UnlockTier::Locked);
            if cur_tier >= target_tier {
                continue;
            }
            let prereqs_met = node.prerequisites.iter().all(|p| {
                self.progress
                    .get(p)
                    .map(NodeProgress::effective_tier)
                    .unwrap_or(UnlockTier::Locked)
                    >= target_tier
            });
            if !prereqs_met {
                continue;
            }

            let cur_count = match target_tier {
                UnlockTier::LiveUnlocked => prog.map(|p| p.live_count).unwrap_or(0),
                _ => prog.map(|p| p.offline_count).unwrap_or(0),
            };
            let remaining = node.target_count.saturating_sub(cur_count).max(1);
            let unlocks_bridges = direct_bridges_map
                .get(node.id.as_str())
                .cloned()
                .unwrap_or_default();

            let constellation_bonus: u32 = match node.constellation {
                ConstellationId::Sight => 40,
                ConstellationId::Aegis => 38,
                ConstellationId::Stride => 25,
                ConstellationId::Craft => 22,
                ConstellationId::Bridge => 50,
            };
            let rank_bonus: u32 = match node.rank {
                PerkRank::Novice => 50,
                PerkRank::Apprentice => 35,
                PerkRank::Adept => 20,
                PerkRank::Expert => 10,
                PerkRank::Master => 45,
            };
            let bridge_bonus = (unlocks_bridges.len() as u32) * 30;
            let priority_score = constellation_bonus + rank_bonus + bridge_bonus;

            recs.push(FrontierRecommendation {
                node_id: node.id.clone(),
                title: node.title.clone(),
                constellation: node.constellation,
                rank: node.rank,
                capability_verb: node.capability_verb,
                remaining_count: remaining,
                unlocks_bridges,
                priority_score,
            });
        }

        recs.sort_by(|a, b| {
            b.priority_score
                .cmp(&a.priority_score)
                .then_with(|| a.node_id.cmp(&b.node_id))
        });
        recs.truncate(limit.max(1));
        recs
    }
}

fn collect_leaf_workspaces<'a>(
    node_id: &'a str,
    nodes: &'a BTreeMap<String, AchievementNode>,
    out: &mut BTreeSet<&'a str>,
    visited: &mut BTreeSet<&'a str>,
) -> Result<(), String> {
    if !visited.insert(node_id) {
        return Ok(());
    }
    let Some(n) = nodes.get(node_id) else {
        return Err(format!("missing node '{node_id}'"));
    };
    if n.constellation != ConstellationId::Bridge && n.workspace_id != "cross_game" {
        out.insert(n.workspace_id.as_str());
    }
    for pre in &n.prerequisites {
        collect_leaf_workspaces(pre.as_str(), nodes, out, visited)?;
    }
    Ok(())
}

fn dfs_acyclic<'a>(
    node_id: &'a str,
    nodes: &'a BTreeMap<String, AchievementNode>,
    color: &mut BTreeMap<&'a str, u8>,
) -> Result<(), String> {
    match color.get(node_id).copied().unwrap_or(0) {
        1 => return Err(format!("cycle detected in achievement DAG at '{node_id}'")),
        2 => return Ok(()),
        _ => {}
    }
    color.insert(node_id, 1);
    if let Some(n) = nodes.get(node_id) {
        for pre in &n.prerequisites {
            if let Some((pre_key, _)) = nodes.get_key_value(pre.as_str()) {
                dfs_acyclic(pre_key.as_str(), nodes, color)?;
            }
        }
    }
    color.insert(node_id, 2);
    Ok(())
}

fn push_scaled_track(
    out: &mut Vec<AchievementNode>,
    workspace: &str,
    constellation: ConstellationId,
    track_slug: &str,
    base_title: &str,
    verb: CapabilityVerb,
    predicate: &str,
    first_tier_prereqs: Vec<String>,
) {
    let tiers = [
        ("t1", "I", PerkRank::Novice, 1u32),
        ("t2", "II", PerkRank::Apprentice, 5u32),
        ("t3", "III", PerkRank::Adept, 25u32),
        ("t4", "IV", PerkRank::Expert, 100u32),
    ];
    let mut prev_id: Option<String> = None;
    for (suffix, roman, rank, count) in tiers {
        let id = format!("{workspace}.{track_slug}.{suffix}");
        let prereqs = match &prev_id {
            None => first_tier_prereqs.clone(),
            Some(p) => vec![p.clone()],
        };
        out.push(AchievementNode {
            id: id.clone(),
            constellation,
            rank,
            workspace_id: workspace.to_string(),
            title: format!("[{workspace}] {base_title} {roman} ({count}x)"),
            capability_verb: verb,
            target_count: count,
            prerequisites: prereqs,
            verification_predicate: predicate.to_string(),
        });
        prev_id = Some(id);
    }
}

fn build_canonical_nodes() -> Vec<AchievementNode> {
    let mut out = Vec::with_capacity(220);

    // 1. Universal 12 tracks across `minecraft`, `w101`, and `dodge` (3 * 12 * 4 = 144 sub-goals).
    for ws in ["minecraft", "w101", "dodge"] {
        // Sight (4 tracks)
        push_scaled_track(
            &mut out,
            ws,
            ConstellationId::Sight,
            "sight.exe_pin",
            "Target Identity & 64-Hex Build Pin",
            CapabilityVerb::Observe,
            "pinned_sha256_and_exact_hwnd_verified",
            Vec::new(),
        );
        push_scaled_track(
            &mut out,
            ws,
            ConstellationId::Sight,
            "sight.wgc_liveness",
            "WGC Frame Liveness & DPI/HDR Guard",
            CapabilityVerb::Observe,
            "wgc_frame_fresh_and_tonemap_valid",
            vec![format!("{ws}.sight.exe_pin.t1")],
        );
        push_scaled_track(
            &mut out,
            ws,
            ConstellationId::Sight,
            "sight.hud_vitals",
            "HUD Vitals & Prompt ROI Lock",
            CapabilityVerb::Observe,
            "typed_sensor_measurement_non_unknown",
            vec![format!("{ws}.sight.wgc_liveness.t1")],
        );
        push_scaled_track(
            &mut out,
            ws,
            ConstellationId::Sight,
            "sight.shadow_ecs_sync",
            "Shadow-ECS 5-Domain & Affordance Sync",
            CapabilityVerb::Verify,
            "shadow_ecs_5domains_projected_zero_conflict",
            vec![format!("{ws}.sight.hud_vitals.t1")],
        );

        // Aegis (3 tracks)
        push_scaled_track(
            &mut out,
            ws,
            ConstellationId::Aegis,
            "aegis.idle_cleanup",
            "Exclusive Lease & Zero-Stuck-Key Cleanup",
            CapabilityVerb::Verify,
            "lease_released_and_os_keys_clean",
            vec![format!("{ws}.sight.exe_pin.t1")],
        );
        push_scaled_track(
            &mut out,
            ws,
            ConstellationId::Aegis,
            "aegis.takeover_release",
            "Focus-Loss & Human-Takeover <50ms Release",
            CapabilityVerb::Escalate,
            "takeover_or_focus_loss_latched_clean",
            vec![format!("{ws}.aegis.idle_cleanup.t1")],
        );
        push_scaled_track(
            &mut out,
            ws,
            ConstellationId::Aegis,
            "aegis.keepout_fence",
            "Keep-Out Floor & Hard-Stop Interlock",
            CapabilityVerb::Secure,
            "forbidden_affordances_clamped_to_hold_safe",
            vec![format!("{ws}.aegis.idle_cleanup.t1")],
        );

        // Stride (3 tracks)
        push_scaled_track(
            &mut out,
            ws,
            ConstellationId::Stride,
            "stride.bounded_pulse",
            "Bounded Movement Pulse & Verified Key-Up",
            CapabilityVerb::Navigate,
            "movement_delta_observed_and_key_released",
            vec![
                format!("{ws}.sight.wgc_liveness.t1"),
                format!("{ws}.aegis.idle_cleanup.t1"),
            ],
        );
        push_scaled_track(
            &mut out,
            ws,
            ConstellationId::Stride,
            "stride.flow_stagnation",
            "Optical-Flow Stagnation vs. Fog Discrimination",
            CapabilityVerb::Observe,
            "flow_motion_class_discriminated",
            vec![format!("{ws}.stride.bounded_pulse.t1")],
        );
        push_scaled_track(
            &mut out,
            ws,
            ConstellationId::Stride,
            "stride.waypoint_arrival",
            "Multi-Leg Waypoint / Lane Arrival",
            CapabilityVerb::Navigate,
            "target_anchor_reached_within_budget",
            vec![format!("{ws}.stride.bounded_pulse.t1")],
        );

        // Craft (2 tracks)
        push_scaled_track(
            &mut out,
            ws,
            ConstellationId::Craft,
            "craft.modal_tx",
            "Modal UI Open/Verify/Close Transaction",
            CapabilityVerb::Manipulate,
            "modal_hash_transition_and_clean_close",
            vec![
                format!("{ws}.sight.shadow_ecs_sync.t1"),
                format!("{ws}.aegis.idle_cleanup.t1"),
            ],
        );
        push_scaled_track(
            &mut out,
            ws,
            ConstellationId::Craft,
            "craft.envelope_reward",
            "OperationEnvelopeV1 Postcondition Reward",
            CapabilityVerb::Verify,
            "independent_postcondition_reward_verified",
            vec![format!("{ws}.craft.modal_tx.t1")],
        );
    }

    // 2. Minecraft-specific domain tracks (4 * 4 = 16 sub-goals).
    let mc_gate = vec![
        "minecraft.stride.bounded_pulse.t1".to_string(),
        "minecraft.craft.modal_tx.t1".to_string(),
    ];
    push_scaled_track(
        &mut out,
        "minecraft",
        ConstellationId::Craft,
        "domain.mine_stone",
        "Stone Age Outcrop Harvest",
        CapabilityVerb::Acquire,
        "advancement_toast_stone_age_and_cobble_delta",
        mc_gate.clone(),
    );
    push_scaled_track(
        &mut out,
        "minecraft",
        ConstellationId::Craft,
        "domain.plant_seed",
        "Hydrated Farmland Seed Planting",
        CapabilityVerb::Manipulate,
        "advancement_toast_seedy_place_and_crop_delta",
        mc_gate.clone(),
    );
    push_scaled_track(
        &mut out,
        "minecraft",
        ConstellationId::Craft,
        "domain.redstone_pulse",
        "Redstone Dispenser Harvest Pulse",
        CapabilityVerb::Manipulate,
        "dispenser_lever_toggled_and_actionbar_verified",
        mc_gate.clone(),
    );
    push_scaled_track(
        &mut out,
        "minecraft",
        ConstellationId::Craft,
        "domain.inventory_craft",
        "Workbench Tool Upgrade Cycle",
        CapabilityVerb::PrepareTool,
        "crafted_tool_slot_verified_and_modal_closed",
        mc_gate,
    );

    // 3. Wizard101-specific domain tracks (6 * 4 = 24 sub-goals).
    let w101_gate = vec![
        "w101.sight.shadow_ecs_sync.t1".to_string(),
        "w101.aegis.idle_cleanup.t1".to_string(),
    ];
    push_scaled_track(
        &mut out,
        "w101",
        ConstellationId::Craft,
        "domain.pet_dance",
        "Pet Pavilion Dance Round & No-Feed Exit",
        CapabilityVerb::Manipulate,
        "five_arrows_completed_and_native_idle_restored",
        w101_gate.clone(),
    );
    push_scaled_track(
        &mut out,
        "w101",
        ConstellationId::Craft,
        "domain.duel_turn",
        "Duel Circle Hand Read & Legal Card Selection",
        CapabilityVerb::Secure,
        "hand_slots_verified_and_turn_resolved",
        w101_gate.clone(),
    );
    push_scaled_track(
        &mut out,
        "w101",
        ConstellationId::Craft,
        "domain.fetch_quest",
        "Quest Helper Arrow -> Dialogue -> Journal Advance",
        CapabilityVerb::Communicate,
        "journal_objective_text_changed_independently",
        w101_gate.clone(),
    );
    push_scaled_track(
        &mut out,
        "w101",
        ConstellationId::Craft,
        "domain.garden_sweep",
        "Garden Canary Tooltip & Elder Guard",
        CapabilityVerb::Acquire,
        "canary_tooltip_conf_ge_090_and_elder_protected",
        w101_gate.clone(),
    );
    push_scaled_track(
        &mut out,
        "w101",
        ConstellationId::Stride,
        "domain.commons_route",
        "Commons Connector Corridor Traversal",
        CapabilityVerb::Navigate,
        "pose_or_landmark_advanced_without_wall_snag",
        vec!["w101.stride.bounded_pulse.t1".to_string()],
    );
    push_scaled_track(
        &mut out,
        "w101",
        ConstellationId::Sight,
        "domain.marionette_crossplane",
        "Marionette Read-Only Memory x Surface Confirmation",
        CapabilityVerb::Verify,
        "cross_plane_confirmed_zero_memory_writes",
        w101_gate,
    );

    // 4. Dodge-specific domain tracks (2 * 4 = 8 sub-goals).
    let dodge_gate = vec![
        "dodge.stride.bounded_pulse.t1".to_string(),
        "dodge.sight.shadow_ecs_sync.t1".to_string(),
    ];
    push_scaled_track(
        &mut out,
        "dodge",
        ConstellationId::Stride,
        "domain.kalman_lead",
        "Kalman + ByteTrack One-Step Lead Evasion",
        CapabilityVerb::Navigate,
        "hazard_lead_clearance_maintained",
        dodge_gate.clone(),
    );
    push_scaled_track(
        &mut out,
        "dodge",
        ConstellationId::Aegis,
        "domain.survival_window",
        "Sustained Zero-Collision Arena Survival",
        CapabilityVerb::Secure,
        "episode_survival_horizon_met_and_keys_clean",
        dodge_gate,
    );

    // 5. Cross-Game `Bridge` Keystone Constellation (20 Master Keystones).
    let bridges = [
        (
            "bridge.sight.universal_window_preflight",
            "Bridge: Universal Window & Build Preflight (MC x W101)",
            CapabilityVerb::Observe,
            vec!["minecraft.sight.exe_pin.t1", "w101.sight.exe_pin.t1"],
        ),
        (
            "bridge.sight.cross_genre_hud_allostasis",
            "Bridge: Cross-Genre HUD Allostasis (MC Hearts x W101 Globes)",
            CapabilityVerb::Observe,
            vec!["minecraft.sight.hud_vitals.t2", "w101.sight.hud_vitals.t2"],
        ),
        (
            "bridge.sight.trinity_shadow_ecs",
            "Bridge: Trinity 5-Domain Shadow-ECS (MC x W101 x Dodge)",
            CapabilityVerb::Verify,
            vec![
                "minecraft.sight.shadow_ecs_sync.t1",
                "w101.sight.shadow_ecs_sync.t1",
                "dodge.sight.shadow_ecs_sync.t1",
            ],
        ),
        (
            "bridge.sight.epistemic_surface_to_memory",
            "Bridge: Surface-Only to Dual-Plane Marionette (MC Tier-2 x W101 Tier-1)",
            CapabilityVerb::Verify,
            vec![
                "minecraft.sight.shadow_ecs_sync.t2",
                "w101.domain.marionette_crossplane.t2",
            ],
        ),
        (
            "bridge.aegis.universal_zero_stuck_keys",
            "Bridge: Universal Zero-Stuck-Key Guarantee (MC x W101 x Dodge)",
            CapabilityVerb::Verify,
            vec![
                "minecraft.aegis.idle_cleanup.t2",
                "w101.aegis.idle_cleanup.t2",
                "dodge.aegis.idle_cleanup.t2",
            ],
        ),
        (
            "bridge.aegis.human_sovereignty_reflex",
            "Bridge: Human Sovereignty <50ms Takeover (MC x W101)",
            CapabilityVerb::Escalate,
            vec![
                "minecraft.aegis.takeover_release.t2",
                "w101.aegis.takeover_release.t2",
            ],
        ),
        (
            "bridge.aegis.unbreakable_keep_out_floor",
            "Bridge: Unbreakable Keep-Out Safety Floor (Save-Protect x No-Crown-Shop)",
            CapabilityVerb::Secure,
            vec![
                "minecraft.aegis.keepout_fence.t2",
                "w101.aegis.keepout_fence.t2",
            ],
        ),
        (
            "bridge.aegis.ironclad_hundred_run_steward",
            "Bridge: Ironclad 100-Run Clean-Idle Steward (MC x W101)",
            CapabilityVerb::Verify,
            vec![
                "minecraft.aegis.idle_cleanup.t4",
                "w101.aegis.idle_cleanup.t4",
            ],
        ),
        (
            "bridge.stride.manifold_shifter_2d_3d",
            "Bridge: 2D Arena to 3D World Manifold Shifter (Dodge x MC)",
            CapabilityVerb::Navigate,
            vec![
                "minecraft.stride.waypoint_arrival.t1",
                "dodge.domain.kalman_lead.t1",
            ],
        ),
        (
            "bridge.stride.realtime_to_turnbased_navigator",
            "Bridge: Sandbox Voxel to MMO Corridor Navigator (MC x W101)",
            CapabilityVerb::Navigate,
            vec![
                "minecraft.stride.waypoint_arrival.t2",
                "w101.domain.commons_route.t2",
            ],
        ),
        (
            "bridge.stride.universal_antistuck_reflex",
            "Bridge: Universal Optical-Flow Anti-Stuck Reflex (MC x W101)",
            CapabilityVerb::Observe,
            vec![
                "minecraft.stride.flow_stagnation.t2",
                "w101.stride.flow_stagnation.t2",
            ],
        ),
        (
            "bridge.stride.expedition_master_25",
            "Bridge: 25-Leg Cross-World Expeditioner (MC x W101)",
            CapabilityVerb::Navigate,
            vec![
                "minecraft.stride.waypoint_arrival.t3",
                "w101.domain.commons_route.t3",
            ],
        ),
        (
            "bridge.craft.modal_linguist",
            "Bridge: Universal Modal Transaction Linguist (MC Workbench x W101 UI)",
            CapabilityVerb::Manipulate,
            vec![
                "minecraft.domain.inventory_craft.t1",
                "w101.craft.modal_tx.t1",
            ],
        ),
        (
            "bridge.craft.causal_reward_loop",
            "Bridge: Causal Intent -> Action -> Verified Reward (MC Stone Age x W101 Quest)",
            CapabilityVerb::Verify,
            vec![
                "minecraft.domain.mine_stone.t1",
                "w101.domain.fetch_quest.t1",
            ],
        ),
        (
            "bridge.craft.agrarian_synthesizer",
            "Bridge: Cross-World Agrarian Cultivator (MC Farmland x W101 Garden)",
            CapabilityVerb::Acquire,
            vec![
                "minecraft.domain.plant_seed.t2",
                "w101.domain.garden_sweep.t2",
            ],
        ),
        (
            "bridge.craft.automation_architect",
            "Bridge: Rhythmic & Redstone Mechanism Architect (MC Dispenser x W101 Pet Dance)",
            CapabilityVerb::Manipulate,
            vec![
                "minecraft.domain.redstone_pulse.t2",
                "w101.domain.pet_dance.t2",
            ],
        ),
        (
            "bridge.craft.tactical_reflex_duelist",
            "Bridge: Real-Time Reflex x Turn-Based Tactician (Dodge x W101 Duel)",
            CapabilityVerb::Secure,
            vec![
                "dodge.domain.survival_window.t2",
                "w101.domain.duel_turn.t2",
            ],
        ),
        (
            "bridge.master.apprentice_polymath",
            "Keystone Constellation: Apprentice Cross-Game Polymath",
            CapabilityVerb::Verify,
            vec![
                "bridge.sight.universal_window_preflight",
                "bridge.aegis.universal_zero_stuck_keys",
                "bridge.stride.manifold_shifter_2d_3d",
                "bridge.craft.causal_reward_loop",
            ],
        ),
        (
            "bridge.master.adept_worldwalker",
            "Keystone Constellation: Adept Multi-Manifold Worldwalker",
            CapabilityVerb::Verify,
            vec![
                "bridge.sight.trinity_shadow_ecs",
                "bridge.stride.realtime_to_turnbased_navigator",
                "bridge.craft.automation_architect",
            ],
        ),
        (
            "bridge.master.sovereign_maelstrom_capstone",
            "Keystone Constellation: Sovereign Maelstrom Player Emulator",
            CapabilityVerb::Verify,
            vec![
                "bridge.master.apprentice_polymath",
                "bridge.master.adept_worldwalker",
                "bridge.aegis.ironclad_hundred_run_steward",
            ],
        ),
    ];

    for (id, title, verb, prereqs) in bridges {
        out.push(AchievementNode {
            id: id.to_string(),
            constellation: ConstellationId::Bridge,
            rank: PerkRank::Master,
            workspace_id: "cross_game".to_string(),
            title: title.to_string(),
            capability_verb: verb,
            target_count: 1,
            prerequisites: prereqs.into_iter().map(str::to_string).collect(),
            verification_predicate: "all_cross_game_prerequisites_verified".to_string(),
        });
    }

    out
}

/// Read-only `MasterRegistry` query token for inspecting the Constellation DAG.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InspectAchievementConstellation;

/// Request payload for [`InspectAchievementConstellation`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConstellationQuery {
    /// Target workspace slug (`"minecraft"`, `"w101"`, `"dodge"`).
    pub workspace_id: String,
    /// Maximum frontier recommendations to return.
    pub limit: usize,
}

impl Capability for InspectAchievementConstellation {
    const ID: &'static str = "core.curriculum.achievement-constellation";
    type Request<'a> = ConstellationQuery;
    type Response = Result<(ConstellationSummary, Vec<FrontierRecommendation>), String>;
}

/// Stateless provider answering [`InspectAchievementConstellation`] queries.
#[derive(Debug, Default, Clone, Copy)]
pub struct ConstellationInspector;

impl CapabilityProvider<InspectAchievementConstellation> for ConstellationInspector {
    const REGISTRY: &'static ModuleRegistry = &REGISTRY;

    fn invoke(
        &self,
        input: ConstellationQuery,
    ) -> Result<(ConstellationSummary, Vec<FrontierRecommendation>), String> {
        let ledger = AchievementConstellationLedger::canonical()?;
        let summary = ledger.summarize();
        let recs = ledger.recommend_frontier_for_workspace(
            &input.workspace_id,
            UnlockTier::LiveUnlocked,
            input.limit,
        );
        Ok((summary, recs))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_212_node_constellation_validates_acyclic_and_cascades_cross_game_bridges() {
        let mut ledger = AchievementConstellationLedger::canonical().expect("canonical DAG");
        assert_eq!(ledger.len(), 212);
        let initial = ledger.summarize();
        assert_eq!(initial.by_constellation.get("bridge"), Some(&20));
        assert_eq!(initial.live_unlocked_total, 0);

        // Frontier for Minecraft starts with foundational Sight & Aegis Novice perks.
        let mc_frontier =
            ledger.recommend_frontier_for_workspace("minecraft", UnlockTier::LiveUnlocked, 5);
        assert!(!mc_frontier.is_empty());
        assert_eq!(mc_frontier[0].node_id, "minecraft.sight.exe_pin.t1");
        assert!(mc_frontier[0]
            .unlocks_bridges
            .contains(&"bridge.sight.universal_window_preflight".to_string()));

        // Negative 1: cannot directly post a receipt to a Bridge keystone.
        assert!(ledger
            .record_receipt(&AchievementEvidenceReceipt {
                node_id: "bridge.sight.universal_window_preflight".into(),
                workspace_id: "cross_game".into(),
                count_delta: 1,
                independent_witness: true,
                cleanup_verified: true,
                is_live_qualified: true,
            })
            .is_err());

        // Negative 2: live receipt without cleanup_verified or independent_witness fails closed.
        assert!(ledger
            .record_receipt(&AchievementEvidenceReceipt {
                node_id: "minecraft.sight.exe_pin.t1".into(),
                workspace_id: "minecraft".into(),
                count_delta: 1,
                independent_witness: true,
                cleanup_verified: false,
                is_live_qualified: true,
            })
            .is_err());

        // Unlock `minecraft.sight.exe_pin.t1` live -> bridge still Locked until W101 side also unlocks!
        let t_mc = ledger
            .record_receipt(&AchievementEvidenceReceipt {
                node_id: "minecraft.sight.exe_pin.t1".into(),
                workspace_id: "minecraft".into(),
                count_delta: 1,
                independent_witness: true,
                cleanup_verified: true,
                is_live_qualified: true,
            })
            .expect("mc sight pin");
        assert_eq!(t_mc, UnlockTier::LiveUnlocked);
        assert_eq!(
            ledger
                .progress("bridge.sight.universal_window_preflight")
                .unwrap()
                .effective_tier(),
            UnlockTier::Locked
        );

        // Unlock `w101.sight.exe_pin.t1` OFFLINE -> bridge becomes `OfflineVerified` (NOT `LiveUnlocked`!).
        let t_w101_off = ledger
            .record_receipt(&AchievementEvidenceReceipt {
                node_id: "w101.sight.exe_pin.t1".into(),
                workspace_id: "w101".into(),
                count_delta: 1,
                independent_witness: true,
                cleanup_verified: false,
                is_live_qualified: false,
            })
            .expect("w101 sight pin offline");
        assert_eq!(t_w101_off, UnlockTier::OfflineVerified);
        assert_eq!(
            ledger
                .progress("bridge.sight.universal_window_preflight")
                .unwrap()
                .effective_tier(),
            UnlockTier::OfflineVerified
        );

        // Now unlock `w101.sight.exe_pin.t1` LIVE -> Cross-Game Bridge automatically promotes to `LiveUnlocked`!
        let t_w101_live = ledger
            .record_receipt(&AchievementEvidenceReceipt {
                node_id: "w101.sight.exe_pin.t1".into(),
                workspace_id: "w101".into(),
                count_delta: 1,
                independent_witness: true,
                cleanup_verified: true,
                is_live_qualified: true,
            })
            .expect("w101 sight pin live");
        assert_eq!(t_w101_live, UnlockTier::LiveUnlocked);
        assert_eq!(
            ledger
                .progress("bridge.sight.universal_window_preflight")
                .unwrap()
                .effective_tier(),
            UnlockTier::LiveUnlocked
        );
    }

    #[test]
    fn ingest_pack_qualification_json_withholds_hud_vitals_until_in_world_hud_confirmed() {
        let receipt = serde_json::json!({
            "slug": "minecraft",
            "live_observe": true,
            "ok": true,
            "steps": [
                {
                    "step": "preflight-window",
                    "ok": true,
                    "detail": {
                        "edge_guards": {
                            "uipi_blocked": false,
                            "hdr_display_active": true
                        },
                        "image_hash": "9138ed5c5a213c3de891f56693542c6de1f5258b04fac4889ac37233785a700e"
                    }
                },
                {
                    "step": "capture-frame-meta",
                    "ok": true,
                    "detail": {
                        "has_frame": true,
                        "width": 2562,
                        "height": 1390
                    }
                },
                {
                    "step": "evaluate-sensors",
                    "ok": true,
                    "measured_sensors": 2
                },
                {
                    "step": "cleanup-verify",
                    "ok": true,
                    "detail": {
                        "actuator_clean": true,
                        "lease_held": false,
                        "os_keys_clean": true
                    }
                }
            ]
        });

        let mut title_ledger = AchievementConstellationLedger::canonical().expect("canonical");
        let title_credited = title_ledger
            .ingest_pack_qualification_json(&receipt, false)
            .expect("title screen ingest");
        assert_eq!(title_credited.len(), 3);
        assert!(title_credited
            .iter()
            .all(|(id, tier)| *tier == UnlockTier::LiveUnlocked
                && id != "minecraft.sight.hud_vitals.t1"));
        assert_eq!(
            title_ledger
                .progress("minecraft.sight.hud_vitals.t1")
                .map(NodeProgress::effective_tier),
            Some(UnlockTier::Locked),
            "title-screen capture must NOT unlock in-world hud_vitals.t1"
        );

        let mut world_ledger = AchievementConstellationLedger::canonical().expect("canonical");
        let world_credited = world_ledger
            .ingest_pack_qualification_json(&receipt, true)
            .expect("in-world ingest");
        assert_eq!(world_credited.len(), 4);
        assert!(world_credited
            .iter()
            .any(|(id, tier)| id == "minecraft.sight.hud_vitals.t1"
                && *tier == UnlockTier::LiveUnlocked));
    }
}
