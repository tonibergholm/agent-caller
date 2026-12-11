use std::{sync::Arc, time::Duration};

use acd_core::testing::*;
use acd_core::*;
use acd_protocol::*;

fn answer(id: &str, request_id: &str) -> ClientMessage {
    ClientMessage::RequestAnswer {
        id: id.into(),
        request_id: request_id.into(),
        revision: Some(1),
        option_id: Some("allow".into()),
        text: None,
    }
}

fn open_request(core: &Core) -> String {
    core.observe(Observation::AgentUpsert(agent_obs("a1")));
    core.observe(Observation::RequestSeen(permission_obs("a1", "k1")));
    let (initial, _) = core.attach(None);
    let ServerMessage::Snapshot { agents, .. } = &initial[0] else {
        panic!("expected snapshot")
    };
    agents[0].pending.as_ref().unwrap().id.clone()
}

#[tokio::test]
async fn answer_is_delivered_then_resolved_by_source_evidence() {
    let fake = FakeAdapter::new();
    let core = Core::new(test_machine(), vec![fake.clone()]);
    let rid = open_request(&core);
    let res = core.handle("cl", answer("c1", &rid)).await;
    assert_eq!(res, CommandResult::delivered("c1"));
    assert_eq!(
        fake.delivered(),
        vec![(rid.clone(), Answer::Option("allow".into()))]
    );
    let (_, mut rx) = core.attach(None);
    core.observe(Observation::RequestEnded {
        agent_id: "a1".into(),
        key: CorrelationKey("k1".into()),
        by: ResolvedBy::Inbox,
    });
    loop {
        if let ServerMessage::RequestResolved { by, option_id, answer_id, .. } = rx.recv().await.unwrap() {
            assert_eq!(
                (by, option_id.as_deref(), answer_id.as_deref()),
                (ResolvedBy::Inbox, Some("allow"), Some("c1")),
                "the resolution names the command that claimed it"
            );
            break;
        }
    }
}

#[tokio::test]
async fn pre_delivery_error_releases_and_is_not_cached() {
    let fake = FakeAdapter::new();
    let core = Core::new(test_machine(), vec![fake.clone()]);
    let rid = open_request(&core);
    fake.fail_next(DeliverError::NotDelivered(ErrorCode::ScreenMismatch));
    let first = core.handle("cl", answer("c1", &rid)).await;
    assert_eq!(first.error_code(), Some(ErrorCode::ScreenMismatch));
    let retry = core.handle("cl", answer("c2", &rid)).await;
    assert_eq!(
        retry,
        CommandResult::delivered("c2"),
        "request went back to open"
    );

    let fake2 = FakeAdapter::new();
    let core2 = Core::new(test_machine(), vec![fake2.clone()]);
    let rid2 = open_request(&core2);
    fake2.fail_next(DeliverError::NotDelivered(ErrorCode::RequestNotReady));
    assert_eq!(
        core2.handle("cl", answer("same", &rid2)).await.error_code(),
        Some(ErrorCode::RequestNotReady)
    );
    assert_eq!(
        core2.handle("cl", answer("same", &rid2)).await,
        CommandResult::delivered("same")
    );
}

#[tokio::test]
async fn stale_revision_rejects_before_delivery_and_same_id_retries_corrected_revision() {
    let fake = FakeAdapter::new();
    let core = Core::new(test_machine(), vec![fake.clone()]);
    let rid = open_request(&core);
    let current = core.request(&rid).unwrap().revision;
    core.observe(Observation::RequestSeen(RequestObs {
        options: vec![RequestOption {
            id: "deny".into(),
            label: "No".into(),
            description: None,
            effect: Effect::Deny,
            confirm: false,
        }],
        ..permission_obs("a1", "k1")
    }));
    let changed = core.request(&rid).unwrap().revision;
    assert!(changed > current);
    let stale = ClientMessage::RequestAnswer {
        id: "same".into(),
        request_id: rid.clone(),
        revision: Some(current),
        option_id: Some("allow".into()),
        text: None,
    };
    assert_eq!(
        core.handle("cl", stale).await.error_code(),
        Some(ErrorCode::RequestChanged)
    );
    assert!(fake.delivered().is_empty());
    assert_eq!(core.request(&rid).unwrap().status, RequestStatus::Open);

    let corrected = ClientMessage::RequestAnswer {
        id: "same".into(),
        request_id: rid,
        revision: Some(changed),
        option_id: Some("deny".into()),
        text: None,
    };
    assert_eq!(
        core.handle("cl", corrected).await,
        CommandResult::delivered("same")
    );
    assert_eq!(fake.delivered().len(), 1);
}

#[tokio::test]
async fn an_answer_without_a_revision_is_refused() {
    let fake = FakeAdapter::new();
    let core = Core::new(test_machine(), vec![fake.clone()]);
    let rid = open_request(&core);
    let msg = |id: &str, revision| ClientMessage::RequestAnswer {
        id: id.into(),
        request_id: rid.clone(),
        revision,
        option_id: Some("allow".into()),
        text: None,
    };
    // The daemon advertises `answer.revision`, so the check cannot be skipped.
    assert_eq!(
        core.handle("cl", msg("c1", None)).await.error_code(),
        Some(ErrorCode::BadRequest)
    );
    assert!(fake.delivered().is_empty());
    assert_eq!(core.request(&rid).unwrap().status, RequestStatus::Open);
    // The refusal released the id: the same command with a revision delivers.
    let current = core.request(&rid).unwrap().revision;
    assert_eq!(
        core.handle("cl", msg("c1", Some(current))).await,
        CommandResult::delivered("c1")
    );
    assert_eq!(fake.delivered().len(), 1);
}

#[tokio::test]
async fn concurrent_retry_delivers_once() {
    let fake = FakeAdapter::gated();
    let core = Core::new(test_machine(), vec![fake.clone()]);
    let rid = open_request(&core);
    let (c1, c2) = (core.clone(), core.clone());
    let (r1, r2) = (rid.clone(), rid.clone());
    let a = tokio::spawn(async move { c1.handle("cl", answer("dup", &r1)).await });
    tokio::time::sleep(Duration::from_millis(50)).await;
    let b = tokio::spawn(async move { c2.handle("cl", answer("dup", &r2)).await });
    tokio::time::sleep(Duration::from_millis(50)).await;
    fake.open_gate();
    let (ra, rb) = (a.await.unwrap(), b.await.unwrap());
    assert_eq!(ra, rb);
    assert_eq!(fake.delivered().len(), 1);
}

#[tokio::test]
async fn reused_id_with_different_payload_is_rejected() {
    let fake = FakeAdapter::new();
    let core = Core::new(test_machine(), vec![fake]);
    let rid = open_request(&core);
    core.handle("cl", answer("c1", &rid)).await;
    let other = ClientMessage::AgentMarkSeen {
        id: "c1".into(),
        agent_id: "a1".into(),
    };
    assert_eq!(
        core.handle("cl", other).await.error_code(),
        Some(ErrorCode::DuplicateMismatch)
    );
}

#[tokio::test]
async fn agent_gone_during_delivery_resolves_lost_without_panic() {
    let fake = FakeAdapter::gated();
    let core = Core::new(test_machine(), vec![fake.clone()]);
    let rid = open_request(&core);
    let c = core.clone();
    let r = rid.clone();
    let task = tokio::spawn(async move { c.handle("cl", answer("c1", &r)).await });
    tokio::time::sleep(Duration::from_millis(50)).await;
    core.observe(Observation::AgentGone {
        agent_id: "a1".into(),
    });
    fake.fail_next(DeliverError::NotDelivered(ErrorCode::SourceUnavailable));
    fake.open_gate();
    let res = task.await.unwrap();
    assert_eq!(res.error_code(), Some(ErrorCode::SourceUnavailable));
    let (initial, _) = core.attach(None);
    let ServerMessage::Snapshot { agents, .. } = &initial[0] else {
        panic!()
    };
    assert!(agents.is_empty());
}

#[tokio::test]
async fn uncertain_delivery_resolves_uncertain() {
    let fake = FakeAdapter::new();
    let core = Core::new(test_machine(), vec![fake.clone()]);
    let rid = open_request(&core);
    fake.fail_next(DeliverError::Uncertain("no confirmation".into()));
    let (_, mut rx) = core.attach(None);
    assert_eq!(
        core.handle("cl", answer("c1", &rid)).await,
        CommandResult::delivered("c1")
    );
    loop {
        if let ServerMessage::RequestResolved { by, .. } = rx.recv().await.unwrap() {
            assert_eq!(by, ResolvedBy::Uncertain);
            break;
        }
    }
}

#[tokio::test]
async fn missing_adapter_returns_source_unavailable_and_reopens() {
    let core = Core::new(test_machine(), vec![]);
    let rid = open_request(&core);
    assert_eq!(
        core.handle("cl", answer("c1", &rid)).await.error_code(),
        Some(ErrorCode::SourceUnavailable)
    );
    let (initial, _) = core.attach(None);
    let ServerMessage::Snapshot { agents, .. } = &initial[0] else {
        panic!()
    };
    assert_eq!(
        agents[0].pending.as_ref().unwrap().status,
        RequestStatus::Open
    );
}

#[tokio::test]
async fn attach_replays_within_epoch_and_snapshots_otherwise() {
    let core = Core::new(test_machine(), vec![]);
    core.observe(Observation::AgentUpsert(agent_obs("a1")));
    let epoch = core.epoch();
    core.observe(Observation::AgentUpsert(AgentObs {
        title: "renamed".into(),
        ..agent_obs("a1")
    }));
    let (replay, _) = core.attach(Some(&Cursor {
        epoch: epoch.clone(),
        seq: 1,
    }));
    assert_eq!(replay.len(), 1);
    assert_eq!(replay[0].seq(), Some(2));
    let (snap, _) = core.attach(Some(&Cursor {
        epoch: "old".into(),
        seq: 1,
    }));
    assert!(matches!(snap[0], ServerMessage::Snapshot { seq: 2, .. }));
}

#[tokio::test]
async fn follow_up_send_goes_to_source_adapter() {
    let fake = FakeAdapter::new();
    let core = Core::new(test_machine(), vec![fake.clone()]);
    core.observe(Observation::AgentUpsert(AgentObs {
        state: AgentState::Done,
        ..agent_obs("a1")
    }));
    let res = core
        .handle(
            "cl",
            ClientMessage::AgentSend {
                id: "s1".into(),
                agent_id: "a1".into(),
                text: "run tests".into(),
                incarnation: None,
            },
        )
        .await;
    assert_eq!(res, CommandResult::delivered("s1"));
    assert_eq!(
        fake.sent(),
        vec![("a1".to_string(), "run tests".to_string())]
    );
}

/// An id can outlive the agent behind it (a herdr pane). An agent that
/// publishes an incarnation takes only a send that carries the same one.
#[tokio::test]
async fn follow_up_must_carry_the_agents_incarnation() {
    let fake = FakeAdapter::new();
    let core = Core::new(test_machine(), vec![fake.clone()]);
    let publish = |incarnation: &str| {
        core.observe(Observation::AgentIncarnation {
            agent_id: "a1".into(),
            incarnation: incarnation.into(),
        });
        core.observe(Observation::AgentUpsert(AgentObs {
            state: AgentState::Done,
            ..agent_obs("a1")
        }));
    };
    let send = |id: &str, incarnation: Option<&str>| ClientMessage::AgentSend {
        id: id.into(),
        agent_id: "a1".into(),
        text: "run tests".into(),
        incarnation: incarnation.map(Into::into),
    };
    publish("1.aa");
    assert_eq!(core.agent("a1").unwrap().incarnation.as_deref(), Some("1.aa"));
    assert_eq!(
        core.handle("cl", send("s1", None)).await.error_code(),
        Some(ErrorCode::AgentGone),
        "a send without the incarnation is refused"
    );
    assert_eq!(
        core.handle("cl", send("s2", Some("0.aa"))).await.error_code(),
        Some(ErrorCode::AgentGone)
    );
    assert!(fake.sent().is_empty(), "nothing reached the adapter");
    // The agent behind the id is replaced and republished under the same id.
    core.observe(Observation::AgentGone { agent_id: "a1".into() });
    publish("2.bb");
    assert_eq!(
        core.handle("cl", send("s3", Some("1.aa"))).await.error_code(),
        Some(ErrorCode::AgentGone),
        "a reply composed for the old agent"
    );
    assert!(fake.sent().is_empty());
    assert_eq!(
        core.handle("cl", send("s4", Some("2.bb"))).await,
        CommandResult::delivered("s4")
    );
    assert_eq!(fake.sent().len(), 1);
}

#[tokio::test]
async fn an_agent_without_an_incarnation_takes_a_send_without_one() {
    let fake = FakeAdapter::new();
    let core = Core::new(test_machine(), vec![fake.clone()]);
    core.observe(Observation::AgentUpsert(AgentObs {
        state: AgentState::Done,
        ..agent_obs("a1")
    }));
    assert_eq!(core.agent("a1").unwrap().incarnation, None);
    let msg = ClientMessage::AgentSend {
        id: "s1".into(),
        agent_id: "a1".into(),
        text: "run tests".into(),
        incarnation: None,
    };
    assert_eq!(core.handle("cl", msg).await, CommandResult::delivered("s1"));
}

#[test]
fn welcome_lists_v1_capabilities() {
    let core = Core::new(test_machine(), vec![]);
    let ServerMessage::Welcome { capabilities, .. } = core.welcome() else {
        panic!()
    };
    assert_eq!(
        capabilities,
        vec!["answer", "send", "mark_seen", "answer.revision"]
    );
    let _: Arc<Core> = core;
}

#[tokio::test]
async fn panicking_adapter_releases_id_and_claim() {
    let fake = FakeAdapter::new();
    let core = Core::new(test_machine(), vec![fake.clone()]);
    let rid = open_request(&core);
    fake.panic_next();
    let c = core.clone();
    let r = rid.clone();
    let joined = tokio::spawn(async move { c.handle("cl", answer("p", &r)).await }).await;
    assert!(joined.is_err(), "handle should have panicked");
    let retry = tokio::time::timeout(Duration::from_secs(2), core.handle("cl", answer("p", &rid)))
        .await
        .expect("retry must not hang");
    assert_eq!(retry, CommandResult::delivered("p"));
    assert_eq!(fake.delivered().len(), 1);
}

fn assert_no_pending(core: &Core) {
    let (initial, _) = core.attach(None);
    let ServerMessage::Snapshot { agents, .. } = &initial[0] else {
        panic!()
    };
    assert!(agents[0].pending.is_none(), "request should be resolved");
}

#[tokio::test]
async fn panic_after_delivery_resolves_uncertain_and_caches_delivered() {
    let fake = FakeAdapter::new();
    let core = Core::new(test_machine(), vec![fake.clone()]);
    let rid = open_request(&core);
    fake.panic_after_deliver_next();
    let c = core.clone();
    let r = rid.clone();
    assert!(
        tokio::spawn(async move { c.handle("cl", answer("p", &r)).await })
            .await
            .is_err()
    );
    let retry = tokio::time::timeout(Duration::from_secs(2), core.handle("cl", answer("p", &rid)))
        .await
        .expect("retry must not hang");
    assert_eq!(retry, CommandResult::delivered("p"));
    assert_eq!(fake.delivered().len(), 1);
    assert_no_pending(&core);
}

#[tokio::test]
async fn dropped_future_while_delivering_resolves_uncertain() {
    let fake = FakeAdapter::gated();
    let core = Core::new(test_machine(), vec![fake.clone()]);
    let rid = open_request(&core);
    let timed = tokio::time::timeout(
        Duration::from_millis(50),
        core.handle("cl", answer("d", &rid)),
    )
    .await;
    assert!(timed.is_err(), "handle should still be waiting on the gate");
    assert_no_pending(&core);
    let retry = tokio::time::timeout(Duration::from_secs(2), core.handle("cl", answer("d", &rid)))
        .await
        .expect("retry must not hang");
    assert_eq!(retry, CommandResult::delivered("d"));
    assert!(fake.delivered().is_empty(), "no second delivery");
}

#[tokio::test]
async fn hello_and_ping_do_not_reserve_ids() {
    let core = Core::new(test_machine(), vec![]);
    let ping = core
        .handle("cl", ClientMessage::Ping { id: "x".into() })
        .await;
    assert_eq!(ping.error_code(), Some(ErrorCode::BadRequest));
    let seen = core
        .handle(
            "cl",
            ClientMessage::AgentMarkSeen {
                id: "x".into(),
                agent_id: "nope".into(),
            },
        )
        .await;
    assert_ne!(seen.error_code(), Some(ErrorCode::DuplicateMismatch));
}

#[tokio::test]
async fn not_delivered_is_never_cached_whatever_the_code() {
    let fake = FakeAdapter::new();
    let core = Core::new(test_machine(), vec![fake.clone()]);
    let rid = open_request(&core);
    fake.fail_next(DeliverError::NotDelivered(ErrorCode::ScreenMismatch));
    assert_eq!(
        core.handle("cl", answer("same", &rid)).await.error_code(),
        Some(ErrorCode::ScreenMismatch)
    );
    assert_eq!(
        core.handle("cl", answer("same", &rid)).await,
        CommandResult::delivered("same"),
        "retry runs again"
    );
    assert_eq!(fake.delivered().len(), 1);
}

#[tokio::test]
async fn oversized_ids_and_texts_are_bad_requests() {
    let fake = FakeAdapter::new();
    let core = Core::new(test_machine(), vec![fake.clone()]);
    core.observe(Observation::AgentUpsert(AgentObs {
        state: AgentState::Done,
        ..agent_obs("a1")
    }));
    let long = "x".repeat(MAX_ID_BYTES + 1);
    let text = "y".repeat(MAX_TEXT_BYTES + 1);
    let cases = [
        ClientMessage::AgentMarkSeen {
            id: long.clone(),
            agent_id: "a1".into(),
        },
        ClientMessage::AgentMarkSeen {
            id: "m".into(),
            agent_id: long.clone(),
        },
        ClientMessage::RequestAnswer {
            id: "a".into(),
            request_id: long.clone(),
            revision: Some(1),
            option_id: Some("allow".into()),
            text: None,
        },
        ClientMessage::RequestAnswer {
            id: "b".into(),
            request_id: "r1".into(),
            revision: Some(1),
            option_id: None,
            text: Some(text.clone()),
        },
        ClientMessage::AgentSend {
            id: "s".into(),
            agent_id: long.clone(),
            text: "hi".into(),
            incarnation: None,
        },
        ClientMessage::AgentSend {
            id: "t".into(),
            agent_id: "a1".into(),
            text: text.clone(),
            incarnation: None,
        },
    ];
    for msg in cases {
        let res = core.handle("cl", msg.clone()).await;
        assert_eq!(res.error_code(), Some(ErrorCode::BadRequest), "{msg:?}");
    }
    assert!(fake.sent().is_empty());
    let edge = "z".repeat(MAX_ID_BYTES);
    let ok = core
        .handle(
            "cl",
            ClientMessage::AgentSend {
                id: edge.clone(),
                agent_id: "a1".into(),
                text: "y".repeat(MAX_TEXT_BYTES),
                incarnation: None,
            },
        )
        .await;
    assert_eq!(ok, CommandResult::delivered(&edge));
}

#[tokio::test]
async fn agent_send_refuses_the_typed_answer_character_rule() {
    let fake = FakeAdapter::new();
    let core = Core::new(test_machine(), vec![fake.clone()]);
    core.observe(Observation::AgentUpsert(AgentObs {
        state: AgentState::Done,
        ..agent_obs("a1")
    }));
    for (n, text) in ["ls\u{202e}gnihtemos", "a\u{2028}b", "a\u{2066}b", "a\u{1b}b"]
        .into_iter()
        .enumerate()
    {
        let res = core
            .handle(
                "cl",
                ClientMessage::AgentSend {
                    id: format!("s{n}"),
                    agent_id: "a1".into(),
                    text: text.into(),
                    incarnation: None,
                },
            )
            .await;
        assert_eq!(res.error_code(), Some(ErrorCode::BadRequest), "{text:?}");
    }
    assert!(fake.sent().is_empty());
}

#[tokio::test]
async fn rejected_oversized_command_does_not_reserve_its_id() {
    let fake = FakeAdapter::new();
    let core = Core::new(test_machine(), vec![fake.clone()]);
    core.observe(Observation::AgentUpsert(AgentObs {
        state: AgentState::Done,
        ..agent_obs("a1")
    }));
    let big = ClientMessage::AgentSend {
        id: "x".into(),
        agent_id: "a1".into(),
        text: "y".repeat(MAX_TEXT_BYTES + 1),
        incarnation: None,
    };
    assert_eq!(
        core.handle("cl", big).await.error_code(),
        Some(ErrorCode::BadRequest)
    );
    let small = ClientMessage::AgentSend {
        id: "x".into(),
        agent_id: "a1".into(),
        text: "run tests".into(),
        incarnation: None,
    };
    assert_eq!(
        core.handle("cl", small).await,
        CommandResult::delivered("x")
    );
}

#[tokio::test]
async fn missing_adapter_publishes_no_churn() {
    let core = Core::new(test_machine(), vec![]);
    let rid = open_request(&core);
    let (_, mut rx) = core.attach(None);
    assert_eq!(
        core.handle("cl", answer("c1", &rid)).await.error_code(),
        Some(ErrorCode::SourceUnavailable)
    );
    assert!(
        rx.try_recv().is_err(),
        "no answering/open churn may be published"
    );
    assert_eq!(core.request(&rid).unwrap().status, RequestStatus::Open);
}

#[tokio::test]
async fn accessors_return_current_state() {
    let core = Core::new(test_machine(), vec![]);
    let rid = open_request(&core);
    assert_eq!(core.agent("a1").unwrap().pending.unwrap().id, rid);
    assert_eq!(
        core.request_id_for("a1", &CorrelationKey("k1".into())),
        Some(rid.clone())
    );
    core.observe(Observation::RequestEndedById {
        request_id: rid.clone(),
        by: ResolvedBy::Terminal,
    });
    assert!(core.request(&rid).is_none());
}

#[tokio::test]
async fn an_agent_id_over_the_command_limit_is_never_published() {
    let core = Core::new(test_machine(), vec![FakeAdapter::new()]);
    let long = "x".repeat(MAX_ID_BYTES + 1);
    core.observe(Observation::AgentUpsert(agent_obs(&long)));
    core.observe(Observation::RequestSeen(permission_obs(&long, "k")));
    core.observe(Observation::AgentMigrated {
        from: "gone".into(),
        to: long.clone(),
    });
    assert!(core.agent(&long).is_none());
    let ok = "y".repeat(MAX_ID_BYTES);
    core.observe(Observation::AgentUpsert(agent_obs(&ok)));
    assert!(core.agent(&ok).is_some());
}

#[tokio::test]
async fn a_transaction_publishes_its_changes_in_order_and_after_it_returns() {
    let core = Core::new(test_machine(), vec![FakeAdapter::new()]);
    let (_, mut rx) = core.attach(None);
    let seen_inside = core.transact(|txn| {
        txn.apply(Observation::AgentUpsert(agent_obs("a1")));
        txn.apply(Observation::RequestSeen(permission_obs("a1", "k1")));
        let rid = txn.agent("a1").and_then(|a| a.pending.as_ref()).unwrap().id.clone();
        txn.apply(Observation::RequestEndedWithReason {
            request_id: rid.clone(),
            by: ResolvedBy::Agent,
            reason: Some(ResolveReason::Rejected),
            message: Some("plan changed".into()),
        });
        let after = (txn.request(&rid).is_none(), rx.try_recv().is_err());
        (rid, after)
    });
    assert_eq!(seen_inside.1, (true, true), "resolved inside, nothing published yet");
    let mut kinds = Vec::new();
    let mut resolved = None;
    while let Ok(message) = rx.try_recv() {
        match message {
            ServerMessage::AgentUpdated { .. } => kinds.push("agent"),
            ServerMessage::RequestOpened { .. } => kinds.push("opened"),
            ServerMessage::RequestResolved { request_id, by, reason, message, .. } => {
                kinds.push("resolved");
                resolved = Some((request_id, by, reason, message));
            }
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(kinds, ["agent", "opened", "agent", "resolved", "agent"]);
    assert_eq!(
        resolved,
        Some((
            seen_inside.0,
            ResolvedBy::Agent,
            Some(ResolveReason::Rejected),
            Some("plan changed".to_string())
        ))
    );
}
