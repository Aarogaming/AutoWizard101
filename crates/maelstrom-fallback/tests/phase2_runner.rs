//! Phase 2 integration tests for maelstrom-fallback.

use maelstrom_core::{
    AutomationSchool, CardEnchantment, CardPayload, Deck, ExecutionMode, MacroCard,
};
use maelstrom_fallback::{DeckRunner, RunnerCommand, RunnerError};
use tokio::time::{timeout, Duration};
use uuid::Uuid;

#[tokio::test]
async fn test_oneshot_preemption_and_resume() {
    let card1 = MacroCard {
        id: Uuid::new_v4(),
        name: "First".into(),
        school: AutomationSchool::Combat,
        pip_cost: 1,
        description: "".into(),
        mode: ExecutionMode::SequentialStep,
        payload: CardPayload::InputSequence(vec![]),
        default_enchantment: CardEnchantment::default(),
    };
    let card2 = MacroCard {
        id: Uuid::new_v4(),
        name: "Oneshot".into(),
        school: AutomationSchool::Combat,
        pip_cost: 1,
        description: "".into(),
        mode: ExecutionMode::OneShot,
        payload: CardPayload::InputSequence(vec![]),
        default_enchantment: CardEnchantment::default(),
    };
    let deck = Deck {
        id: Uuid::new_v4(),
        name: "Test".into(),
        description: "".into(),
        cards: vec![card1, card2],
        loop_count: None,
    };
    let runner = DeckRunner::new();
    let _ = runner
        .command_sender()
        .send(RunnerCommand::TriggerOneShot)
        .await;
    timeout(Duration::from_secs(1), runner.run(&deck))
        .await
        .expect("Runner timed out")
        .unwrap();
}

#[test]
fn unresolved_subdeck_cannot_report_success() {
    let mut cards = Vec::new();
    for _ in 0..9 {
        cards.push(MacroCard {
            id: Uuid::new_v4(),
            name: "Sub".into(),
            school: AutomationSchool::Combat,
            pip_cost: 1,
            description: "".into(),
            mode: ExecutionMode::SequentialStep,
            payload: CardPayload::SubDeck {
                deck_id: Uuid::new_v4(),
            },
            default_enchantment: CardEnchantment::default(),
        });
    }
    let deck = Deck {
        id: Uuid::new_v4(),
        name: "Deep".into(),
        description: "".into(),
        cards,
        loop_count: None,
    };
    let err = DeckRunner::run_deck(&deck).unwrap_err();
    match err {
        RunnerError::ExecutionFailed(msg) => assert!(msg.contains("Unresolved SubDeck")),
        _ => panic!("Unexpected error type"),
    }
}

#[tokio::test]
async fn test_continuous_aura_interrupt() {
    let aura_card = MacroCard {
        id: Uuid::new_v4(),
        name: "Aura".into(),
        school: AutomationSchool::Combat,
        pip_cost: 1,
        description: "".into(),
        mode: ExecutionMode::ContinuousAura { interval_ms: 20 },
        payload: CardPayload::InputSequence(vec![]),
        default_enchantment: CardEnchantment::default(),
    };
    let seq_card = MacroCard {
        id: Uuid::new_v4(),
        name: "Seq".into(),
        school: AutomationSchool::Combat,
        pip_cost: 1,
        description: "".into(),
        mode: ExecutionMode::SequentialStep,
        payload: CardPayload::InputSequence(vec![]),
        default_enchantment: CardEnchantment::default(),
    };
    let deck = Deck {
        id: Uuid::new_v4(),
        name: "AuraDeck".into(),
        description: "".into(),
        cards: vec![aura_card, seq_card],
        loop_count: None,
    };
    let runner = DeckRunner::new();
    runner.run(&deck).await.unwrap();
}

#[test]
fn test_legacy_external_timeout_and_cleanup() {
    let card = MacroCard {
        id: Uuid::new_v4(),
        name: "Legacy".into(),
        school: AutomationSchool::Combat,
        pip_cost: 1,
        description: "".into(),
        mode: ExecutionMode::SequentialStep,
        payload: CardPayload::LegacyExternal {
            command: "cmd".into(),
            args: vec![
                "/C".into(),
                "timeout".into(),
                "/t".into(),
                "5".into(),
                "/nobreak".into(),
            ],
            timeout_ms: 100,
        },
        default_enchantment: CardEnchantment::default(),
    };
    let deck = Deck {
        id: Uuid::new_v4(),
        name: "LegacyDeck".into(),
        description: "".into(),
        cards: vec![card],
        loop_count: None,
    };
    let start = std::time::Instant::now();
    let err = DeckRunner::run_deck(&deck).unwrap_err();
    let elapsed = start.elapsed();
    assert!(elapsed.as_millis() < 500, "Should timeout quickly");
    match err {
        RunnerError::Timeout(_) => {}
        _ => panic!("Expected timeout error"),
    }
}

fn nested_fixture() -> (Deck, std::collections::HashMap<Uuid, Deck>) {
    let child_id = Uuid::new_v4();
    let call = MacroCard {
        id: Uuid::new_v4(),
        name: "delegate".into(),
        school: AutomationSchool::Combat,
        pip_cost: 0,
        description: String::new(),
        mode: ExecutionMode::SequentialStep,
        payload: CardPayload::SubDeck { deck_id: child_id },
        default_enchantment: CardEnchantment::default(),
    };
    let root = Deck {
        id: Uuid::new_v4(),
        name: "parent".into(),
        description: String::new(),
        cards: vec![call.clone()],
        loop_count: None,
    };
    let mut leaf = call;
    leaf.payload = CardPayload::InputSequence(vec![]);
    let child = Deck {
        id: child_id,
        cards: vec![leaf],
        ..root.clone()
    };
    let catalog = [(child_id, child)].into_iter().collect();
    (root, catalog)
}

#[test]
fn nested_call_propagates_leaf_outcome() {
    let (root, catalog) = nested_fixture();
    DeckRunner::run_with_catalog(&root, &catalog, 2).unwrap();
    assert!(DeckRunner::run_with_catalog(&root, &catalog, 1).is_err());
}

#[test]
fn repeated_child_calls_require_distinct_receipts() {
    use maelstrom_fallback::deck_rehearsal::DeckRehearsal;
    let (mut root, catalog) = nested_fixture();
    root.cards.push(root.cards[0].clone());
    let mut replay = DeckRehearsal::new(&root, &catalog, 4);
    let first = replay.next_leaf().unwrap().unwrap();
    assert_eq!(
        replay.next_leaf().unwrap().unwrap().receipt_id,
        first.receipt_id
    );
    replay.settle(first.receipt_id, Ok(())).unwrap();
    let second = replay.next_leaf().unwrap().unwrap();
    assert_eq!(second.card.id, first.card.id);
    assert_ne!(second.receipt_id, first.receipt_id);
    assert!(replay.settle(first.receipt_id, Ok(())).is_err());
    assert_eq!(
        replay.next_leaf().unwrap().unwrap().receipt_id,
        second.receipt_id
    );
    replay.settle(second.receipt_id, Ok(())).unwrap();
    assert!(replay.next_leaf().unwrap().is_none());
}

#[test]
fn child_cancellation_survives_parent_skip_policy() {
    use maelstrom_fallback::deck_rehearsal::DeckRehearsal;
    let (mut root, catalog) = nested_fixture();
    root.cards[0].default_enchantment.on_fail = maelstrom_core::FailPolicy::SkipCard;
    let mut replay = DeckRehearsal::new(&root, &catalog, 2);
    let receipt = replay.next_leaf().unwrap().unwrap().receipt_id;
    assert!(matches!(
        replay.settle(receipt, Err(RunnerError::Cancelled)),
        Err(RunnerError::Cancelled)
    ));
    assert!(matches!(replay.next_leaf(), Err(RunnerError::Cancelled)));
}

#[test]
fn grandparent_resumes_after_a_failed_nested_operation() {
    use maelstrom_fallback::deck_rehearsal::DeckRehearsal;
    let (mut parent, mut catalog) = nested_fixture();
    let child = catalog.values().next().unwrap();
    let mut next = child.cards[0].clone();
    next.id = Uuid::new_v4();
    let mut call_parent = parent.cards[0].clone();
    call_parent.payload = CardPayload::SubDeck { deck_id: parent.id };
    call_parent.default_enchantment.on_fail = maelstrom_core::FailPolicy::SkipCard;
    parent.cards[0].default_enchantment.on_fail = maelstrom_core::FailPolicy::AbortDeck;
    let child_id = child.id;
    catalog.get_mut(&child_id).unwrap().cards[0]
        .default_enchantment
        .on_fail = maelstrom_core::FailPolicy::AbortDeck;
    let root = Deck {
        id: Uuid::new_v4(),
        cards: vec![call_parent, next.clone()],
        ..parent.clone()
    };
    let parent_id = parent.id;
    catalog.insert(parent_id, parent);
    let mut replay = DeckRehearsal::new(&root, &catalog, 4);
    let first = replay.next_leaf().unwrap().unwrap();
    assert_eq!(
        replay.call_path().collect::<Vec<_>>(),
        [root.id, parent_id, child_id]
    );
    replay
        .settle(first.receipt_id, Err(RunnerError::Timeout(50)))
        .unwrap();
    let resumed = replay.next_leaf().unwrap().unwrap();
    assert_eq!(resumed.card.id, next.id);
    assert_eq!(replay.call_path().collect::<Vec<_>>(), [root.id]);
    replay.settle(resumed.receipt_id, Ok(())).unwrap();
    assert!(replay.next_leaf().unwrap().is_none());
}

#[test]
fn indirect_recursive_call_stops_before_a_leaf_can_run() {
    use maelstrom_fallback::deck_rehearsal::DeckRehearsal;
    let (root, mut catalog) = nested_fixture();
    catalog.values_mut().next().unwrap().cards[0].payload =
        CardPayload::SubDeck { deck_id: root.id };
    catalog.insert(root.id, root.clone());
    let mut replay = DeckRehearsal::new(&root, &catalog, 10);
    for _ in 0..2 {
        assert!(
            matches!(replay.next_leaf(), Err(RunnerError::ExecutionFailed(message)) if message.contains("cycle"))
        );
    }
}

#[test]
fn depth_limit_counts_active_calls_and_allows_many_siblings() {
    let (mut root, mut catalog) = nested_fixture();
    let call = root.cards[0].clone();
    root.cards = vec![call.clone(); 12];
    DeckRunner::run_with_catalog(&root, &catalog, 24).unwrap();

    root.cards = vec![call.clone()];
    for _ in 1..8 {
        let parent_id = root.id;
        let mut outer = root.clone();
        outer.id = Uuid::new_v4();
        outer.cards[0].payload = CardPayload::SubDeck { deck_id: parent_id };
        catalog.insert(parent_id, root);
        root = outer;
    }
    DeckRunner::run_with_catalog(&root, &catalog, 9).unwrap();

    let mut outer = root.clone();
    outer.id = Uuid::new_v4();
    outer.cards[0].payload = CardPayload::SubDeck { deck_id: root.id };
    catalog.insert(root.id, root);
    assert!(matches!(
        DeckRunner::run_with_catalog(&outer, &catalog, 10),
        Err(RunnerError::ExecutionFailed(message)) if message.contains("depth exceeded")
    ));
}

#[test]
fn a_failing_child_that_jumps_to_itself_exhausts_the_shared_budget() {
    use maelstrom_fallback::deck_rehearsal::DeckRehearsal;
    let (root, mut catalog) = nested_fixture();
    catalog.values_mut().next().unwrap().cards[0]
        .default_enchantment
        .on_fail = maelstrom_core::FailPolicy::JumpToRelative(0);
    let mut replay = DeckRehearsal::new(&root, &catalog, 4);
    let mut receipts = std::collections::HashSet::new();
    for _ in 0..3 {
        let invocation = replay.next_leaf().unwrap().unwrap();
        assert!(receipts.insert(invocation.receipt_id));
        replay
            .settle(invocation.receipt_id, Err(RunnerError::Timeout(25)))
            .unwrap();
    }
    assert!(
        matches!(replay.next_leaf(), Err(RunnerError::ExecutionFailed(message)) if message.contains("step budget"))
    );
}

#[test]
fn adapter_leaf_executor_preserves_binary_and_text_outputs() {
    let (root, catalog) = nested_fixture();
    let expected_leaf = catalog.values().next().unwrap().cards[0].id;
    for content in [b"edited draft".as_slice(), &[0, 128, 255, 127]] {
        let mut output = Vec::new();
        let mut receipts = Vec::new();
        DeckRunner::run_with_executor(&root, &catalog, 2, |leaf| {
            assert_eq!(leaf.card.id, expected_leaf);
            output.extend_from_slice(content);
            receipts.push(leaf.receipt_id);
            Ok(())
        })
        .unwrap();
        assert_eq!(output, content);
        assert_eq!(receipts.len(), 1);
    }
}

#[tokio::test]
async fn host_acknowledgment_leaves_leaf_pending() {
    use maelstrom_fallback::deck_rehearsal::DeckRehearsal;
    use maelstrom_fallback::maelstrom_bridge::{
        read_framed_message, submit_offline_leaf, write_framed_message,
    };
    let (root, catalog) = nested_fixture();
    let mut replay = DeckRehearsal::new(&root, &catalog, 2);
    let leaf = replay.next_leaf().unwrap().unwrap();
    let (mut client, mut host) = tokio::io::duplex(4096);
    let receive = async {
        let bytes = read_framed_message(&mut host).await.unwrap();
        let request: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(request["command"], "step-card");
        assert_eq!(request["requestId"], leaf.receipt_id.simple().to_string());
        assert_eq!(
            request["arguments"]["cardId"],
            leaf.card.id.simple().to_string()
        );
        assert_eq!(request["arguments"]["revision"], 7);
        write_framed_message(&mut host, br#"{"schemaVersion":1,"ok":true,"result":{}}"#)
            .await
            .unwrap();
    };
    let (reply, ()) = tokio::join!(submit_offline_leaf(&mut client, leaf, 7), receive);
    assert!(reply.unwrap().ok);
    assert_eq!(
        replay.next_leaf().unwrap().unwrap().receipt_id,
        leaf.receipt_id
    );
}

#[test]
fn only_matching_terminal_file_receipt_returns_to_parent() {
    use maelstrom_fallback::deck_rehearsal::DeckRehearsal;
    use serde_json::json;
    let (root, catalog) = nested_fixture();
    let mut replay = DeckRehearsal::new(&root, &catalog, 2);
    let leaf = replay.next_leaf().unwrap().unwrap();
    let op = Uuid::new_v4().simple().to_string();
    let admission = json!({"schemaVersion":1,"operationId":op,"runRequestId":leaf.receipt_id.simple().to_string(),
        "card":{"Id":leaf.card.id.simple().to_string(),"RoutineId":"desktop.write"}});
    let mut receipt = json!({"SchemaVersion":1,"State":"Running","Request":{"Id":op,"WritesGame":false,"Operation":"desktop.write"}});
    assert!(!replay
        .settle_file_host_receipt(&admission, &receipt)
        .unwrap());
    // Recovery can report uncertain publication even if the output file exists.
    // Preserve this invocation until the host can establish its terminal outcome.
    for state in ["Interrupted", "Unknown", "CleanupFailed"] {
        receipt["State"] = json!(state);
        assert!(!replay
            .settle_file_host_receipt(&admission, &receipt)
            .unwrap());
        assert_eq!(
            replay.next_leaf().unwrap().unwrap().receipt_id,
            leaf.receipt_id
        );
    }
    receipt["State"] = json!("Completed");
    let mut other = admission.clone();
    other["runRequestId"] = json!(Uuid::new_v4().simple().to_string());
    assert!(!replay.settle_file_host_receipt(&other, &receipt).unwrap());
    assert!(replay
        .settle_file_host_receipt(&admission, &receipt)
        .unwrap());
    assert!(!replay
        .settle_file_host_receipt(&admission, &receipt)
        .unwrap());
    assert!(replay.next_leaf().unwrap().is_none());
}

/// Qualification against a disposable, separately started offline file host.
#[cfg(windows)]
#[tokio::test]
#[ignore = "requires an isolated offline file host"]
async fn file_host_settles_real_nested_leaf() {
    use maelstrom_fallback::deck_rehearsal::DeckRehearsal;
    use maelstrom_fallback::maelstrom_bridge::{
        call_stream, compute_pipe_name, connect_pipe, submit_offline_leaf,
    };
    use std::sync::{atomic::AtomicBool, Arc};
    let dir = std::path::PathBuf::from(std::env::var_os("MAELSTROM_TEST_FILE_ROOT").unwrap());
    assert!(dir.join("offline-test-marker").is_file());
    let phase = std::env::var("MAELSTROM_TEST_RESTART_PHASE").unwrap_or_default();
    if phase != "recover" {
        let name = compute_pipe_name(&dir).unwrap();
        let connect = || connect_pipe(&name, Arc::new(AtomicBool::new(false)));
        let state = call_stream(&mut connect().await.unwrap(), "state", None, None)
            .await
            .unwrap()
            .result
            .unwrap();
        let state = &state["state"];
        let id = Uuid::parse_str(state["deck"]["cards"][0]["id"].as_str().unwrap()).unwrap();
        let (root, mut catalog) = nested_fixture();
        catalog.values_mut().next().unwrap().cards[0].id = id;
        let mut replay = DeckRehearsal::new(&root, &catalog, 2);
        let leaf = replay.next_leaf().unwrap().unwrap();
        if phase == "submit" {
            let mut file = std::fs::File::create_new(dir.join("pending.json")).unwrap();
            serde_json::to_writer(&mut file, &(&root, &catalog, replay.checkpoint().unwrap()))
                .unwrap();
            file.sync_all().unwrap();
        }
        for _ in 0..2 {
            submit_offline_leaf(
                &mut connect().await.unwrap(),
                leaf,
                state["revision"].as_i64().unwrap(),
            )
            .await
            .unwrap();
        }
        if phase == "submit" {
            return;
        }
        return verify_terminal(&dir, &mut replay).await;
    }
    let (root, catalog, checkpoint) =
        serde_json::from_reader(std::fs::File::open(dir.join("pending.json")).unwrap()).unwrap();
    let mut replay = DeckRehearsal::restore_pending(&root, &catalog, checkpoint).unwrap();
    verify_terminal(&dir, &mut replay).await;
}

#[cfg(windows)]
async fn verify_terminal(
    dir: &std::path::Path,
    replay: &mut maelstrom_fallback::deck_rehearsal::DeckRehearsal<'_>,
) {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            for operation in std::fs::read_dir(dir.join("operations")).unwrap().flatten() {
                let json = |file: &str| {
                    std::fs::read(operation.path().join(file))
                        .ok()
                        .and_then(|v| serde_json::from_slice(&v).ok())
                };
                if let (Some(a), Some(r)) = (json("job-card.json"), json("receipt.json")) {
                    if replay.settle_file_host_receipt(&a, &r).unwrap() {
                        return;
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    })
    .await
    .unwrap();
    assert!(replay.next_leaf().unwrap().is_none());
    assert_eq!(
        std::fs::read_dir(dir.join("operations"))
            .unwrap()
            .flatten()
            .filter(|e| e.path().join("receipt.json").is_file())
            .count(),
        1
    );
}

#[test]
fn restoring_pending_child_preserves_invocation_and_budget() {
    use maelstrom_fallback::deck_rehearsal::DeckRehearsal;
    let (root, catalog) = nested_fixture();
    let mut replay = DeckRehearsal::new(&root, &catalog, 2);
    let id = replay.next_leaf().unwrap().unwrap().receipt_id;
    let bytes = serde_json::to_vec(&replay.checkpoint().unwrap()).unwrap();
    drop(replay);
    let load = || serde_json::from_slice(&bytes).unwrap();
    let mut changed = catalog.clone();
    changed.values_mut().next().unwrap().cards[0].name.push('!');
    assert!(DeckRehearsal::restore_pending(&root, &changed, load()).is_err());
    let mut restored = DeckRehearsal::restore_pending(&root, &catalog, load()).unwrap();
    assert_eq!(restored.next_leaf().unwrap().unwrap().receipt_id, id);
    restored.settle(id, Ok(())).unwrap();
    assert!(restored.next_leaf().unwrap().is_none());
}

#[test]
fn restart_cannot_replenish_the_parent_step_budget() {
    use maelstrom_fallback::deck_rehearsal::DeckRehearsal;
    let (mut root, catalog) = nested_fixture();
    root.cards.push(root.cards[0].clone());
    let mut caller = DeckRehearsal::new(&root, &catalog, 2);
    let invocation = caller.next_leaf().unwrap().unwrap().receipt_id;
    let checkpoint = caller.checkpoint().unwrap();
    drop(caller);
    let mut restored = DeckRehearsal::restore_pending(&root, &catalog, checkpoint).unwrap();
    restored.settle(invocation, Ok(())).unwrap();
    assert!(
        matches!(restored.next_leaf(), Err(RunnerError::ExecutionFailed(reason)) if reason.contains("step budget"))
    );
}

#[test]
fn restore_rejects_unknown_checkpoint_version_or_missing_invocation() {
    use maelstrom_fallback::deck_rehearsal::DeckRehearsal;
    use serde_json::json;
    let (root, catalog) = nested_fixture();
    let mut caller = DeckRehearsal::new(&root, &catalog, 2);
    caller.next_leaf().unwrap().unwrap();
    let saved = serde_json::to_value(caller.checkpoint().unwrap()).unwrap();
    for (field, invalid) in [
        ("version", json!(2)),
        ("invocation", json!(Uuid::nil())),
        ("card_id", json!(Uuid::new_v4())),
        ("frames", json!([])),
    ] {
        let mut altered = saved.clone();
        altered[field] = invalid;
        let checkpoint = serde_json::from_value(altered).unwrap();
        assert!(
            DeckRehearsal::restore_pending(&root, &catalog, checkpoint).is_err(),
            "{field}"
        );
    }
}
