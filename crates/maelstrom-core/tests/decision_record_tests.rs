use maelstrom_core::decision_record::{
    CandidateActionFeatures, DecisionOutcomeRecord, DecisionRecord, EvidenceChain, FeatureValue,
    OutcomeLabel,
};
use maelstrom_core::knowledge_index::{
    KnowledgeEntityRecord, KnowledgeRelationshipRecord, KnowledgeRevisionIndex,
};
use std::collections::BTreeMap;

fn make_candidate(
    id: &str,
    eligible: bool,
    damage: FeatureValue,
    survival_count: FeatureValue,
) -> CandidateActionFeatures {
    let mut features = BTreeMap::new();
    features.insert("immediate_damage".into(), damage);
    features.insert("survival_scenarios".into(), survival_count);
    CandidateActionFeatures {
        action_id: id.into(),
        target_id: Some("enemy-0".into()),
        eligible,
        ineligibility_reason: if eligible {
            None
        } else {
            Some("insufficient-resource".into())
        },
        features,
        predicted_score: 0.0,
    }
}

#[test]
fn test_decision_record_eligibility_separation_unknowns_and_counterfactual_replay() {
    let mut damage_weights = BTreeMap::new();
    damage_weights.insert("immediate_damage".into(), 1.0);
    damage_weights.insert("survival_scenarios".into(), 0.0);

    let candidates = vec![
        make_candidate(
            "action.fire_dragon",
            true,
            FeatureValue::Known(540.0),
            FeatureValue::Known(19.0),
        ),
        make_candidate(
            "action.power_link",
            true,
            FeatureValue::Known(200.0),
            FeatureValue::Known(21.0),
        ),
        // Ineligible high-damage action must NEVER be chosen regardless of weights
        make_candidate(
            "action.locked_nuke",
            false,
            FeatureValue::Known(9999.0),
            FeatureValue::Known(21.0),
        ),
        make_candidate(
            "action.unknown_probe",
            true,
            FeatureValue::Unknown,
            FeatureValue::Known(15.0),
        ),
    ];

    let initial_rank = DecisionRecord::rank_eligible_candidates(&candidates, &damage_weights);
    assert_eq!(initial_rank.len(), 3); // locked_nuke filtered out!
    assert_eq!(initial_rank[0].0, "action.fire_dragon");

    let record = DecisionRecord {
        schema_version: DecisionRecord::SCHEMA_VERSION,
        decision_id: "dec-twoface-850hp-01".into(),
        game_id: "w101".into(),
        snapshot_revision: 42,
        pack_revision: "w101-pack-r12".into(),
        candidates,
        weights: damage_weights,
        recommended_action_id: Some("action.fire_dragon".into()),
        actual_action_id: Some("action.power_link".into()),
        was_user_override: true,
        outcome: Some(DecisionOutcomeRecord {
            action_id: "action.power_link".into(),
            label: OutcomeLabel::ObservedVerified,
            succeeded: Some(true),
            summary: "Survived first-action hit and healed".into(),
        }),
        evidence_chain: Some(EvidenceChain {
            observation_id: "obs-42".into(),
            fact_revision: 42,
            proposal_id: "prop-42".into(),
            receipt_id: "rcpt-42".into(),
            outcome_id: Some("out-42".into()),
            trace_id: Some("0123456789abcdef0123456789abcdef".into()),
        }),
    };

    // Counterfactual replay with survival-weighted policy flips choice to Power Link
    let mut survival_weights = BTreeMap::new();
    survival_weights.insert("immediate_damage".into(), 1.0);
    survival_weights.insert("survival_scenarios".into(), 250.0);

    let diff = record.replay_with_weights(&survival_weights);
    assert!(diff.changed);
    assert_eq!(
        diff.original_recommendation.as_deref(),
        Some("action.fire_dragon")
    );
    assert_eq!(
        diff.replayed_recommendation.as_deref(),
        Some("action.power_link")
    );
    assert_eq!(diff.unknown_feature_count, 0);

    // JSON round-trip preserves override, verified outcome label, and optional EvidenceChain
    let json = serde_json::to_string(&record).expect("serialize");
    let decoded: DecisionRecord = serde_json::from_str(&json).expect("deserialize");
    assert!(decoded.was_user_override);
    assert_eq!(
        decoded.outcome.unwrap().label,
        OutcomeLabel::ObservedVerified
    );
    assert!(decoded
        .evidence_chain
        .as_ref()
        .is_some_and(EvidenceChain::is_complete));

    // Legacy payloads omitting `evidence_chain` remain valid under deny_unknown_fields.
    let mut legacy_val: serde_json::Value = serde_json::from_str(&json).expect("value");
    legacy_val.as_object_mut().unwrap().remove("evidence_chain");
    let legacy_decoded: DecisionRecord =
        serde_json::from_value(legacy_val).expect("legacy deserialize");
    assert!(legacy_decoded.evidence_chain.is_none());
}

#[test]
fn test_twoface_tuning_replayed_against_untouched_night_orb_holdout_and_indexed_knowledge() {
    // 1. Versioned KnowledgeRevisionIndex borrowed without per-tick JSON parsing
    let mut fire_dragon_attrs = BTreeMap::new();
    fire_dragon_attrs.insert("pip_cost".into(), "7".into());
    fire_dragon_attrs.insert("delayed_dot".into(), "true".into());
    let mut power_link_attrs = BTreeMap::new();
    power_link_attrs.insert("pip_cost".into(), "4".into());
    power_link_attrs.insert("delayed_heal".into(), "true".into());

    let index = KnowledgeRevisionIndex::build(
        "w101",
        "w101-db-rev-20261128",
        vec![
            KnowledgeEntityRecord {
                entity_id: "maelstrom.entity.spell.fire_dragon".into(),
                domain_id: "combat".into(),
                kind: "spell".into(),
                display_name: "Fire Dragon".into(),
                attributes: fire_dragon_attrs,
            },
            KnowledgeEntityRecord {
                entity_id: "maelstrom.entity.spell.power_link".into(),
                domain_id: "combat".into(),
                kind: "spell".into(),
                display_name: "Power Link".into(),
                attributes: power_link_attrs,
            },
        ],
        vec![KnowledgeRelationshipRecord {
            relationship_id: "maelstrom.relationship.twoface.boss".into(),
            subject_entity_id: "maelstrom.entity.spell.power_link".into(),
            relation_type: "uses".into(),
            object_entity_id: "maelstrom.entity.spell.fire_dragon".into(),
        }],
    );

    assert_eq!(
        index
            .borrow_by_name("power link")
            .unwrap()
            .attributes
            .get("delayed_heal")
            .map(String::as_str),
        Some("true")
    );
    assert_eq!(
        index
            .borrow_outgoing("maelstrom.entity.spell.power_link")
            .len(),
        1
    );

    // 2. Tune candidate weights on Twoface (850 HP flips to Power Link, 5034 HP keeps Fire Dragon)
    let mut baseline_weights = BTreeMap::new();
    baseline_weights.insert("immediate_damage".into(), 1.0);
    baseline_weights.insert("survival_scenarios".into(), 0.0);

    let mut survival_weights = BTreeMap::new();
    survival_weights.insert("immediate_damage".into(), 1.0);
    survival_weights.insert("survival_scenarios".into(), 250.0);

    let twoface_850 = DecisionRecord {
        schema_version: DecisionRecord::SCHEMA_VERSION,
        decision_id: "twoface-850hp".into(),
        game_id: "w101".into(),
        snapshot_revision: 100,
        pack_revision: index.pack_revision.clone(),
        candidates: vec![
            make_candidate(
                "action.fire_dragon",
                true,
                FeatureValue::Known(540.0),
                FeatureValue::Known(19.0),
            ),
            make_candidate(
                "action.power_link",
                true,
                FeatureValue::Known(200.0),
                FeatureValue::Known(21.0),
            ),
        ],
        weights: baseline_weights.clone(),
        recommended_action_id: Some("action.fire_dragon".into()),
        actual_action_id: Some("action.power_link".into()),
        was_user_override: true,
        outcome: Some(DecisionOutcomeRecord {
            action_id: "action.power_link".into(),
            label: OutcomeLabel::ObservedVerified,
            succeeded: Some(true),
            summary: "Twoface 850HP survival".into(),
        }),
        evidence_chain: None,
    };
    assert!(twoface_850.replay_with_weights(&survival_weights).changed);

    // 3. Evaluate the exact same candidate weights on untouched Night Orb holdout decisions
    let night_orb_holdout = vec![
        // High HP safe lethal -> stays Fire Dragon
        DecisionRecord {
            schema_version: DecisionRecord::SCHEMA_VERSION,
            decision_id: "night-orb-holdout-01".into(),
            game_id: "w101".into(),
            snapshot_revision: 201,
            pack_revision: index.pack_revision.clone(),
            candidates: vec![
                make_candidate(
                    "action.fire_dragon",
                    true,
                    FeatureValue::Known(700.0),
                    FeatureValue::Known(20.0),
                ),
                make_candidate(
                    "action.power_link",
                    true,
                    FeatureValue::Known(180.0),
                    FeatureValue::Known(20.0),
                ),
            ],
            weights: baseline_weights.clone(),
            recommended_action_id: Some("action.fire_dragon".into()),
            actual_action_id: Some("action.fire_dragon".into()),
            was_user_override: false,
            outcome: Some(DecisionOutcomeRecord {
                action_id: "action.fire_dragon".into(),
                label: OutcomeLabel::Predicted,
                succeeded: None,
                summary: "Untouched holdout".into(),
            }),
            evidence_chain: None,
        },
        // Pressured HP -> flips cleanly to survival-preserving heal
        DecisionRecord {
            schema_version: DecisionRecord::SCHEMA_VERSION,
            decision_id: "night-orb-holdout-02".into(),
            game_id: "w101".into(),
            snapshot_revision: 202,
            pack_revision: index.pack_revision.clone(),
            candidates: vec![
                make_candidate(
                    "action.fire_dragon",
                    true,
                    FeatureValue::Known(540.0),
                    FeatureValue::Known(14.0),
                ),
                make_candidate(
                    "action.power_link",
                    true,
                    FeatureValue::Known(180.0),
                    FeatureValue::Known(21.0),
                ),
            ],
            weights: baseline_weights,
            recommended_action_id: Some("action.fire_dragon".into()),
            actual_action_id: None,
            was_user_override: false,
            outcome: None,
            evidence_chain: None,
        },
    ];

    let diffs: Vec<_> = night_orb_holdout
        .iter()
        .map(|rec| rec.replay_with_weights(&survival_weights))
        .collect();
    assert!(!diffs[0].changed);
    assert_eq!(
        diffs[0].replayed_recommendation.as_deref(),
        Some("action.fire_dragon")
    );
    assert!(diffs[1].changed);
    assert_eq!(
        diffs[1].replayed_recommendation.as_deref(),
        Some("action.power_link")
    );
}
