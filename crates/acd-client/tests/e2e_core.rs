// Unix only: these drive the fake server over a unix socket (no local endpoint on Windows).
#![cfg(owner_checks)]

mod common;

use acd_client::{
    conn::MachineStatus,
    inbox::{Inbox, InboxOptions, PickError},
    settings::{
        DEFAULT_HOTKEY, EndpointConfig, MachineEntry, MachineSecret, MemorySecrets, SecretStore,
        Settings,
    },
    view::TrayColor,
};
use acd_core::{Observation, registry::CorrelationKey, testing::*};
use acd_protocol::{AgentState, RequestEvidence, RequestStatus, ResolvedBy};
use std::{sync::Arc, time::Duration};

fn inbox(d: &common::Daemon) -> Arc<Inbox> {
    inbox_as(d, "11111111-1111-4111-8111-111111111111")
}

fn inbox_as(d: &common::Daemon, client_id: &str) -> Arc<Inbox> {
    let secrets = Arc::new(MemorySecrets::default());
    secrets
        .set(
            "m1",
            &MachineSecret {
                token: common::TOKEN.into(),
                pin: d.pin.clone(),
            }
            .to_json(),
        )
        .unwrap();
    let settings = Settings {
        client_id: client_id.into(),
        hotkey: DEFAULT_HOTKEY.into(),
        hotkey_migrated: true,
        show_idle: false,
        show_subagents: false,
        show_hook_only: false,
        machines: vec![MachineEntry {
            key: "m1".into(),
            name: "Test machine".into(),
            endpoint: EndpointConfig::Tcp {
                host: "127.0.0.1".into(),
                port: d.port,
            },
        }],
    };
    let inbox = Inbox::new(
        settings,
        secrets,
        InboxOptions {
            timing: common::fast(),
            settings_path: None,
            client_name: "test".into(),
            client_version: "0".into(),
        },
    );
    inbox.start();
    inbox
}

async fn wait_view(
    inbox: &Inbox,
    what: &str,
    predicate: impl Fn(&acd_client::view::InboxView) -> bool,
) -> acd_client::view::InboxView {
    wait_view_for(inbox, Duration::from_secs(2), what, predicate).await
}

async fn wait_view_for(
    inbox: &Inbox,
    limit: Duration,
    what: &str,
    predicate: impl Fn(&acd_client::view::InboxView) -> bool,
) -> acd_client::view::InboxView {
    let mut rx = inbox.view();
    tokio::time::timeout(limit, async {
        loop {
            let view = rx.borrow().clone();
            if predicate(&view) {
                return view;
            }
            rx.changed().await.unwrap();
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for {what}"))
}

async fn wait_machine_status(
    inbox: &Inbox,
    what: &str,
    predicate: impl Fn(&MachineStatus) -> bool,
) {
    wait_view(inbox, what, |v| {
        v.machines
            .iter()
            .any(|m| m.key == "m1" && predicate(&m.status))
    })
    .await;
}

async fn wait_until(what: &str, predicate: impl Fn() -> bool) {
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if predicate() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for {what}"));
}

fn observe_pending(core: &acd_core::Core, agent_id: &str, request_key: &str) -> String {
    core.observe(Observation::AgentUpsert(agent_obs(agent_id)));
    core.observe(Observation::RequestSeen(permission_obs(
        agent_id,
        request_key,
    )));
    core.request_id_for(agent_id, &CorrelationKey(request_key.into()))
        .expect("request observation follows an existing agent")
}

fn card<'a>(
    view: &'a acd_client::view::InboxView,
    key: &str,
) -> Option<&'a acd_client::view::CardView> {
    view.cards.iter().find(|c| c.key == key)
}

#[tokio::test]
async fn request_reaches_the_view_within_two_seconds() {
    let d = common::daemon().await;
    let inbox = inbox(&d);
    wait_view(&inbox, "machine online", |v| {
        v.machines
            .iter()
            .any(|m| m.key == "m1" && m.status == MachineStatus::Online)
    })
    .await;

    let request_id = observe_pending(&d.core, "a1", "k1");
    let view = wait_view(&inbox, "answerable request", |v| {
        v.cards.iter().any(|c| {
            c.key == "m1/a1"
                && c.answerable
                && c.agent.pending.as_ref().is_some_and(|r| r.id == request_id)
        })
    })
    .await;
    assert_eq!(view.tray.color, TrayColor::Amber);
    assert_eq!(view.tray.needs_you, 1);
}

#[tokio::test]
async fn answered_elsewhere_resolves_the_card() {
    let d = common::daemon().await;
    let inbox = inbox(&d);
    wait_view(&inbox, "machine online", |v| {
        v.machines.iter().any(|m| m.status == MachineStatus::Online)
    })
    .await;
    let request_id = observe_pending(&d.core, "a1", "k1");
    wait_view(&inbox, "answerable request", |v| {
        v.cards.iter().any(|c| c.key == "m1/a1" && c.answerable)
    })
    .await;

    d.core.observe(Observation::RequestEndedById {
        request_id: request_id.clone(),
        by: ResolvedBy::Terminal,
    });
    let view = wait_view(&inbox, "terminal resolution notice", |v| {
        v.cards.iter().any(|c| {
            c.key == "m1/a1"
                && c.agent.pending.is_none()
                && c.notice
                    .as_ref()
                    .is_some_and(|n| n.text == "Answered in the terminal")
        })
    })
    .await;
    assert!(matches!(
        inbox.pick("m1/a1", &request_id, "allow", 1),
        Err(PickError::StaleRequest)
    ));
    assert!(card(&view, "m1/a1").unwrap().agent.pending.is_none());
}

#[tokio::test]
async fn retry_after_drop_delivers_once_end_to_end() {
    let fake = FakeAdapter::gated();
    let mut d = common::daemon_with(fake.clone()).await;
    let inbox = inbox(&d);
    wait_view(&inbox, "machine online", |v| {
        v.machines.iter().any(|m| m.status == MachineStatus::Online)
    })
    .await;
    let request_id = observe_pending(&d.core, "a1", "k1");
    wait_view(&inbox, "answerable request", |v| {
        card(v, "m1/a1").is_some_and(|c| c.answerable)
    })
    .await;
    inbox.pick("m1/a1", &request_id, "allow", 1).unwrap();
    wait_view(&inbox, "delivery in progress", |v| {
        card(v, "m1/a1").is_some_and(|c| c.busy)
    })
    .await;
    inbox.drop_connections_for_test();
    tokio::time::sleep(Duration::from_millis(50)).await;
    fake.open_gate();

    wait_until("adapter delivery", || fake.delivered().len() == 1).await;
    // The outcome is not exposed directly, so the card notice stands in for
    // it. The fake agent never ends the request on its own, and a card stays
    // busy while its request is answering, so end it as the agent would. Busy
    // then clears only once our command has finished, and the notice is set
    // in the same step (Failed, Uncertain and NotSent all set one; Delivered
    // sets none).
    d.core.observe(Observation::RequestEndedById {
        request_id,
        by: ResolvedBy::Agent,
    });
    let view = wait_view_for(&inbox, Duration::from_secs(5), "command finished", |v| {
        card(v, "m1/a1").is_some_and(|c| c.agent.pending.is_none() && !c.busy)
    })
    .await;
    assert_eq!(card(&view, "m1/a1").unwrap().notice, None);
    assert_eq!(fake.delivered().len(), 1);
    common::restart(&mut d).await;
}

#[tokio::test]
async fn follow_up_retry_sends_once() {
    let fake = FakeAdapter::new();
    let d = common::daemon_with(fake.clone()).await;
    let inbox = inbox(&d);
    wait_view(&inbox, "machine online", |v| {
        v.machines.iter().any(|m| m.status == MachineStatus::Online)
    })
    .await;
    let mut idle = agent_obs("a1");
    idle.state = AgentState::Working;
    d.core.observe(Observation::AgentUpsert(idle));
    wait_view(&inbox, "working card", |v| {
        v.cards.iter().any(|c| c.key == "m1/a1" && c.can_reply)
    })
    .await;
    inbox.reply("m1/a1", "Follow up".into()).unwrap();
    wait_until("follow-up send", || !fake.sent().is_empty()).await;
    let view = wait_view_for(&inbox, Duration::from_secs(5), "command finished", |v| {
        card(v, "m1/a1").is_some_and(|c| !c.busy)
    })
    .await;
    assert_eq!(card(&view, "m1/a1").unwrap().notice, None);
    assert_eq!(fake.sent().len(), 1);
}

#[tokio::test]
async fn restart_into_new_epoch_refreshes_cards() {
    let mut d = common::daemon().await;
    let inbox = inbox(&d);
    wait_view(&inbox, "machine online", |v| {
        v.machines.iter().any(|m| m.status == MachineStatus::Online)
    })
    .await;
    let a1_request = observe_pending(&d.core, "a1", "k1");
    wait_view(&inbox, "a1 card", |v| {
        v.cards
            .iter()
            .any(|c| c.key == "m1/a1" && c.agent.pending.is_some())
    })
    .await;

    common::restart(&mut d).await;
    d.core.observe(Observation::AgentUpsert(agent_obs("a2")));
    observe_pending(&d.core, "a2", "k2");
    let view = wait_view(&inbox, "new epoch cards", |v| {
        v.machines
            .iter()
            .any(|m| m.key == "m1" && m.status == MachineStatus::Online)
            && v.cards.iter().any(|c| c.key == "m1/a2")
            && !v.cards.iter().any(|c| c.key == "m1/a1")
    })
    .await;
    assert!(view.cards.iter().all(|c| !c.busy));
    assert!(matches!(
        inbox.pick("m1/a1", &a1_request, "allow", 1),
        Err(PickError::UnknownCard)
    ));
    assert!(
        view.machines
            .iter()
            .any(|m| m.status == MachineStatus::Online)
    );
}

#[tokio::test]
async fn restart_mid_command_shows_check_the_terminal() {
    let fake = FakeAdapter::gated();
    let mut d = common::daemon_with(fake.clone()).await;
    let inbox = inbox(&d);
    wait_view(&inbox, "machine online", |v| {
        v.machines.iter().any(|m| m.status == MachineStatus::Online)
    })
    .await;
    let request_id = observe_pending(&d.core, "a1", "k1");
    wait_view(&inbox, "answerable request", |v| {
        card(v, "m1/a1").is_some_and(|c| c.answerable)
    })
    .await;
    inbox.pick("m1/a1", &request_id, "allow", 1).unwrap();
    wait_view(&inbox, "delivery in progress", |v| {
        card(v, "m1/a1").is_some_and(|c| c.busy)
    })
    .await;
    common::restart(&mut d).await;
    // The new core knows no agents, so the card would vanish with its notice.
    d.core.observe(Observation::AgentUpsert(agent_obs("a1")));
    wait_machine_status(&inbox, "new epoch online", |s| *s == MachineStatus::Online).await;
    let view = wait_view_for(
        &inbox,
        Duration::from_secs(5),
        "check-the-terminal notice",
        |v| {
            card(v, "m1/a1").is_some_and(|c| {
                c.notice
                    .as_ref()
                    .is_some_and(|n| n.text == acd_client::view::NOTICE_NOT_CONFIRMED)
            })
        },
    )
    .await;
    assert_eq!(
        card(&view, "m1/a1").unwrap().notice.as_ref().unwrap().text,
        "Not confirmed. Check the terminal."
    );
    assert!(d.fake.delivered().is_empty());
}

#[tokio::test]
async fn acd_down_greys_cards_then_recovers() {
    let mut d = common::daemon().await;
    let inbox = inbox(&d);
    wait_view(&inbox, "machine online", |v| {
        v.machines.iter().any(|m| m.status == MachineStatus::Online)
    })
    .await;
    observe_pending(&d.core, "a1", "k1");
    wait_view(&inbox, "request card", |v| {
        v.cards.iter().any(|c| c.key == "m1/a1")
    })
    .await;
    common::restart_after(&mut d, Duration::from_millis(500)).await;
    let offline = wait_view(&inbox, "offline cards", |v| {
        v.machines.iter().any(|m| m.status != MachineStatus::Online)
            && v.cards.iter().any(|c| c.key == "m1/a1" && !c.live)
            && v.tray.color == TrayColor::Grey
    })
    .await;
    assert!(!card(&offline, "m1/a1").unwrap().live);
    wait_view(&inbox, "machine recovery", |v| {
        v.machines
            .iter()
            .any(|m| m.key == "m1" && m.status == MachineStatus::Online)
    })
    .await;
}

fn notice_is(v: &acd_client::view::InboxView, text: &str) -> bool {
    card(v, "m1/a1").is_some_and(|c| c.notice.as_ref().is_some_and(|n| n.text == text))
}

/// `by: inbox` says the source confirmed an inbox answer, not whose: the
/// inbox that sent it reads "Answer confirmed", another inbox on the same
/// daemon reads that it was answered elsewhere. Until the source confirms,
/// both see the request answering, never confirmed.
#[tokio::test]
async fn the_answering_inbox_sees_confirmed_and_another_inbox_sees_answered_elsewhere() {
    let fake = FakeAdapter::gated();
    let d = common::daemon_with(fake.clone()).await;
    let mine = inbox(&d);
    let other = inbox_as(&d, "22222222-2222-4222-8222-222222222222");
    let request_id = observe_pending(&d.core, "a1", "k1");
    for i in [&mine, &other] {
        wait_view(i, "answerable request", |v| card(v, "m1/a1").is_some_and(|c| c.answerable)).await;
    }
    mine.pick("m1/a1", &request_id, "allow", 1).unwrap();
    wait_view(&other, "claimed", |v| card(v, "m1/a1").is_some_and(|c| c.busy)).await;
    // The same option from the other inbox loses the claim: it must not
    // read the confirmation of this inbox's answer as its own.
    wait_view(&other, "answering", |v| {
        card(v, "m1/a1").is_some_and(|c| c.agent.pending.as_ref().is_some_and(|p| p.status == RequestStatus::Answering))
    })
    .await;
    let _ = other.pick("m1/a1", &request_id, "allow", 1);
    tokio::time::sleep(Duration::from_millis(400)).await;
    fake.open_gate();
    wait_until("adapter delivery", || d.fake.delivered().len() == 1).await;
    for i in [&mine, &other] {
        let v = wait_view(i, "answering, not confirmed", |v| {
            card(v, "m1/a1").is_some_and(|c| {
                c.agent.pending.as_ref().is_some_and(|p| p.status == RequestStatus::Answering)
            })
        })
        .await;
        assert_eq!(card(&v, "m1/a1").unwrap().notice, None);
    }
    d.core.observe(Observation::RequestEndedById { request_id, by: ResolvedBy::Inbox });
    wait_view(&mine, "confirmed", |v| notice_is(v, acd_client::view::NOTICE_CONFIRMED)).await;
    wait_view(&other, "answered elsewhere", |v| {
        notice_is(v, acd_client::view::NOTICE_ANSWERED_BY_ANOTHER)
    })
    .await;
}

/// A delivered answer the source could not confirm says so; it never reads
/// as confirmed.
#[tokio::test]
async fn a_delivered_answer_the_source_cannot_confirm_reads_not_confirmed() {
    let d = common::daemon().await;
    let inbox = inbox(&d);
    let request_id = observe_pending(&d.core, "a1", "k1");
    wait_view(&inbox, "answerable request", |v| card(v, "m1/a1").is_some_and(|c| c.answerable)).await;
    inbox.pick("m1/a1", &request_id, "allow", 1).unwrap();
    wait_until("adapter delivery", || d.fake.delivered().len() == 1).await;
    d.core.observe(Observation::RequestEndedById { request_id, by: ResolvedBy::Uncertain });
    wait_view(&inbox, "not confirmed", |v| notice_is(v, acd_client::view::NOTICE_NOT_CONFIRMED)).await;
}

/// Evidence crosses the wire to a remote inbox next to a request without
/// any; both stay answerable, and evidence changes nothing about the answer.
#[tokio::test]
async fn evidence_reaches_a_remote_inbox_and_a_request_without_it_is_unchanged() {
    let d = common::daemon().await;
    let inbox = inbox(&d);
    let evidence = vec![RequestEvidence::Command { command: "npm test".into(), cwd: "/srv/app".into() }];
    d.core.observe(Observation::AgentUpsert(agent_obs("a1")));
    d.core.observe(Observation::RequestSeen(acd_core::RequestObs {
        evidence: evidence.clone(),
        ..permission_obs("a1", "k1")
    }));
    observe_pending(&d.core, "a2", "k2");
    let v = wait_view(&inbox, "both requests", |v| {
        card(v, "m1/a1").is_some_and(|c| c.answerable) && card(v, "m1/a2").is_some_and(|c| c.answerable)
    })
    .await;
    let with = card(&v, "m1/a1").unwrap();
    assert_eq!(with.agent.pending.as_ref().unwrap().evidence, evidence);
    assert_eq!(with.machine_name, "Test machine");
    let without = card(&v, "m1/a2").unwrap();
    assert_eq!(without.agent.pending.as_ref().unwrap().evidence, vec![]);
    assert_eq!(with.selectable_options, without.selectable_options);
}

/// The source can confirm before the answering inbox has its result: the
/// notice waits for that result instead of guessing.
#[tokio::test]
async fn a_confirmation_that_beats_the_result_still_reads_confirmed() {
    let fake = FakeAdapter::gated();
    let d = common::daemon_with(fake.clone()).await;
    let inbox = inbox(&d);
    let request_id = observe_pending(&d.core, "a1", "k1");
    wait_view(&inbox, "answerable request", |v| card(v, "m1/a1").is_some_and(|c| c.answerable)).await;
    inbox.pick("m1/a1", &request_id, "allow", 1).unwrap();
    wait_view(&inbox, "claimed by the daemon", |v| {
        card(v, "m1/a1").is_some_and(|c| c.agent.pending.as_ref().is_some_and(|p| p.status == RequestStatus::Answering))
    })
    .await;
    d.core.observe(Observation::RequestEndedById { request_id, by: ResolvedBy::Inbox });
    wait_view(&inbox, "resolved", |v| card(v, "m1/a1").is_some_and(|c| c.agent.pending.is_none())).await;
    assert_eq!(card(&inbox.view().borrow(), "m1/a1").unwrap().notice, None, "no guess before the result");
    fake.open_gate();
    wait_view(&inbox, "confirmed", |v| notice_is(v, acd_client::view::NOTICE_CONFIRMED)).await;
    assert_eq!(d.fake.delivered().len(), 1);
}
