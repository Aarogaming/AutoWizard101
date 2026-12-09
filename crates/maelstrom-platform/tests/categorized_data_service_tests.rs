#[cfg(feature = "w101-builtin")]
use std::io::{BufRead, BufReader, Write};
#[cfg(feature = "w101-builtin")]
use std::net::TcpStream;
#[cfg(feature = "w101-builtin")]
use std::sync::{Arc, Mutex};

#[cfg(feature = "w101-builtin")]
use maelstrom_core::data_service::CategorizedDataSnapshot;
use maelstrom_core::data_service::{DataTopic, DataTopicMask};
#[cfg(feature = "w101-builtin")]
use maelstrom_platform::data_server::LoopbackBroadcastServer;
use maelstrom_platform::data_server::MaelstromDataServer;

#[test]
fn test_virtual_gamepad_and_local_inference_capabilities_are_registered_and_subscribable() {
    use maelstrom_core::data_service::DataTopic;
    let mut srv = MaelstromDataServer::new("build-test");

    let gamepad_cap = maelstrom_platform::virtual_gamepad::REGISTRY.provides[0].capability;
    let inference_cap =
        maelstrom_platform::local_inference_transport::REGISTRY.provides[0].capability;

    assert!(srv.categorized.modules().resolve(gamepad_cap).is_some());
    assert!(srv.categorized.modules().resolve(inference_cap).is_some());
    let actions = srv.categorized.actions();
    assert!(actions
        .registered_capabilities
        .iter()
        .any(|c| c == gamepad_cap));
    assert!(actions
        .registered_capabilities
        .iter()
        .any(|c| c == inference_cap));

    // Publishing the Actions domain notifies topic subscribers with the registered capability list.
    let rx = srv.subscribe_topics(DataTopicMask::from_topic(DataTopic::Actions));
    let _initial = rx.try_recv().expect("initial Actions snapshot");
    let mut next = srv.categorized.actions().clone();
    next.last_receipt_action = Some("virtual-gamepad-test".to_string());
    let encoded = serde_json::to_string(&next).expect("encode Actions domain");
    let (revision, notified) = srv
        .publish_domain_json_with_delivery(DataTopic::Actions as u32, &encoded)
        .expect("publish Actions domain");
    assert!(revision > 0);
    assert!(notified > 0);
    let pushed = rx.try_recv().expect("Actions notification after publish");
    assert!(pushed.actions.is_some());
    assert!(pushed
        .actions
        .as_ref()
        .is_some_and(|a| a.registered_capabilities.iter().any(|c| c == gamepad_cap)));
}

#[cfg(feature = "w101-builtin")]
#[test]
fn test_w101_default_preseeds_knowledge_and_governance() {
    let srv = MaelstromDataServer::new_w101_default("build-test");
    let knowledge = srv.categorized.knowledge();
    assert_eq!(knowledge.game_id, "wizard101");
    assert_eq!(knowledge.pack_version, 1);
    assert!(knowledge.anchor_count > 0);
    assert!(knowledge
        .world_topology_json
        .as_deref()
        .is_some_and(|s| s.contains("WALLARU_HOPE_SPRINGS")));
    assert!(knowledge
        .combat_knowledge_json
        .as_deref()
        .is_some_and(|s| s.contains("Count Croakula")));

    let gov = srv.categorized.governance();
    assert!(gov.allow_backend_memory_reads);
    assert!(gov.allow_backend_hooks);
    assert!(!gov.snack_feeding_authorized);
}

#[cfg(feature = "w101-builtin")]
#[test]
fn test_topic_filtered_subscribe_and_publish_domain_json() {
    let mut srv = MaelstromDataServer::new_w101_default("build-test");
    let intent_mask = DataTopicMask::from_topic(DataTopic::Intent);
    let rx = srv.subscribe_topics(intent_mask);

    let initial = rx.try_recv().expect("initial filtered snapshot");
    assert_eq!(initial.topic_mask, DataTopic::Intent as u32);
    assert!(initial.intent.is_some());
    assert!(initial.context.is_none());
    assert!(initial.knowledge.is_none());
    assert!(initial.resources.is_none());
    assert!(initial.actions.is_none());
    assert!(initial.governance.is_none());
    let initial_seq = initial.sequence;
    let initial_rev = initial.intent.as_ref().unwrap().revision;

    // Unsubscribed domains (Resources = 8, Governance = 32) must not notify Intent subscriber.
    let res_rev = srv
        .publish_domain_json(
            DataTopic::Resources as u32,
            r#"{"potions":3,"gold_current":12345}"#,
        )
        .expect("publish resources");
    assert_eq!(res_rev, 1);
    assert!(rx.try_recv().is_err());

    let gov_rev = srv
        .publish_domain_json(
            DataTopic::Governance as u32,
            r#"{"snack_feeding_authorized":true,"allow_backend_memory_reads":true}"#,
        )
        .expect("publish governance");
    assert_eq!(gov_rev, 2);
    assert!(rx.try_recv().is_err());

    // Subscribed domain (Intent = 4) must deliver update with incremented revision & sequence.
    let intent_rev = srv
        .publish_domain_json(
            DataTopic::Intent as u32,
            r#"{"active_quest_objective":"Talk to Ambrose","active_quest_zone":"COMMONS"}"#,
        )
        .expect("publish intent");
    assert_eq!(intent_rev, initial_rev + 1);

    let updated = rx.try_recv().expect("intent update delivered");
    assert!(updated.sequence > initial_seq);
    assert!(updated.resources.is_none());
    assert!(updated.governance.is_none());
    let intent = updated.intent.expect("intent present");
    assert_eq!(intent.revision, intent_rev);
    assert_eq!(
        intent.active_quest_objective.as_deref(),
        Some("Talk to Ambrose")
    );
    assert_eq!(intent.active_quest_zone.as_deref(), Some("COMMONS"));
}

#[cfg(feature = "w101-builtin")]
#[test]
fn test_loopback_server_serves_domains_and_masked_domains() {
    let srv = Arc::new(Mutex::new(MaelstromDataServer::new_w101_default("hash-ok")));
    {
        let mut guard = srv.lock().unwrap();
        guard
            .publish_domain_json(
                DataTopic::Intent as u32,
                r#"{"active_milestone":"Arc1Quest"}"#,
            )
            .unwrap();
    }

    let listener = LoopbackBroadcastServer::bind(Arc::clone(&srv), "127.0.0.1:0").unwrap();
    let addr = listener.local_addr();

    // "domains" returns all 6 domains
    let mut stream_all = TcpStream::connect(addr).unwrap();
    writeln!(stream_all, "domains").unwrap();
    let mut line_all = String::new();
    BufReader::new(stream_all).read_line(&mut line_all).unwrap();
    let snap_all: CategorizedDataSnapshot = serde_json::from_str(line_all.trim()).unwrap();
    assert_eq!(snap_all.topic_mask, DataTopicMask::ALL.0);
    assert!(snap_all.context.is_some());
    assert!(snap_all.knowledge.is_some());
    assert!(snap_all.intent.is_some());
    assert!(snap_all.resources.is_some());
    assert!(snap_all.actions.is_some());
    assert!(snap_all.governance.is_some());

    // "domains:4" returns only Intent
    let mut stream_intent = TcpStream::connect(addr).unwrap();
    writeln!(stream_intent, "domains:4").unwrap();
    let mut line_intent = String::new();
    BufReader::new(stream_intent)
        .read_line(&mut line_intent)
        .unwrap();
    let snap_intent: CategorizedDataSnapshot = serde_json::from_str(line_intent.trim()).unwrap();
    assert_eq!(snap_intent.topic_mask, DataTopic::Intent as u32);
    assert!(snap_intent.context.is_none());
    assert!(snap_intent.knowledge.is_none());
    assert_eq!(
        snap_intent
            .intent
            .as_ref()
            .and_then(|i| i.active_milestone.as_deref()),
        Some("Arc1Quest")
    );
    assert!(snap_intent.resources.is_none());
    assert!(snap_intent.actions.is_none());
    assert!(snap_intent.governance.is_none());
}

#[test]
fn test_game_neutral_data_server_publishes_and_subscribes() {
    let mut srv = MaelstromDataServer::new("build-neutral");
    let intent_mask = DataTopicMask::from_topic(DataTopic::Intent);
    let rx = srv.subscribe_topics(intent_mask);
    let initial = rx.try_recv().expect("initial snapshot");
    assert_eq!(initial.topic_mask, intent_mask.0);

    let rev = srv
        .publish_domain_json(
            DataTopic::Intent as u32,
            r#"{"active_milestone":"NeutralBuildSpec"}"#,
        )
        .expect("publish intent");
    assert_eq!(rev, 1);
    let updated = rx.try_recv().expect("updated snapshot");
    assert_eq!(
        updated
            .intent
            .as_ref()
            .and_then(|i| i.active_milestone.as_deref()),
        Some("NeutralBuildSpec")
    );
}
