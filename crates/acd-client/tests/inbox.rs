// Unix only: these drive the fake server over a unix socket (no local endpoint on Windows).
#![cfg(owner_checks)]

mod common;
use acd_client::actions::ActionOwner;
use acd_client::{fake::*, inbox::*, settings::*, view::*, voice::*};
use serde_json::Value;
use std::{sync::{Arc, atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst}}, time::Duration};
const ANSWER_REQ: &str = "r1";
fn pending_agent() -> Value {
    serde_json::json!({"id":"a1","machine_id":"m","source":"herdr","kind":"claude","title":"agent","cwd":null,"project":null,"state":"needs_you","state_since":"2026-10-08T00:00:00.000Z","failed":false,"last_message":null,"can_send":true,"pending":{"id":ANSWER_REQ,"revision":1,"agent_id":"a1","kind":"permission","status":"open","answer_path":"hook","title":"Bash","detail":"npm test","options":[{"id":"allow","label":"Yes","description":null,"effect":"allow"},{"id":"deny","label":"No","description":null,"effect":"deny"},{"id":"always","label":"Yes, always","description":"Bash(npm test:*)","effect":"allow_always"}],"questions":null,"free_text":false,"raw_screen":null,"opened_at":"2026-10-08T00:00:00.000Z"}})
}
async fn setup_with(timing: acd_client::Timing) -> (FakeServer, FakeConn, Arc<Inbox>) {
    let f = FakeServer::start(common::TOKEN, Identity::Paired).await;
    let secrets = Arc::new(MemorySecrets::default());
    secrets
        .set(
            "m1",
            &MachineSecret {
                token: common::TOKEN.into(),
                pin: f.pin(),
            }
            .to_json(),
        )
        .unwrap();
    let settings = Settings {
        client_id: "00000000-0000-4000-8000-000000000001".into(),
        hotkey: DEFAULT_HOTKEY.into(),
        hotkey_migrated: true,
        show_idle: false,
        show_subagents: false,
        show_hook_only: false,
        machines: vec![MachineEntry {
            key: "m1".into(),
            name: "Box".into(),
            endpoint: EndpointConfig::Tcp {
                host: "127.0.0.1".into(),
                port: f.port(),
            },
        }],
    };
    let ib = Inbox::new(
        settings,
        secrets,
        InboxOptions {
            timing,
            settings_path: None,
            client_name: "t".into(),
            client_version: "0".into(),
        },
    );
    ib.start();
    ib.start(); // Starting an Inbox again must not replace its machine task or spawn another loop.
    let c = f.next_connection().await;
    assert!(
        f.hellos()
            .iter()
            .any(|hello| hello["client"]["id"] == settings_client_id())
    );
    c.send(serde_json::json!({"type":"snapshot","epoch":"e1","seq":1,"agents":[pending_agent()]}))
        .await;
    view_until(&ib, "answerable", |v| v.cards.iter().any(|c| c.answerable)).await;
    assert_eq!(f.connections(), 1, "start is single-use");
    (f, c, ib)
}
fn settings_client_id() -> &'static str {
    "00000000-0000-4000-8000-000000000001"
}
/// Countdowns never end on their own here (the undo is an hour), so no
/// assertion races the clock. A test that wants a send calls
/// `ib.expire_countdowns_for_test()` and waits for the frame.
async fn setup() -> (FakeServer, FakeConn, Arc<Inbox>) {
    setup_with(held()).await
}
async fn view_until(ib: &Inbox, what: &str, pred: impl Fn(&InboxView) -> bool) {
    let mut rx = ib.view();
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if pred(&rx.borrow()) {
                break;
            }
            rx.changed().await.unwrap()
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for {what}"));
}
/// Ends every countdown and waits until the inbox task has processed that.
/// A countdown that ended would have been counted (it is counted before
/// anything is sent), so `answers(..) == 0` afterwards cannot pass on a
/// slow task.
async fn expire_expecting_no_send(ib: &Inbox) {
    let before = ib.fired_for_test();
    ib.expire_countdowns_for_test();
    ib.sync_for_test().await;
    assert_eq!(ib.fired_for_test(), before, "a countdown ended, so a send was attempted");
}
/// After a pick or reply: lets the inbox task run a full timer pass, then
/// requires that no countdown ended. A `fires_at` that is already due would
/// have been counted by that pass, so "nothing sent yet" is not a task that
/// has not run.
async fn nothing_fired_yet(ib: &Inbox) {
    ib.sync_for_test().await;
    assert_eq!(ib.fired_for_test(), 0, "the countdown ended before it was expired");
}
/// Waits until a machine's connection task has ended (its state channel
/// closed). A cancelled machine that kept retrying or reconnecting would
/// still hold a connection and never end, so the wait hangs and the guard
/// fails the test. The deadline is only a hang guard, never a latency.
async fn machine_task_ended(mut state: tokio::sync::watch::Receiver<acd_client::conn::MachineState>) {
    tokio::time::timeout(Duration::from_secs(15), async {
        while state.changed().await.is_ok() {}
    })
    .await
    .expect("the cancelled machine's connection task ended");
}
fn answers(f: &FakeServer) -> usize {
    f.received()
        .iter()
        .filter(|v| v["type"] == "request.answer")
        .count()
}
/// Waits until the fake daemon has received `n` frames of type `ty`. The
/// deadline only bounds a hung test; it is never asserted as a latency.
async fn received_at_least(f: &FakeServer, ty: &str, n: usize) {
    tokio::time::timeout(Duration::from_secs(15), async {
        while f.received().iter().filter(|v| v["type"] == ty).count() < n {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for {n} {ty} frame(s)"));
}
#[tokio::test]
async fn pick_waits_for_the_undo_then_sends_once() {
    let (f, _, ib) = setup().await;
    ib.pick("m1/a1", ANSWER_REQ, "allow", 1).unwrap();
    assert_eq!(answers(&f), 0, "nothing is sent while the countdown runs");
    nothing_fired_yet(&ib).await;
    ib.expire_countdowns_for_test();
    received_at_least(&f, "request.answer", 1).await;
    assert_eq!(answers(&f), 1);
}
#[tokio::test]
async fn escape_right_after_pick_cancels_and_sends_nothing() {
    let (f, _, ib) = setup().await;
    ib.pick("m1/a1", ANSWER_REQ, "allow", 1).unwrap();
    assert!(ib.escape());
    assert!(!ib.escape());
    expire_expecting_no_send(&ib).await;
    assert_eq!(answers(&f), 0);
}
#[tokio::test]
async fn countdown_cancels_when_request_resolves() {
    let (f, c, ib) = setup().await;
    ib.pick("m1/a1", ANSWER_REQ, "allow", 1).unwrap();
    c.send(serde_json::json!({"type":"request.resolved","epoch":"e1","seq":2,"request_id":ANSWER_REQ,"agent_id":"a1","by":"terminal","option_id":null})).await;
    let mut resolved_agent = pending_agent();
    resolved_agent["pending"] = Value::Null;
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":3,"agent":resolved_agent}))
        .await;
    view_until(&ib, "removed action", |v| {
        v.actions.is_empty()
            && v.cards
                .first()
                .and_then(|c| c.notice.as_ref())
                .is_some_and(|n| {
                    matches!(
                        n.text.as_str(),
                        "Answered in the terminal" | "Answered elsewhere"
                    )
                })
    })
    .await;
    expire_expecting_no_send(&ib).await;
    assert_eq!(answers(&f), 0);
}
#[tokio::test]
async fn countdown_cancels_when_option_semantics_change() {
    let (f, c, ib) = setup().await;
    ib.pick("m1/a1", ANSWER_REQ, "always", 1).unwrap();
    let mut agent = pending_agent();
    agent["pending"]["options"][2]["description"] = Value::String("Bash(rm:*)".into());
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":2,"agent":agent}))
        .await;
    view_until(&ib, "changed request notice", |v| {
        v.actions.is_empty()
            && v.cards
                .first()
                .and_then(|c| c.notice.as_ref())
                .is_some_and(|n| n.text == "The request changed. Nothing was sent.")
    })
    .await;
    expire_expecting_no_send(&ib).await;
    assert_eq!(answers(&f), 0);
}

#[tokio::test]
async fn stale_view_revision_is_rejected_without_action_or_frame() {
    let (f, c, ib) = setup().await;
    let shown = ib
        .view()
        .borrow()
        .cards
        .iter()
        .find(|card| card.key == "m1/a1")
        .unwrap()
        .agent
        .pending
        .as_ref()
        .map(|pending| pending.revision);
    assert_eq!(shown, Some(1));
    let mut agent = pending_agent();
    agent["pending"]["revision"] = Value::from(2);
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":2,"agent":agent}))
        .await;
    view_until(&ib, "revision 2", |v| {
        v.cards.iter().any(|card| {
            card.key == "m1/a1"
                && card
                    .agent
                    .pending
                    .as_ref()
                    .is_some_and(|pending| pending.revision == 2)
        })
    })
    .await;
    assert_eq!(
        ib.pick("m1/a1", ANSWER_REQ, "allow", shown.unwrap()),
        Err(PickError::StaleRequest)
    );
    assert!(ib.view().borrow().actions.is_empty());
    expire_expecting_no_send(&ib).await;
    assert_eq!(answers(&f), 0, "stale revision must not send a frame");
}
#[tokio::test]
async fn reconnect_within_undo_window_cancels() {
    for how in ["4408", "resync"] {
        let (f, c, ib) = setup().await;
        ib.pick("m1/a1", ANSWER_REQ, "allow", 1).unwrap();
        if how == "4408" {
            c.close(4408).await
        } else {
            c.send_raw("{\"type\":\"agent.updated\",\"epoch\":\"e1\",\"seq\":2}")
                .await
        }
        let c2 = f.next_connection().await;
        if how == "resync" {
            c2.send(serde_json::json!({"type":"snapshot","epoch":"e1","seq":1,"agents":[pending_agent()]})).await
        }
        view_until(&ib, "offline cancellation", |v| {
            v.actions.is_empty()
                && v.cards
                    .first()
                    .and_then(|c| c.notice.as_ref())
                    .is_some_and(|n| n.text == "Offline. Nothing was sent.")
        })
        .await;
        expire_expecting_no_send(&ib).await;
        assert_eq!(answers(&f), 0, "{how}");
    }
}
#[tokio::test]
async fn second_pick_on_the_same_card_is_ignored() {
    let (_, _, ib) = setup().await;
    ib.pick("m1/a1", ANSWER_REQ, "allow", 1).unwrap();
    assert_eq!(
        ib.pick("m1/a1", ANSWER_REQ, "deny", 1),
        Err(PickError::AlreadyCounting)
    );
}
#[tokio::test]
async fn unknown_effect_option_cannot_be_picked() {
    let (_f, c, ib) = setup().await;
    let mut agent = pending_agent();
    agent["pending"]["options"][0]["effect"] = Value::String("weird".into());
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":2,"agent":agent}))
        .await;
    view_until(&ib, "answerable card", |v| {
        v.cards
            .iter()
            .any(|c| c.answerable && !c.selectable_options.iter().any(|id| id == "allow"))
    })
    .await;
    assert_eq!(
        ib.pick("m1/a1", ANSWER_REQ, "allow", 1),
        Err(PickError::UnknownOption)
    );
}
#[tokio::test]
async fn reply_goes_through_the_undo() {
    let (f, c, ib) = setup().await;
    let mut idle = pending_agent();
    idle["state"] = Value::String("idle".into());
    idle["pending"] = Value::Null;
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":2,"agent":idle}))
        .await;
    ib.set_show_idle(true).unwrap();
    view_until(&ib, "reply card", |v| v.cards.iter().any(|c| c.can_reply)).await;
    assert_eq!(ib.reply("m1/a1", "   ".into()), Err(PickError::BadText));
    ib.reply("m1/a1", "next step".into()).unwrap();
    assert_eq!(
        f.received()
            .iter()
            .filter(|v| v["type"] == "agent.send")
            .count(),
        0
    );
    nothing_fired_yet(&ib).await;
    ib.expire_countdowns_for_test();
    received_at_least(&f, "agent.send", 1).await;
    let sent = f
        .received()
        .iter()
        .filter(|v| v["type"] == "agent.send" && v["agent_id"] == "a1" && v["text"] == "next step")
        .count();
    assert_eq!(sent, 1);
}

fn idle_with_incarnation(incarnation: &str) -> Value {
    let mut idle = pending_agent();
    idle["state"] = Value::String("idle".into());
    idle["pending"] = Value::Null;
    idle["incarnation"] = Value::String(incarnation.into());
    idle
}

#[tokio::test]
async fn a_reply_carries_the_incarnation_the_user_saw() {
    let (f, c, ib) = setup().await;
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":2,"agent":idle_with_incarnation("i1")}))
        .await;
    ib.set_show_idle(true).unwrap();
    view_until(&ib, "reply card", |v| {
        v.cards.iter().any(|c| c.can_reply && c.agent.incarnation.as_deref() == Some("i1"))
    })
    .await;
    ib.reply("m1/a1#i1", "next step".into()).unwrap();
    view_until(&ib, "counting", |v| v.actions.len() == 1).await;
    ib.expire_countdowns_for_test();
    received_at_least(&f, "agent.send", 1).await;
    let sent = frame_of_type(&f, "agent.send").await;
    assert_eq!(sent["incarnation"], "i1");
}

/// The agent behind the id changes (a herdr pane is taken by another agent)
/// while the reply counts down: the reply was written for the old one.
#[tokio::test]
async fn a_reply_is_not_sent_to_a_replaced_agent() {
    let (f, c, ib) = setup().await;
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":2,"agent":idle_with_incarnation("i1")}))
        .await;
    ib.set_show_idle(true).unwrap();
    view_until(&ib, "reply card", |v| {
        v.cards.iter().any(|c| c.can_reply && c.agent.incarnation.as_deref() == Some("i1"))
    })
    .await;
    ib.reply("m1/a1#i1", "next step".into()).unwrap();
    view_until(&ib, "counting", |v| v.actions.len() == 1).await;
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":3,"agent":idle_with_incarnation("i2")}))
        .await;
    view_until(&ib, "republished", |v| {
        v.cards.iter().any(|c| c.agent.incarnation.as_deref() == Some("i2"))
    })
    .await;
    expire_expecting_no_send(&ib).await;
    assert!(!f.received().iter().any(|v| v["type"] == "agent.send"), "nothing was sent");
}

/// A draft is keyed by card key. The key carries the incarnation, so after a
/// same-id replacement the old key names no card, and a reply or pick sent
/// against it is refused without reaching the new agent.
#[tokio::test]
async fn a_card_key_of_a_replaced_agent_names_no_card() {
    let (f, c, ib) = setup().await;
    ib.set_show_idle(true).unwrap();
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":2,"agent":idle_with_incarnation("i1")}))
        .await;
    view_until(&ib, "i1 card", |v| v.cards.iter().any(|c| c.key == "m1/a1#i1")).await;
    // Same incarnation again: same key.
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":3,"agent":idle_with_incarnation("i1")}))
        .await;
    view_until(&ib, "still i1", |v| v.cards.iter().any(|c| c.key == "m1/a1#i1")).await;
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":4,"agent":idle_with_incarnation("i2")}))
        .await;
    view_until(&ib, "i2 card", |v| v.cards.iter().all(|c| c.key != "m1/a1#i1") && v.cards.iter().any(|c| c.key == "m1/a1#i2")).await;
    assert_eq!(ib.reply("m1/a1#i1", "for the old one".into()), Err(PickError::UnknownCard));
    assert_eq!(ib.pick("m1/a1#i1", "r1", "allow", 1), Err(PickError::UnknownCard));
    assert_eq!(ib.reply("m1/a1", "no incarnation".into()), Err(PickError::UnknownCard));
    assert!(!f.received().iter().any(|v| v["type"] == "agent.send"), "nothing was sent");
    ib.reply("m1/a1#i2", "for the new one".into()).unwrap();
}

/// `a1#i1` with no incarnation and `a1` with incarnation `i1` share a card
/// key; an ambiguous key names no card rather than either agent.
#[tokio::test]
async fn an_ambiguous_card_key_names_no_card() {
    let (f, c, ib) = setup().await;
    ib.set_show_idle(true).unwrap();
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":2,"agent":idle_with_incarnation("i1")}))
        .await;
    let mut twin = idle_with_incarnation("i1");
    twin["id"] = Value::String("a1#i1".into());
    twin["incarnation"] = Value::Null;
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":3,"agent":twin})).await;
    view_until(&ib, "both cards", |v| v.cards.iter().filter(|c| c.key == "m1/a1#i1").count() == 2).await;
    assert_eq!(ib.reply("m1/a1#i1", "which one?".into()), Err(PickError::UnknownCard));
    assert!(!f.received().iter().any(|v| v["type"] == "agent.send"), "nothing was sent");
}

#[tokio::test]
async fn import_pairing_stores_the_secret_and_never_reports_it() {
    let f = FakeServer::start(common::TOKEN, Identity::Paired).await;
    let secrets = Arc::new(MemorySecrets::default());
    let ib = Inbox::new(
        Settings {
            machines: vec![],
            ..Settings::fresh()
        },
        secrets.clone(),
        InboxOptions {
            timing: common::fast(),
            settings_path: None,
            client_name: "t".into(),
            client_version: "0".into(),
        },
    );
    ib.start();
    let line = format!(
        "acd://127.0.0.1:{}?pin={}#{}",
        f.port(),
        f.pin(),
        common::TOKEN
    );
    let err = ib.import_pairing("garbage #secret-ish").unwrap_err();
    assert!(!err.contains("secret-ish"));
    let e = ib.import_pairing(&line).unwrap();
    let stored = MachineSecret::from_json(&secrets.get(&e.key).unwrap().unwrap()).unwrap();
    assert_eq!(
        (stored.token.as_str(), stored.pin.clone()),
        (common::TOKEN, f.pin())
    );
    let listed = ib.machines();
    assert!(
        listed
            .iter()
            .any(|m| m.key == e.key && m.pairing == PairingState::Paired)
    );
    let json = serde_json::to_string(&listed).unwrap()
        + &serde_json::to_string(&*ib.view().borrow()).unwrap();
    assert!(
        !json.contains(common::TOKEN) && !json.contains(&f.pin()),
        "no secret or pin in anything the webview gets"
    );
    let c = f.next_connection().await;
    let snapshot = serde_json::json!({"type":"snapshot","epoch":"e1","seq":1,"agents":[]});
    c.send(snapshot).await;
    view_until(&ib, "online", |v| {
        v.machines
            .iter()
            .any(|m| m.key == e.key && m.status == acd_client::conn::MachineStatus::Online)
    })
    .await;
    let again = ib.import_pairing(&line).unwrap();
    assert_eq!(
        again.key, e.key,
        "re-pairing the same host:port updates the entry"
    );
    tokio::time::timeout(Duration::from_secs(3), async {
        while f.connections() < 2 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("replacement connection should reach the fake server");
}

#[tokio::test]
async fn start_after_import_keeps_the_imported_connection_handle() {
    let f = FakeServer::start(common::TOKEN, Identity::Paired).await;
    let ib = Inbox::new(
        Settings {
            machines: vec![],
            ..Settings::fresh()
        },
        Arc::new(MemorySecrets::default()),
        InboxOptions {
            timing: common::fast(),
            settings_path: None,
            client_name: "t".into(),
            client_version: "0".into(),
        },
    );
    let line = format!(
        "acd://127.0.0.1:{}?pin={}#{}",
        f.port(),
        f.pin(),
        common::TOKEN
    );
    let entry = ib.import_pairing(&line).unwrap();
    let conn = f.next_connection().await;
    ib.start();
    let snapshot = serde_json::json!({"type":"snapshot","epoch":"e1","seq":1,"agents":[]});
    conn.send(snapshot).await;
    view_until(&ib, "imported machine online", |v| {
        v.machines
            .iter()
            .any(|m| m.key == entry.key && m.status == acd_client::conn::MachineStatus::Online)
    })
    .await;
    ib.sync_for_test().await;
    assert_eq!(
        f.connections(),
        1,
        "start must retain the running imported handle"
    );
}

/// The request id of the next `RequestOpened` event.
async fn next_opened_id(events: &mut tokio::sync::broadcast::Receiver<InboxEvent>) -> String {
    let event = tokio::time::timeout(Duration::from_secs(15), events.recv()).await.expect("an event").unwrap();
    let InboxEvent::RequestOpened { request_id, .. } = event else { panic!("{event:?}") };
    request_id
}
#[tokio::test]
async fn notifications_only_for_opened_events_and_deduped() {
    let (f, c, ib) = setup().await;
    let mut events = ib.events();
    let mut pending = pending_agent()["pending"].clone();
    pending["title"] = Value::String("Bash".into());
    c.send(serde_json::json!({"type":"snapshot","epoch":"e1","seq":1,"agents":[pending_agent()]}))
        .await;
    c.send(serde_json::json!({"type":"request.opened","epoch":"e1","seq":2,"request":pending}))
        .await;
    let event = tokio::time::timeout(Duration::from_secs(2), events.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        event,
        InboxEvent::RequestOpened {
            machine_key: "m1".into(),
            machine_name: "Box".into(),
            agent_title: "agent".into(),
            request_title: "Bash".into(),
            request_id: ANSWER_REQ.into()
        }
    );
    c.close(1001).await;
    let c2 = f.next_connection().await;
    // The refresh snapshot carries a second, never announced request (r8 on
    // a2). Events are delivered in order, so a notification made from the
    // snapshot (r8, or r1 again) would arrive before r9's and fail the first
    // assertion; it cannot hide behind r8's own opened event, which comes later.
    let mut second = pending_agent();
    second["id"] = "a2".into();
    second["pending"]["id"] = "r8".into();
    second["pending"]["agent_id"] = "a2".into();
    c2.send(serde_json::json!({"type":"snapshot","epoch":"e1","seq":1,"agents":[pending_agent(), second.clone()]}))
        .await;
    c2.send(serde_json::json!({"type":"request.opened","epoch":"e1","seq":2,"request":pending_agent()["pending"]})).await;
    let mut sentinel = pending_agent()["pending"].clone();
    sentinel["id"] = "r9".into();
    c2.send(serde_json::json!({"type":"request.opened","epoch":"e1","seq":3,"request":sentinel})).await;
    assert_eq!(next_opened_id(&mut events).await, "r9", "the snapshot and the repeated r1 stay silent");
    // The real opened event for the snapshot's request notifies exactly once.
    c2.send(serde_json::json!({"type":"request.opened","epoch":"e1","seq":4,"request":second["pending"]})).await;
    assert_eq!(next_opened_id(&mut events).await, "r8", "the real opened event notifies");
    let mut last = pending_agent()["pending"].clone();
    last["id"] = "r10".into();
    c2.send(serde_json::json!({"type":"request.opened","epoch":"e1","seq":5,"request":last})).await;
    assert_eq!(next_opened_id(&mut events).await, "r10", "r8 notified once");
    assert_eq!(f.connections(), 2);
}

/// acd numbers requests from r1 on every start, so after a restart a new
/// request can carry an id the app already announced. `opened_at` tells them apart.
#[tokio::test]
async fn a_request_id_reused_after_a_restart_notifies_again() {
    let (f, c, ib) = setup().await;
    let mut events = ib.events();
    let first = pending_agent();
    c.send(serde_json::json!({"type":"snapshot","epoch":"e1","seq":1,"agents":[first]})).await;
    c.send(serde_json::json!({"type":"request.opened","epoch":"e1","seq":2,"request":first["pending"]})).await;
    let event = tokio::time::timeout(Duration::from_secs(2), events.recv()).await.unwrap().unwrap();
    assert!(matches!(event, InboxEvent::RequestOpened { ref request_id, .. } if request_id == ANSWER_REQ));
    // The daemon restarts: same machine, same agent id, same request id, a new request.
    f.set_epoch("e2");
    c.close(1001).await;
    let c2 = f.next_connection().await;
    let mut second = pending_agent();
    second["pending"]["opened_at"] = "2026-10-08T01:00:00.000Z".into();
    c2.send(serde_json::json!({"type":"snapshot","epoch":"e2","seq":1,"agents":[second]})).await;
    c2.send(serde_json::json!({"type":"request.opened","epoch":"e2","seq":2,"request":second["pending"]})).await;
    let event = tokio::time::timeout(Duration::from_secs(2), events.recv())
        .await
        .expect("the reused id is a new request and must notify")
        .unwrap();
    assert!(matches!(event, InboxEvent::RequestOpened { ref request_id, .. } if request_id == ANSWER_REQ));
}

#[tokio::test]
async fn duplicate_machine_is_hidden() {
    let f = FakeServer::start(common::TOKEN, Identity::Paired).await;
    let secrets = Arc::new(MemorySecrets::default());
    for key in ["m1", "m2"] {
        secrets
            .set(
                key,
                &MachineSecret {
                    token: common::TOKEN.into(),
                    pin: f.pin(),
                }
                .to_json(),
            )
            .unwrap();
    }
    let mut settings = Settings {
        client_id: settings_client_id().into(),
        hotkey: DEFAULT_HOTKEY.into(),
        hotkey_migrated: true,
        show_idle: false,
        show_subagents: false,
        show_hook_only: false,
        machines: vec![],
    };
    for (key, name) in [("m1", "One"), ("m2", "Two")] {
        settings.machines.push(MachineEntry {
            key: key.into(),
            name: name.into(),
            endpoint: EndpointConfig::Tcp {
                host: "127.0.0.1".into(),
                port: f.port(),
            },
        });
    }
    let ib = Inbox::new(
        settings,
        secrets,
        InboxOptions {
            timing: common::fast(),
            settings_path: None,
            client_name: "t".into(),
            client_version: "0".into(),
        },
    );
    ib.start();
    let c1 = f.next_connection().await;
    let c2 = f.next_connection().await;
    let snapshot = serde_json::json!({"type":"snapshot","epoch":"e1","seq":1,"machine":{"id":"same","name":"daemon"},"agents":[pending_agent()]});
    c1.send(snapshot.clone()).await;
    c2.send(snapshot).await;
    view_until(&ib, "duplicate hidden", |v| {
        v.machines
            .iter()
            .any(|m| m.key == "m2" && m.duplicate_of.as_deref() == Some("m1"))
            && v.cards.iter().all(|c| !c.key.starts_with("m2/"))
    })
    .await;
}

#[tokio::test]
async fn repairing_inside_the_undo_window_sends_nothing() {
    let (f, _, ib) = setup().await;
    ib.pick("m1/a1", ANSWER_REQ, "allow", 1).unwrap();
    let line = format!(
        "acd://127.0.0.1:{}?pin={}#{}",
        f.port(),
        f.pin(),
        common::TOKEN
    );
    ib.import_pairing(&line).unwrap();
    let new_conn = f.next_connection().await;
    new_conn
        .send(
            serde_json::json!({"type":"snapshot","epoch":"e1","seq":1,"agents":[pending_agent()]}),
        )
        .await;
    view_until(&ib, "replacement online", |v| {
        v.machines
            .iter()
            .any(|m| m.key == "m1" && m.status == acd_client::conn::MachineStatus::Online)
    })
    .await;
    expire_expecting_no_send(&ib).await;
    assert_eq!(answers(&f), 0);
    let view = ib.view();
    assert!(view.borrow().actions.is_empty());
    assert!(
        view.borrow()
            .cards
            .iter()
            .find(|c| c.key == "m1/a1")
            .and_then(|c| c.notice.as_ref())
            .is_some_and(|n| n.text == "Offline. Nothing was sent.")
    );
    ib.pick("m1/a1", ANSWER_REQ, "allow", 1).unwrap();
    ib.expire_countdowns_for_test();
    received_at_least(&f, "request.answer", 1).await;
    assert_eq!(answers(&f), 1);
}

#[tokio::test]
async fn removing_a_machine_cancels_its_countdowns() {
    let (f, _, ib) = setup().await;
    ib.pick("m1/a1", ANSWER_REQ, "allow", 1).unwrap();
    ib.remove_machine("m1").unwrap();
    expire_expecting_no_send(&ib).await;
    assert_eq!(answers(&f), 0);
    assert!(ib.view().borrow().actions.is_empty());
}

struct EchoFailSecrets;
impl SecretStore for EchoFailSecrets {
    fn get(&self, _: &str) -> Result<Option<String>, SecretError> {
        Ok(None)
    }
    fn set(&self, _: &str, value: &str) -> Result<(), SecretError> {
        Err(SecretError(value.into()))
    }
    fn delete(&self, _: &str) -> Result<(), SecretError> {
        Ok(())
    }
}

fn empty_inbox(
    secrets: Arc<dyn SecretStore>,
    settings_path: Option<std::path::PathBuf>,
) -> Arc<Inbox> {
    Inbox::new(
        Settings {
            machines: vec![],
            ..Settings::fresh()
        },
        secrets,
        InboxOptions {
            timing: common::fast(),
            settings_path,
            client_name: "t".into(),
            client_version: "0".into(),
        },
    )
}

#[tokio::test]
async fn secret_backend_errors_never_echo_pairing_credentials() {
    let f = FakeServer::start(common::TOKEN, Identity::Paired).await;
    let ib = empty_inbox(Arc::new(EchoFailSecrets), None);
    let line = format!(
        "acd://127.0.0.1:{}?pin={}#{}",
        f.port(),
        f.pin(),
        common::TOKEN
    );
    let error = ib.import_pairing(&line).unwrap_err();
    assert!(!error.contains(common::TOKEN));
    assert!(!error.contains(&f.pin()));
    assert_eq!(error, "Could not save machine credentials");
}

#[tokio::test]
async fn pairing_import_uses_full_ip_as_default_machine_name() {
    let f = FakeServer::start(common::TOKEN, Identity::Paired).await;
    let ib = empty_inbox(Arc::new(MemorySecrets::default()), None);
    let line = format!(
        "acd://127.0.0.1:{}?pin={}#{}",
        f.port(),
        f.pin(),
        common::TOKEN
    );
    assert_eq!(ib.import_pairing(&line).unwrap().name, "127.0.0.1");
}

#[tokio::test]
async fn save_failure_preserves_import_rename_remove_and_hotkey_state() {
    let f = FakeServer::start(common::TOKEN, Identity::Paired).await;
    let d = tempfile::tempdir().unwrap();
    let blocker = d.path().join("not-a-directory");
    std::fs::write(&blocker, "file").unwrap();
    let settings_path = blocker.join("settings.json");
    let secrets = Arc::new(MemorySecrets::default());
    let ib = Inbox::new(
        Settings {
            machines: vec![MachineEntry {
                key: "11111111-1111-4111-8111-111111111111".into(),
                name: "Old".into(),
                endpoint: EndpointConfig::Tcp {
                    host: "127.0.0.1".into(),
                    port: f.port(),
                },
            }],
            ..Settings::fresh()
        },
        secrets.clone(),
        InboxOptions {
            timing: common::fast(),
            settings_path: Some(settings_path),
            client_name: "t".into(),
            client_version: "0".into(),
        },
    );
    secrets
        .set(
            "11111111-1111-4111-8111-111111111111",
            &MachineSecret {
                token: common::TOKEN.into(),
                pin: f.pin(),
            }
            .to_json(),
        )
        .unwrap();
    let before = ib.settings();
    assert!(
        ib.rename_machine("11111111-1111-4111-8111-111111111111", "New")
            .is_err()
    );
    assert_eq!(ib.settings(), before);
    assert!(ib.set_hotkey("Ctrl+X").is_err());
    assert_eq!(ib.settings(), before);
    assert!(
        ib.remove_machine("11111111-1111-4111-8111-111111111111")
            .is_err()
    );
    assert_eq!(ib.settings(), before);
    assert!(
        secrets
            .get("11111111-1111-4111-8111-111111111111")
            .unwrap()
            .is_some()
    );
    let line = format!(
        "acd://127.0.0.1:{}?pin={}#{}",
        f.port(),
        "QWERTYUIOPASDFGHJKLZXCVBNM1234567890abcd",
        "NEW-IMPORT-TOKEN-THAT-MUST-NOT-REMAIN"
    );
    assert!(ib.import_pairing(&line).is_err());
    assert_eq!(ib.settings(), before);
    assert_eq!(
        secrets
            .get("11111111-1111-4111-8111-111111111111")
            .unwrap()
            .unwrap(),
        MachineSecret {
            token: common::TOKEN.into(),
            pin: f.pin()
        }
        .to_json()
    );
}

#[tokio::test]
async fn import_reports_failed_credential_recovery_without_leaking_details() {
    use std::sync::Mutex;
    struct FailingRecovery(Mutex<(usize, Option<String>)>);
    impl SecretStore for FailingRecovery {
        fn get(&self, _: &str) -> Result<Option<String>, SecretError> {
            Ok(self.0.lock().unwrap().1.clone())
        }
        fn set(&self, _: &str, value: &str) -> Result<(), SecretError> {
            let mut state = self.0.lock().unwrap();
            state.0 += 1;
            if state.0 == 2 {
                return Err(SecretError("private secret detail".into()));
            }
            state.1 = Some(value.into());
            Ok(())
        }
        fn delete(&self, _: &str) -> Result<(), SecretError> {
            self.0.lock().unwrap().1 = None;
            Ok(())
        }
    }
    let f = FakeServer::start(common::TOKEN, Identity::Paired).await;
    let d = tempfile::tempdir().unwrap();
    let blocker = d.path().join("file");
    std::fs::write(&blocker, "block").unwrap();
    let key = "11111111-1111-4111-8111-111111111111";
    let secrets = Arc::new(FailingRecovery(Mutex::new((
        0,
        Some("previous secret".into()),
    ))));
    let ib = Inbox::new(
        Settings {
            machines: vec![MachineEntry {
                key: key.into(),
                name: "Box".into(),
                endpoint: EndpointConfig::Tcp {
                    host: "127.0.0.1".into(),
                    port: f.port(),
                },
            }],
            ..Settings::fresh()
        },
        secrets,
        InboxOptions {
            timing: common::fast(),
            settings_path: Some(blocker.join("settings.json")),
            client_name: "t".into(),
            client_version: "0".into(),
        },
    );
    let line = format!(
        "acd://127.0.0.1:{}?pin={}#{}",
        f.port(),
        f.pin(),
        common::TOKEN
    );
    assert_eq!(
        ib.import_pairing(&line).unwrap_err(),
        "Machine pairing recovery failed"
    );
}

#[tokio::test]
async fn remove_reports_failed_settings_recovery_without_leaking_details() {
    struct BreakSettingsOnDelete(std::path::PathBuf);
    impl SecretStore for BreakSettingsOnDelete {
        fn get(&self, _: &str) -> Result<Option<String>, SecretError> {
            Ok(Some("old credentials".into()))
        }
        fn set(&self, _: &str, _: &str) -> Result<(), SecretError> {
            Ok(())
        }
        fn delete(&self, _: &str) -> Result<(), SecretError> {
            std::fs::remove_file(&self.0).unwrap();
            std::fs::create_dir(&self.0).unwrap();
            Err(SecretError("private secret detail".into()))
        }
    }
    let d = tempfile::tempdir().unwrap();
    let settings_path = d.path().join("settings.json");
    let key = "11111111-1111-4111-8111-111111111111";
    let ib = Inbox::new(
        Settings {
            machines: vec![MachineEntry {
                key: key.into(),
                name: "Box".into(),
                endpoint: EndpointConfig::Tcp {
                    host: "127.0.0.1".into(),
                    port: 1234,
                },
            }],
            ..Settings::fresh()
        },
        Arc::new(BreakSettingsOnDelete(settings_path.clone())),
        InboxOptions {
            timing: common::fast(),
            settings_path: Some(settings_path),
            client_name: "t".into(),
            client_version: "0".into(),
        },
    );
    let error = ib.remove_machine(key).unwrap_err();
    assert_eq!(error, "Machine removal recovery failed");
    assert!(!error.contains("private secret detail"));
}

#[tokio::test]
async fn unreadable_pairing_state_is_reported() {
    let f = FakeServer::start(common::TOKEN, Identity::Paired).await;
    let secrets = Arc::new(MemorySecrets::default());
    secrets.set("m1", "not-json").unwrap();
    let ib = Inbox::new(
        Settings {
            machines: vec![MachineEntry {
                key: "m1".into(),
                name: "Box".into(),
                endpoint: EndpointConfig::Tcp {
                    host: "127.0.0.1".into(),
                    port: f.port(),
                },
            }],
            ..Settings::fresh()
        },
        secrets,
        InboxOptions {
            timing: common::fast(),
            settings_path: None,
            client_name: "t".into(),
            client_version: "0".into(),
        },
    );
    assert_eq!(ib.machines()[0].pairing, PairingState::Unreadable);
}

#[tokio::test]
async fn rename_and_hotkey_are_persisted() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("settings.json");
    let ib = Inbox::new(
        Settings::fresh(),
        Arc::new(MemorySecrets::default()),
        InboxOptions {
            timing: common::fast(),
            settings_path: Some(path.clone()),
            client_name: "t".into(),
            client_version: "0".into(),
        },
    );
    ib.rename_machine("local", "Work Mac").unwrap();
    ib.set_hotkey("Ctrl+Space").unwrap();
    let saved = Settings::load_or_init(&path).unwrap();
    assert_eq!(saved.machines[0].name, "Work Mac");
    assert_eq!(saved.hotkey, "Ctrl+Space");
}

#[tokio::test]
async fn resolution_event_sets_terminal_notice() {
    let (_f, c, ib) = setup().await;
    c.send(serde_json::json!({"type":"request.resolved","epoch":"e1","seq":2,"request_id":ANSWER_REQ,"agent_id":"a1","by":"terminal","option_id":null})).await;
    view_until(&ib, "resolution notice", |v| {
        v.cards
            .first()
            .and_then(|c| c.notice.as_ref())
            .is_some_and(|n| n.text == "Answered in the terminal")
    })
    .await;
}

#[tokio::test]
async fn a_producer_message_on_a_rejected_resolution_becomes_the_notice() {
    let (_f, c, ib) = setup().await;
    c.send(serde_json::json!({"type":"request.resolved","epoch":"e1","seq":2,"request_id":ANSWER_REQ,"agent_id":"a1","by":"agent","reason":"rejected","message":"The plan changed. Review it again."})).await;
    view_until(&ib, "producer message", |v| {
        v.cards
            .first()
            .and_then(|c| c.notice.as_ref())
            .is_some_and(|n| n.text == "The plan changed. Review it again." && n.tone == NoticeTone::Warning)
    })
    .await;
}

#[tokio::test]
async fn replacement_cancels_machine_with_pending_submit_clone() {
    let (f, old_conn, ib) = setup().await;
    ib.pick("m1/a1", ANSWER_REQ, "allow", 1).unwrap();
    ib.expire_countdowns_for_test();
    tokio::time::timeout(Duration::from_secs(3), async {
        while answers(&f) == 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let line = format!(
        "acd://127.0.0.1:{}?pin={}#{}",
        f.port(),
        f.pin(),
        common::TOKEN
    );
    let old_machine = ib.machine_state_for_test("m1").unwrap();
    ib.import_pairing(&line).unwrap();
    old_conn.close(1001).await;
    let replacement = f.next_connection().await;
    replacement
        .send(
            serde_json::json!({"type":"snapshot","epoch":"e1","seq":1,"agents":[pending_agent()]}),
        )
        .await;
    view_until(&ib, "replacement ready after pending submit", |v| {
        v.machines
            .iter()
            .any(|m| m.key == "m1" && m.status == acd_client::conn::MachineStatus::Online)
    })
    .await;
    machine_task_ended(old_machine).await;
    assert_eq!(
        answers(&f),
        1,
        "old submit must not retry after replacement"
    );
    assert_eq!(f.connections(), 2, "cancelled machine must not reconnect");
}

#[tokio::test]
async fn removal_cancels_machine_with_pending_submit_clone() {
    let (f, old_conn, ib) = setup().await;
    ib.pick("m1/a1", ANSWER_REQ, "allow", 1).unwrap();
    ib.expire_countdowns_for_test();
    tokio::time::timeout(Duration::from_secs(3), async {
        while answers(&f) == 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let old_machine = ib.machine_state_for_test("m1").unwrap();
    ib.remove_machine("m1").unwrap();
    old_conn.close(1001).await;
    machine_task_ended(old_machine).await;
    assert_eq!(
        answers(&f),
        1,
        "removed machine must not retry its pending submit"
    );
    assert_eq!(f.connections(), 1, "removed machine must not reconnect");
}
#[tokio::test]
async fn typed_answer_needs_a_free_text_request_and_goes_through_the_undo() {
    let (f, c, ib) = setup().await;
    let card = || ib.view().borrow().cards[0].clone();
    assert!(card().answerable && !card().free_text_answerable);
    assert_eq!(
        ib.answer_text("m1/a1", ANSWER_REQ, 1, "purple".into()),
        Err(PickError::NotAnswerable)
    );
    let mut agent = pending_agent();
    agent["pending"]["free_text"] = Value::Bool(true);
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":2,"agent":agent}))
        .await;
    view_until(&ib, "free text card", |v| {
        v.cards.iter().any(|c| c.free_text_answerable)
    })
    .await;
    for bad in [
        "  \n ",
        "a\u{1b}b",
        "a\u{202E}b",
        "a\u{2028}b",
        &"x".repeat(16 * 1024 + 1),
    ] {
        assert_eq!(
            ib.answer_text("m1/a1", ANSWER_REQ, 1, bad.into()),
            Err(PickError::BadAnswerText)
        );
    }
    assert_eq!(
        ib.answer_text("m1/a1", ANSWER_REQ, 9, "purple".into()),
        Err(PickError::StaleRequest)
    );
    ib.answer_text("m1/a1", ANSWER_REQ, 1, "  purple\r\nplease ".into())
        .unwrap();
    view_until(&ib, "countdown", |v| !v.actions.is_empty()).await;
    let action = ib.view().borrow().actions[0].clone();
    assert_eq!(action.detail.as_deref(), Some("purple\nplease"));
    assert_eq!(answers(&f), 0);
    ib.expire_countdowns_for_test();
    received_at_least(&f, "request.answer", 1).await;
    let sent: Vec<_> = f
        .received()
        .into_iter()
        .filter(|v| v["type"] == "request.answer")
        .collect();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["request_id"], ANSWER_REQ);
    assert_eq!(sent[0]["text"], "purple\nplease");
    assert!(sent[0].get("option_id").is_none_or(Value::is_null));
}
#[tokio::test]
async fn typed_answer_countdown_cancels_when_free_text_is_withdrawn() {
    let (f, c, ib) = setup().await;
    let mut agent = pending_agent();
    agent["pending"]["free_text"] = Value::Bool(true);
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":2,"agent":agent}))
        .await;
    view_until(&ib, "free text card", |v| {
        v.cards.iter().any(|c| c.free_text_answerable)
    })
    .await;
    ib.answer_text("m1/a1", ANSWER_REQ, 1, "purple".into())
        .unwrap();
    c.send(
        serde_json::json!({"type":"agent.updated","epoch":"e1","seq":3,"agent":pending_agent()}),
    )
    .await;
    view_until(&ib, "free text withdrawn", |v| v.cards.iter().any(|c| !c.free_text_answerable)).await;
    expire_expecting_no_send(&ib).await;
    assert_eq!(answers(&f), 0);
}
#[tokio::test]
async fn typed_answer_countdown_cancels_when_the_revision_bumps() {
    let (f, c, ib) = setup().await;
    let mut agent = pending_agent();
    agent["pending"]["free_text"] = Value::Bool(true);
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":2,"agent":agent.clone()}))
        .await;
    view_until(&ib, "free text card", |v| {
        v.cards.iter().any(|c| c.free_text_answerable)
    })
    .await;
    ib.answer_text("m1/a1", ANSWER_REQ, 1, "purple".into())
        .unwrap();
    agent["pending"]["revision"] = serde_json::json!(2);
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":3,"agent":agent}))
        .await;
    view_until(&ib, "revision 2", |v| v.cards.iter().any(|c| c.agent.pending.as_ref().is_some_and(|p| p.revision == 2))).await;
    expire_expecting_no_send(&ib).await;
    assert_eq!(answers(&f), 0, "a changed revision must not send");
}

fn subagent_agent() -> Value {
    let mut a = pending_agent();
    a["id"] = "a2".into();
    a["title"] = "sub".into();
    a["role"] = "subagent".into();
    a["parent_title"] = "agent".into();
    a["pending"]["id"] = "r2".into();
    a["pending"]["agent_id"] = "a2".into();
    a
}

#[tokio::test]
async fn subagents_are_hidden_and_silent_until_shown() {
    let (_f, c, ib) = setup().await;
    let mut events = ib.events();
    // The renamed visible agent proves the view was rebuilt from this snapshot.
    let mut visible = pending_agent();
    visible["title"] = "after-snapshot".into();
    c.send(serde_json::json!({"type":"snapshot","epoch":"e1","seq":2,"agents":[visible, subagent_agent()]}))
        .await;
    view_until(&ib, "snapshot applied", |v| v.cards.iter().any(|c| c.agent.title == "after-snapshot")).await;
    let v = ib.view().borrow().clone();
    assert_eq!(v.cards.len(), 1, "the subagent is not a card");
    assert_eq!(v.tray.needs_you, 1, "nor is it counted");
    assert!(!v.show_subagents);
    // Its request does not notify while hidden.
    c.send(serde_json::json!({"type":"request.opened","epoch":"e1","seq":3,"request":subagent_agent()["pending"]}))
        .await;
    let mut sentinel = pending_agent()["pending"].clone();
    sentinel["id"] = "r9".into();
    c.send(serde_json::json!({"type":"request.opened","epoch":"e1","seq":4,"request":sentinel})).await;
    assert_eq!(next_opened_id(&mut events).await, "r9", "the hidden subagent's request sent no event first");
    ib.set_show_subagents(true).unwrap();
    view_until(&ib, "subagent shown", |v| {
        v.show_subagents
            && v.cards.len() == 2
            && v.tray.needs_you == 2
            && v.cards.iter().any(|c| {
                c.agent.role == acd_protocol::AgentRole::Subagent
                    && c.agent.parent_title.as_deref() == Some("agent")
            })
    })
    .await;
    ib.set_show_subagents(false).unwrap();
    view_until(&ib, "hidden again", |v| v.cards.len() == 1 && v.tray.needs_you == 1).await;
}

#[tokio::test]
async fn idle_visibility_is_saved_before_it_changes_in_memory() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("settings.json");
    let ib = empty_inbox(Arc::new(MemorySecrets::default()), Some(path.clone()));
    ib.set_show_idle(true).unwrap();
    assert!(Settings::load_or_init(&path).unwrap().show_idle);
    std::fs::create_dir(path.with_extension("json.tmp")).unwrap();
    assert!(ib.set_show_idle(false).is_err());
    assert!(ib.settings().show_idle);
    assert!(Settings::load_or_init(&path).unwrap().show_idle);
}

#[tokio::test]
async fn show_subagents_is_remembered() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("settings.json");
    let ib = empty_inbox(Arc::new(MemorySecrets::default()), Some(path.clone()));
    assert!(!Settings::load_or_init(&path).map(|s| s.show_subagents).unwrap_or(false));
    ib.set_show_subagents(true).unwrap();
    assert!(Settings::load_or_init(&path).unwrap().show_subagents);
    assert!(ib.settings().show_subagents);
}

#[tokio::test]
async fn hiding_subagents_cancels_their_countdown_so_nothing_fires_unseen() {
    let (f, c, ib) = setup().await;
    ib.set_show_subagents(true).unwrap();
    c.send(serde_json::json!({"type":"snapshot","epoch":"e1","seq":2,"agents":[pending_agent(), subagent_agent()]}))
        .await;
    view_until(&ib, "subagent shown", |v| v.cards.len() == 2).await;
    ib.pick("m1/a2", "r2", "allow", 1).unwrap();
    view_until(&ib, "counting", |v| v.actions.len() == 1).await;
    ib.set_show_subagents(false).unwrap();
    // Esc has nothing invisible to cancel, and nothing is left to fire.
    assert!(!ib.escape(), "no hidden action is left for Esc");
    view_until(&ib, "no actions", |v| v.actions.is_empty() && v.cards.len() == 1).await;
    expire_expecting_no_send(&ib).await;
    assert_eq!(answers(&f), 0, "the hidden countdown never fired");
    // Showing them again does not bring the action back.
    ib.set_show_subagents(true).unwrap();
    view_until(&ib, "shown again", |v| v.cards.len() == 2).await;
    assert!(ib.view().borrow().actions.is_empty());
}

#[tokio::test]
async fn a_reply_countdown_survives_the_agent_turning_idle_with_idle_hidden() {
    let (f, c, ib) = setup().await;
    let mut working = pending_agent();
    working["state"] = Value::String("working".into());
    working["pending"] = Value::Null;
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":2,"agent":working.clone()}))
        .await;
    view_until(&ib, "reply card", |v| v.cards.iter().any(|c| c.can_reply)).await;
    ib.reply("m1/a1", "next step".into()).unwrap();
    view_until(&ib, "counting", |v| v.actions.len() == 1).await;
    // A remote event idles the agent while idle agents are hidden.
    let mut idle = working;
    idle["state"] = Value::String("idle".into());
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":3,"agent":idle}))
        .await;
    view_until(&ib, "idle but kept", |v| {
        v.cards.iter().any(|c| c.agent.state == acd_protocol::AgentState::Idle && c.action.is_some())
    })
    .await;
    assert_eq!(ib.view().borrow().hidden_idle, 0);
    ib.expire_countdowns_for_test();
    received_at_least(&f, "agent.send", 1).await;
    let sent = f
        .received()
        .iter()
        .filter(|v| v["type"] == "agent.send" && v["text"] == "next step")
        .count();
    assert_eq!(sent, 1, "the reply was still delivered");
    view_until(&ib, "hidden once done", |v| v.cards.is_empty() && v.hidden_idle == 1).await;
}

/// Countdowns that never end on their own; tests end them with
/// `expire_countdowns_for_test`, so ordering is decided by the test.
fn held() -> acd_client::Timing {
    acd_client::Timing { undo: Duration::from_secs(3600), notice_ttl: Duration::from_secs(3600), ..common::fast() }
}

fn working_agent(id: &str) -> Value {
    let mut a = pending_agent();
    a["id"] = id.into();
    a["state"] = "working".into();
    a["pending"] = Value::Null;
    a
}

async fn next_outcome(rx: &mut tokio::sync::broadcast::Receiver<ActionEvent>, id: &str) -> ActionOutcome {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let event = rx.recv().await.expect("the outcome stream is open");
            if event.action_id == id {
                return event.outcome;
            }
        }
    })
    .await
    .expect("timed out waiting for an action outcome")
}

/// The first frame of this type the fake daemon received.
async fn frame_of_type(f: &FakeServer, ty: &str) -> Value {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(v) = f.received().into_iter().find(|v| v["type"] == ty) {
                return v;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("no {ty} frame"))
}

async fn answer_frame(f: &FakeServer) -> Value {
    frame_of_type(f, "request.answer").await
}

fn guard_for(ib: &Inbox, card: &str) -> Guard {
    let (machine, agent) = card.split_once('/').unwrap();
    let request = ib
        .view()
        .borrow()
        .cards
        .iter()
        .find(|c| c.key == card)
        .and_then(|c| c.agent.pending.as_ref().map(|r| (r.id.clone(), r.revision)));
    Guard { conn: ib.conn_stamp(machine).unwrap(), agent_id: agent.into(), request, incarnation: None, named_send_only: false }
}

#[tokio::test]
async fn a_delivered_answer_reports_fired_then_delivered() {
    let (f, c, ib) = setup().await;
    let mut rx = ib.action_outcomes();
    let id = ib.pick("m1/a1", ANSWER_REQ, "allow", 1).unwrap();
    ib.expire_countdowns_for_test();
    assert_eq!(next_outcome(&mut rx, &id).await, ActionOutcome::Fired);
    let frame = answer_frame(&f).await;
    c.send(serde_json::json!({"type":"result","id":frame["id"],"ok":true,"outcome":"delivered"})).await;
    assert_eq!(next_outcome(&mut rx, &id).await, ActionOutcome::Delivered);
}

#[tokio::test]
async fn a_rejected_answer_reports_its_code() {
    let (f, c, ib) = setup().await;
    let mut rx = ib.action_outcomes();
    let id = ib.pick("m1/a1", ANSWER_REQ, "allow", 1).unwrap();
    ib.expire_countdowns_for_test();
    assert_eq!(next_outcome(&mut rx, &id).await, ActionOutcome::Fired);
    let frame = answer_frame(&f).await;
    c.send(serde_json::json!({"type":"result","id":frame["id"],"ok":false,"error":{"code":"request_gone","message":"gone"}})).await;
    assert_eq!(next_outcome(&mut rx, &id).await, ActionOutcome::Rejected { code: acd_protocol::ErrorCode::RequestGone });
}

#[tokio::test]
async fn an_answer_lost_across_a_daemon_restart_is_uncertain() {
    let (f, c, ib) = setup().await;
    let mut rx = ib.action_outcomes();
    let id = ib.pick("m1/a1", ANSWER_REQ, "allow", 1).unwrap();
    ib.expire_countdowns_for_test();
    assert_eq!(next_outcome(&mut rx, &id).await, ActionOutcome::Fired);
    answer_frame(&f).await;
    // A new epoch revokes every in-flight command (commands.rs on_welcome).
    f.set_epoch("e2");
    c.close(1001).await;
    let c2 = f.next_connection().await;
    c2.send(serde_json::json!({"type":"snapshot","epoch":"e2","seq":1,"agents":[]})).await;
    assert_eq!(next_outcome(&mut rx, &id).await, ActionOutcome::Uncertain);
}

#[tokio::test]
async fn cancel_and_escape_report_cancelled() {
    let (_f, _c, ib) = setup_with(held()).await;
    let mut rx = ib.action_outcomes();
    let id = ib.pick("m1/a1", ANSWER_REQ, "allow", 1).unwrap();
    assert!(ib.cancel(&id));
    assert_eq!(next_outcome(&mut rx, &id).await, ActionOutcome::Cancelled);
    let id = ib.pick("m1/a1", ANSWER_REQ, "deny", 1).unwrap();
    assert!(ib.escape());
    assert_eq!(next_outcome(&mut rx, &id).await, ActionOutcome::Cancelled);
}

#[tokio::test]
async fn dropped_countdowns_report_why_nothing_was_sent() {
    // The request changed.
    let (_f, c, ib) = setup_with(held()).await;
    let mut rx = ib.action_outcomes();
    let id = ib.pick("m1/a1", ANSWER_REQ, "allow", 1).unwrap();
    let mut agent = pending_agent();
    agent["pending"]["revision"] = serde_json::json!(2);
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":2,"agent":agent})).await;
    assert_eq!(next_outcome(&mut rx, &id).await, ActionOutcome::NotSent { reason: NotSentReason::Changed });
    // The connection ended.
    let (_f, _c, ib) = setup_with(held()).await;
    let mut rx = ib.action_outcomes();
    let id = ib.pick("m1/a1", ANSWER_REQ, "allow", 1).unwrap();
    ib.drop_connections_for_test();
    assert_eq!(next_outcome(&mut rx, &id).await, ActionOutcome::NotSent { reason: NotSentReason::Offline });
    // The user hid the card.
    let (_f, c, ib) = setup_with(held()).await;
    ib.set_show_subagents(true).unwrap();
    c.send(serde_json::json!({"type":"snapshot","epoch":"e1","seq":2,"agents":[pending_agent(), subagent_agent()]})).await;
    view_until(&ib, "subagent shown", |v| v.cards.len() == 2).await;
    let mut rx = ib.action_outcomes();
    let id = ib.pick("m1/a2", "r2", "allow", 1).unwrap();
    ib.set_show_subagents(false).unwrap();
    assert_eq!(next_outcome(&mut rx, &id).await, ActionOutcome::NotSent { reason: NotSentReason::Hidden });
}

/// Review Focus 5, deterministic half one: a cancelled countdown never
/// fires. A sentinel on the same card proves the timer ran after the cancel.
#[tokio::test]
async fn a_cancelled_countdown_never_fires() {
    let (f, _c, ib) = setup_with(held()).await;
    let mut rx = ib.action_outcomes();
    let id = ib.pick("m1/a1", ANSWER_REQ, "allow", 1).unwrap();
    assert!(ib.cancel(&id));
    ib.expire_countdowns_for_test();
    let sentinel = ib.pick("m1/a1", ANSWER_REQ, "deny", 1).unwrap();
    ib.expire_countdowns_for_test();
    let mut seen = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let e = rx.recv().await.unwrap();
            let done = e.action_id == sentinel && e.outcome == ActionOutcome::Fired;
            seen.push(e);
            if done {
                break;
            }
        }
    })
    .await
    .expect("the sentinel fired");
    let mine: Vec<ActionOutcome> = seen.iter().filter(|e| e.action_id == id).map(|e| e.outcome).collect();
    assert_eq!(mine, [ActionOutcome::Cancelled]);
    assert_eq!(answer_frame(&f).await["option_id"], "deny", "only the sentinel was sent");
}

/// Review Focus 5, half two: once `Fired` is out, cancel is refused.
#[tokio::test]
async fn a_fired_countdown_cannot_be_cancelled() {
    let (f, _c, ib) = setup_with(held()).await;
    let mut rx = ib.action_outcomes();
    let id = ib.pick("m1/a1", ANSWER_REQ, "allow", 1).unwrap();
    ib.expire_countdowns_for_test();
    assert_eq!(next_outcome(&mut rx, &id).await, ActionOutcome::Fired);
    assert!(!ib.cancel(&id), "the countdown ended");
    assert_eq!(answer_frame(&f).await["option_id"], "allow");
}

#[tokio::test]
async fn actions_work_with_no_outcome_subscriber() {
    let (f, _c, ib) = setup_with(held()).await;
    ib.pick("m1/a1", ANSWER_REQ, "allow", 1).unwrap();
    ib.expire_countdowns_for_test();
    assert_eq!(answer_frame(&f).await["option_id"], "allow");
}

#[tokio::test]
async fn a_slow_subscriber_is_told_it_lagged_and_the_stream_goes_on() {
    let (_f, _c, ib) = setup_with(held()).await;
    let mut rx = ib.action_outcomes();
    for _ in 0..300 {
        let id = ib.pick("m1/a1", ANSWER_REQ, "allow", 1).unwrap();
        assert!(ib.cancel(&id));
    }
    assert!(matches!(rx.recv().await, Err(tokio::sync::broadcast::error::RecvError::Lagged(_))));
    let id = ib.pick("m1/a1", ANSWER_REQ, "allow", 1).unwrap();
    assert!(ib.cancel(&id));
    // The queue is still full of old events, so the new one may push more out
    // before it is read: more `Lagged` is fine, the stream must still reach it.
    let outcome = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match rx.recv().await {
                Ok(e) if e.action_id == id => return e.outcome,
                Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                Err(e) => panic!("the outcome stream closed: {e}"),
            }
        }
    })
    .await
    .expect("the stream goes on after a lag");
    assert_eq!(outcome, ActionOutcome::Cancelled);
}

/// B1: with `rebuild` held across a reconnect, the stamped view keeps the
/// stamps of the cards it shows; a step planned on it is then refused by
/// the live connection. Released, both move together.
#[tokio::test]
async fn the_stamped_view_never_pairs_new_stamps_with_old_cards() {
    let (f, c, ib) = setup().await;
    let before = ib.stamped_view();
    assert_eq!(before.stamps.get("m1").copied(), ib.conn_stamp("m1"));
    ib.hold_rebuild_for_test(true);
    c.close(4408).await;
    let c2 = f.next_connection().await;
    c2.send(serde_json::json!({"type":"snapshot","epoch":"e1","seq":1,"agents":[pending_agent()]})).await;
    tokio::time::timeout(Duration::from_secs(5), async {
        while ib.conn_stamp("m1") == before.stamps.get("m1").copied() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the live connection moved on");
    let held = ib.stamped_view();
    assert_eq!(held, before, "stamps stay with the cards they were published with");
    let planned = Guard {
        conn: held.stamps["m1"],
        agent_id: "a1".into(),
        request: Some((ANSWER_REQ.into(), 1)),
        incarnation: None,
        named_send_only: false,
    };
    assert_eq!(ib.pick_guarded("m1/a1", "allow", &planned), Err(PickError::ConnectionChanged));
    ib.hold_rebuild_for_test(false);
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let now = ib.stamped_view();
            if now.stamps.get("m1").copied() == ib.conn_stamp("m1") && now.view.cards.iter().any(|c| c.answerable) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("released: view and stamps move together");
}

#[tokio::test]
async fn the_stamped_view_carries_the_idle_cards_the_view_hides() {
    let (_f, c, ib) = setup().await;
    let mut idle = working_agent("a3");
    idle["state"] = "idle".into();
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":2,"agent":idle})).await;
    tokio::time::timeout(Duration::from_secs(5), async {
        while !ib.stamped_view().hidden_idle_cards.iter().any(|c| c.key == "m1/a3") {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the hidden idle card");
    assert!(!ib.view().borrow().cards.iter().any(|c| c.key == "m1/a3"), "the panel still hides it");
}

/// B2: the full guard. Connection, request appearing, disappearing and
/// changing revision are each refused; the current guard passes.
#[tokio::test]
async fn guarded_operations_check_connection_agent_and_request() {
    let (f, c, ib) = setup_with(held()).await;
    // The connection changed.
    let old = guard_for(&ib, "m1/a1");
    c.close(4408).await;
    let c = f.next_connection().await;
    c.send(serde_json::json!({"type":"snapshot","epoch":"e1","seq":1,"agents":[pending_agent(), working_agent("a2")]})).await;
    tokio::time::timeout(Duration::from_secs(5), async {
        while ib.conn_stamp("m1") == Some(old.conn) || ib.view().borrow().cards.len() < 2 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("reconnected");
    assert_eq!(ib.pick_guarded("m1/a1", "allow", &old), Err(PickError::ConnectionChanged));
    // A request appeared on an agent planned without one.
    let quiet = guard_for(&ib, "m1/a2");
    assert_eq!(quiet.request, None);
    let mut busy = pending_agent();
    busy["id"] = "a2".into();
    busy["pending"]["id"] = "r9".into();
    busy["pending"]["agent_id"] = "a2".into();
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":2,"agent":busy})).await;
    view_until(&ib, "a2 needs you", |v| v.cards.iter().any(|c| c.key == "m1/a2" && c.agent.pending.is_some())).await;
    assert_eq!(ib.reply_guarded("m1/a2", "go on".into(), &quiet), Err(PickError::StaleRequest));
    // The revision changed.
    let planned = guard_for(&ib, "m1/a1");
    let mut bumped = pending_agent();
    bumped["pending"]["revision"] = serde_json::json!(2);
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":3,"agent":bumped})).await;
    view_until(&ib, "revision 2", |v| v.cards.iter().any(|c| c.agent.pending.as_ref().is_some_and(|p| p.revision == 2))).await;
    assert_eq!(ib.pick_guarded("m1/a1", "allow", &planned), Err(PickError::StaleRequest));
    assert_eq!(ib.answer_text_guarded("m1/a1", "x".into(), &planned), Err(PickError::StaleRequest));
    // The request disappeared.
    let planned = guard_for(&ib, "m1/a1");
    let mut gone = pending_agent();
    gone["pending"] = Value::Null;
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":4,"agent":gone})).await;
    view_until(&ib, "answered", |v| v.cards.iter().any(|c| c.key == "m1/a1" && c.agent.pending.is_none())).await;
    assert_eq!(ib.pick_guarded("m1/a1", "allow", &planned), Err(PickError::StaleRequest));
    assert!(ib.view().borrow().actions.is_empty());
    // The current guard passes.
    let now = guard_for(&ib, "m1/a2");
    ib.pick_guarded("m1/a2", "allow", &now).unwrap();
}

/// D7 at the client: a guarded send reaches an idle agent the panel hides
/// (no published card); the keyboard path still needs a card on screen.
#[tokio::test]
async fn a_guarded_send_reaches_a_hidden_idle_agent() {
    let (f, c, ib) = setup().await;
    let mut idle = working_agent("a3");
    idle["state"] = "idle".into();
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":2,"agent":idle})).await;
    tokio::time::timeout(Duration::from_secs(5), async {
        while !ib.stamped_view().hidden_idle_cards.iter().any(|c| c.key == "m1/a3") {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the hidden idle card");
    assert_eq!(ib.reply("m1/a3", "x".into()), Err(PickError::UnknownCard), "keyboard path unchanged");
    // Only a send that named it while it was out of view reaches it (D7).
    let unnamed = Guard { conn: ib.conn_stamp("m1").unwrap(), agent_id: "a3".into(), request: None, incarnation: None, named_send_only: false };
    assert_eq!(ib.reply_guarded("m1/a3", "rebase".into(), &unnamed), Err(PickError::Hidden));
    let guard = Guard { named_send_only: true, ..unnamed };
    ib.reply_guarded("m1/a3", "rebase".into(), &guard).unwrap();
    ib.expire_countdowns_for_test();
    let sent = frame_of_type(&f, "agent.send").await;
    assert_eq!((sent["agent_id"].as_str(), sent["text"].as_str()), (Some("a3"), Some("rebase")));
}

/// The frozen plan passed its identity guard, but the user hid the agent
/// while the step waited for Confirm. Every guarded operation checks the
/// live settings under the action lock and sends nothing (final review B1).
#[tokio::test]
async fn a_guarded_step_on_a_subagent_hidden_since_the_freeze_is_refused() {
    let (f, c, ib) = setup_with(held()).await;
    ib.set_show_subagents(true).unwrap();
    let mut sub = subagent_agent();
    sub["can_send"] = true.into();
    sub["pending"]["free_text"] = true.into();
    c.send(serde_json::json!({"type":"snapshot","epoch":"e1","seq":2,"agents":[pending_agent(), sub]})).await;
    view_until(&ib, "subagent shown", |v| v.cards.len() == 2).await;
    let frozen = guard_for(&ib, "m1/a2");
    // Keep the published card, so only the live check can refuse.
    ib.hold_rebuild_for_test(true);
    ib.set_show_subagents(false).unwrap();
    assert_eq!(ib.pick_guarded("m1/a2", "allow", &frozen), Err(PickError::Hidden));
    assert_eq!(ib.answer_text_guarded("m1/a2", "SECRET".into(), &frozen), Err(PickError::Hidden));
    let named = Guard { named_send_only: true, ..frozen.clone() };
    assert_eq!(ib.reply_guarded("m1/a2", "go on".into(), &named), Err(PickError::Hidden), "D7 does not reach a hidden subagent");
    ib.hold_rebuild_for_test(false);
    expire_expecting_no_send(&ib).await;
    let ops = f.received().iter().filter(|v| v["type"] == "request.answer" || v["type"] == "agent.send").count();
    assert_eq!(ops, 0, "no daemon operation");
}

#[tokio::test]
async fn a_guarded_send_to_a_hook_only_agent_hidden_since_the_freeze_is_refused() {
    let (f, c, ib) = setup_with(held()).await;
    ib.set_show_hook_only(true).unwrap();
    let mut quiet = quiet_hook_only_agent();
    quiet["can_send"] = true.into();
    c.send(serde_json::json!({"type":"snapshot","epoch":"e1","seq":2,"agents":[pending_agent(), quiet]})).await;
    view_until(&ib, "hook-only shown", |v| v.cards.iter().any(|c| c.key == "m1/a3")).await;
    let frozen = guard_for(&ib, "m1/a3");
    ib.hold_rebuild_for_test(true);
    ib.set_show_hook_only(false).unwrap();
    assert_eq!(ib.reply_guarded("m1/a3", "go on".into(), &frozen), Err(PickError::Hidden));
    let named = Guard { named_send_only: true, ..frozen };
    assert_eq!(ib.reply_guarded("m1/a3", "go on".into(), &named), Err(PickError::Hidden), "D7 covers idle agents only");
    ib.hold_rebuild_for_test(false);
    expire_expecting_no_send(&ib).await;
    assert!(!f.received().iter().any(|v| v["type"] == "agent.send"), "no daemon operation");
}

#[test]
fn debug_output_shows_text_lengths_only() {
    use acd_client::actions::{ActionKind, TextSemantics};
    use acd_client::commands::{Command, Outcome};
    let shown = [
        format!("{:?}", Command::Send { agent_id: "a".into(), text: "SECRET-1".into(), incarnation: None }),
        format!("{:?}", Command::AnswerText { request_id: "r".into(), revision: 1, text: "SECRET-2".into() }),
        format!("{:?}", Outcome::Failed { code: acd_protocol::ErrorCode::BadRequest, message: "SECRET-3".into() }),
        format!("{:?}", ActionKind::Reply { text: "SECRET-4".into(), incarnation: None }),
    ];
    for s in shown {
        assert!(!s.contains("SECRET"), "{s}");
    }
    let req: acd_protocol::Request = serde_json::from_value(pending_agent()["pending"].clone()).unwrap();
    assert!(!format!("{:?}", TextSemantics::of(&req, "SECRET-5")).contains("SECRET"));
}

/// B5 through the real transport: a daemon error frame's message never
/// reaches the logs. Current-thread runtime: `set_default` is per thread.
#[tokio::test(flavor = "current_thread")]
async fn daemon_error_messages_never_reach_the_logs() {
    use std::sync::Mutex as StdMutex;
    #[derive(Clone, Default)]
    struct Buffer(Arc<StdMutex<Vec<u8>>>);
    impl std::io::Write for Buffer {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let buffer = Buffer::default();
    let writer = buffer.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);
    let (f, c, ib) = setup().await;
    c.send(serde_json::json!({"type":"error","code":"bad_request","message":"SECRET-DAEMON echo of run the tests"})).await;
    let mut rx = ib.action_outcomes();
    let id = ib.reply("m1/a1", "SECRET-REPLY".into()).unwrap();
    ib.expire_countdowns_for_test();
    assert_eq!(next_outcome(&mut rx, &id).await, ActionOutcome::Fired);
    let sent = frame_of_type(&f, "agent.send").await;
    c.send(serde_json::json!({"type":"result","id":sent["id"],"ok":false,"error":{"code":"agent_busy","message":"SECRET-RESULT"}})).await;
    next_outcome(&mut rx, &id).await;
    let logs = String::from_utf8(buffer.0.lock().unwrap().clone()).unwrap();
    assert!(logs.contains("daemon error"), "the capture works: {logs}");
    assert!(!logs.contains("SECRET"), "{logs}");
}

/// F3: a countdown's reply text must not leak through the derived `Debug`
/// of the views and actions that carry it.
#[tokio::test]
async fn debug_of_views_with_a_running_countdown_hides_the_text() {
    let (_f, _c, ib) = setup_with(held()).await;
    ib.reply("m1/a1", "SECRET-REPLY typed by the user".into()).unwrap();
    view_until(&ib, "countdown shown", |v| v.actions.len() == 1).await;
    let stamped = ib.stamped_view();
    assert_eq!(stamped.view.actions.len(), 1);
    let shown = [
        format!("{:?}", stamped.view.actions[0]),
        format!("{:?}", stamped.view),
        format!("{:?}", stamped),
        format!("{:?}", ib.view().borrow().cards),
    ];
    for s in &shown {
        assert!(!s.contains("SECRET"), "{s}");
    }
    assert!(shown[0].contains("detail_bytes"), "{}", shown[0]);
}


fn hook_only_agent() -> Value {
    let mut a = pending_agent();
    a["id"] = "a3".into();
    a["title"] = "hooked".into();
    a["source"] = "hooks".into();
    a["can_send"] = false.into();
    a["pending"]["id"] = "r3".into();
    a["pending"]["agent_id"] = "a3".into();
    a
}

fn quiet_hook_only_agent() -> Value {
    let mut a = hook_only_agent();
    a["state"] = "working".into();
    a["pending"] = Value::Null;
    a
}

#[tokio::test]
async fn hook_only_agents_show_with_a_request_and_notify_as_before() {
    let (_f, c, ib) = setup().await;
    let mut events = ib.events();
    let mut quiet = quiet_hook_only_agent();
    quiet["id"] = "a4".into();
    c.send(serde_json::json!({"type":"snapshot","epoch":"e1","seq":2,"agents":[pending_agent(), quiet, quiet_hook_only_agent()]}))
        .await;
    view_until(&ib, "quiet hook-only hidden", |v| {
        v.cards.len() == 1 && v.cards[0].agent.id == "a1" && v.tray.needs_you == 1
    })
    .await;
    assert!(!ib.view().borrow().show_hook_only);
    // A request on a hook-only agent shows and notifies.
    // The daemon sends request.opened before the agent update.
    c.send(serde_json::json!({"type":"request.opened","epoch":"e1","seq":3,"request":hook_only_agent()["pending"]}))
        .await;
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":4,"agent":hook_only_agent()}))
        .await;
    view_until(&ib, "hook-only request shown", |v| {
        v.cards.iter().any(|c| c.agent.id == "a3" && c.answerable) && v.tray.needs_you == 2
    })
    .await;
    let mut notified = false;
    while let Ok(e) = events.try_recv() {
        notified |= matches!(e, InboxEvent::RequestOpened { ref request_id, .. } if request_id == "r3");
    }
    assert!(notified, "the hook-only request notified");
    // Once it resolves the card goes away again.
    let mut quiet_again = quiet_hook_only_agent();
    quiet_again["id"] = "a3".into();
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":5,"agent":quiet_again}))
        .await;
    view_until(&ib, "hidden again", |v| v.cards.len() == 1 && v.tray.needs_you == 1).await;
    ib.set_show_hook_only(true).unwrap();
    view_until(&ib, "all shown", |v| v.show_hook_only && v.cards.len() == 3).await;
}

#[tokio::test]
async fn hook_only_receipt_stays_visible_until_it_expires() {
    for (state, group) in [("done", CardGroup::Done), ("working", CardGroup::Working), ("idle", CardGroup::Idle)] {
        let (f, c, ib) = setup().await;
        c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":2,"agent":hook_only_agent()})).await;
        view_until(&ib, "hook permission", |v| v.cards.iter().any(|c| c.key == "m1/a3" && c.answerable)).await;
        ib.pick("m1/a3", "r3", "allow", 1).unwrap();
        ib.expire_countdowns_for_test();
        let frame = answer_frame(&f).await;
        c.send(serde_json::json!({"type":"request.resolved","epoch":"e1","seq":3,"request_id":"r3",
            "agent_id":"a3","by":"inbox","option_id":"allow","answer_id":frame["id"]})).await;
        let mut quiet = quiet_hook_only_agent();
        quiet["state"] = state.into();
        c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":4,"agent":quiet})).await;
        view_until(&ib, "hook receipt", |v| v.cards.iter().any(|c| {
            c.key == "m1/a3" && c.group == group && !c.answerable && !c.can_reply
                && c.notice.as_ref().is_some_and(|n| n.text == NOTICE_CONFIRMED)
        })).await;
        ib.expire_notices_for_test();
        view_until(&ib, "receipt expired", |v| !v.cards.iter().any(|c| c.key == "m1/a3")).await;
    }
}

#[tokio::test]
async fn show_hook_only_is_remembered() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("settings.json");
    let ib = empty_inbox(Arc::new(MemorySecrets::default()), Some(path.clone()));
    assert!(!Settings::load_or_init(&path).unwrap().show_hook_only);
    ib.set_show_hook_only(true).unwrap();
    assert!(Settings::load_or_init(&path).unwrap().show_hook_only);
    assert!(ib.settings().show_hook_only);
}

#[tokio::test]
async fn a_countdown_keeps_a_hook_only_card_visible_after_its_request_resolves() {
    let (_f, c, ib) = setup().await;
    let mut hooked = hook_only_agent();
    hooked["can_send"] = true.into(); // only so a reply countdown can run
    c.send(serde_json::json!({"type":"snapshot","epoch":"e1","seq":2,"agents":[hooked]}))
        .await;
    view_until(&ib, "hook-only card", |v| v.cards.iter().any(|c| c.key == "m1/a3")).await;
    ib.reply("m1/a3", "next".into()).unwrap();
    view_until(&ib, "counting", |v| v.actions.len() == 1).await;
    let mut quiet = quiet_hook_only_agent();
    quiet["id"] = "a3".into();
    quiet["can_send"] = true.into();
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":3,"agent":quiet}))
        .await;
    view_until(&ib, "quiet agent applied", |v| v.cards.iter().any(|c| c.key == "m1/a3" && c.agent.pending.is_none())).await;
    let v = ib.view().borrow().clone();
    assert_eq!(v.actions.len(), 1, "the countdown is still running");
    assert!(
        v.cards.iter().any(|c| c.key == "m1/a3" && c.action.is_some()),
        "the card stays while the countdown runs"
    );
}

#[tokio::test]
async fn turning_hook_only_off_cancels_countdowns_on_quiet_hook_only_cards() {
    let (f, c, ib) = setup().await;
    ib.set_show_hook_only(true).unwrap();
    let mut quiet = quiet_hook_only_agent();
    quiet["can_send"] = true.into(); // only so a reply countdown can run
    c.send(serde_json::json!({"type":"snapshot","epoch":"e1","seq":2,"agents":[pending_agent(), quiet]}))
        .await;
    view_until(&ib, "both shown", |v| v.cards.len() == 2).await;
    ib.reply("m1/a3", "next".into()).unwrap();
    view_until(&ib, "counting", |v| v.actions.len() == 1).await;
    ib.set_show_hook_only(false).unwrap();
    assert!(!ib.escape(), "no hidden action is left for Esc");
    view_until(&ib, "no actions", |v| v.actions.is_empty() && v.cards.len() == 1).await;
    expire_expecting_no_send(&ib).await;
    assert_eq!(
        f.received().iter().filter(|v| v["type"] == "agent.send").count(),
        0,
        "the hidden countdown never fired"
    );
}

#[tokio::test]
async fn a_pending_hook_only_countdown_survives_turning_the_setting_off() {
    let (f, c, ib) = setup().await;
    ib.set_show_hook_only(true).unwrap();
    c.send(serde_json::json!({"type":"snapshot","epoch":"e1","seq":2,"agents":[hook_only_agent()]}))
        .await;
    view_until(&ib, "hook-only card", |v| v.cards.iter().any(|c| c.key == "m1/a3")).await;
    ib.pick("m1/a3", "r3", "allow", 1).unwrap();
    view_until(&ib, "counting", |v| v.actions.len() == 1).await;
    ib.set_show_hook_only(false).unwrap();
    view_until(&ib, "card kept", |v| {
        v.actions.len() == 1 && v.cards.iter().any(|c| c.key == "m1/a3")
    })
    .await;
    ib.expire_countdowns_for_test();
    received_at_least(&f, "request.answer", 1).await;
    assert_eq!(answers(&f), 1, "the countdown still fired");
}

#[tokio::test]
async fn a_hook_only_subagent_request_stays_hidden_and_silent() {
    let (_f, c, ib) = setup().await;
    let mut events = ib.events();
    let mut sub = hook_only_agent();
    sub["role"] = "subagent".into();
    let mut visible = pending_agent();
    visible["title"] = "after-snapshot".into();
    c.send(serde_json::json!({"type":"snapshot","epoch":"e1","seq":2,"agents":[visible, sub.clone()]}))
        .await;
    c.send(serde_json::json!({"type":"request.opened","epoch":"e1","seq":3,"request":sub["pending"]}))
        .await;
    let mut sentinel = pending_agent()["pending"].clone();
    sentinel["id"] = "r9".into();
    c.send(serde_json::json!({"type":"request.opened","epoch":"e1","seq":4,"request":sentinel})).await;
    // Both frames are processed once the sentinel's event arrives; the
    // hidden subagent's request sent none before it.
    assert_eq!(next_opened_id(&mut events).await, "r9");
    view_until(&ib, "snapshot applied", |v| v.cards.iter().any(|c| c.agent.title == "after-snapshot")).await;
    let v = ib.view().borrow().clone();
    assert_eq!(v.cards.len(), 1);
    assert_eq!(v.tray.needs_you, 1);
}

/// Merge check: the hook-only drop path ends a countdown with exactly one
/// terminal outcome, `NotSent { Hidden }`. Rebuild is held so the request
/// going away is not turned into `AnsweredElsewhere` first.
#[tokio::test]
async fn hiding_hook_only_agents_reports_hidden_for_their_countdowns() {
    let (_f, c, ib) = setup_with(held()).await;
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":2,"agent":hook_only_agent()})).await;
    view_until(&ib, "hook-only card with a request", |v| v.cards.iter().any(|c| c.key == "m1/a3")).await;
    let mut rx = ib.action_outcomes();
    let id = ib.pick("m1/a3", "r3", "allow", 1).unwrap();
    ib.hold_rebuild_for_test(true);
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":3,"agent":quiet_hook_only_agent()})).await;
    // Retry until the machine state has the quiet agent; each early try drops nothing.
    let outcome = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            ib.set_show_hook_only(false).unwrap();
            if let Ok(e) = rx.try_recv() {
                assert_eq!(e.action_id, id);
                return e.outcome;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the countdown was dropped");
    assert_eq!(outcome, ActionOutcome::NotSent { reason: NotSentReason::Hidden });
    assert!(!ib.cancel(&id), "one terminal outcome only");
    assert!(rx.try_recv().is_err());
}

#[tokio::test]
async fn the_stamped_view_applies_the_hook_only_filter_like_the_published_view() {
    let (_f, c, ib) = setup().await;
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":2,"agent":quiet_hook_only_agent()})).await;
    let mut visible = pending_agent();
    visible["title"] = "after-quiet".into();
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":3,"agent":visible})).await;
    view_until(&ib, "both updates applied", |v| v.cards.iter().any(|c| c.agent.title == "after-quiet")).await;
    ib.set_show_hook_only(false).unwrap();
    ib.sync_for_test().await;
    let stamped = ib.stamped_view();
    assert!(!stamped.view.cards.iter().any(|c| c.key == "m1/a3"));
    assert!(!stamped.hidden_idle_cards.iter().any(|c| c.key == "m1/a3"));
    assert_eq!(stamped.view, *ib.view().borrow());
    ib.set_show_hook_only(true).unwrap();
    view_until(&ib, "shown", |v| v.cards.iter().any(|c| c.key == "m1/a3")).await;
    assert_eq!(ib.stamped_view().view, *ib.view().borrow());
}

fn second_pending_agent() -> Value {
    let mut a = pending_agent();
    a["id"] = "a2".into();
    a["pending"]["id"] = "r2".into();
    a["pending"]["agent_id"] = "a2".into();
    a
}

/// Two answerable cards, `m1/a1` (request `r1`) and `m1/a2` (request `r2`).
async fn setup_two(timing: acd_client::Timing) -> (FakeServer, FakeConn, Arc<Inbox>) {
    let (f, c, ib) = setup_with(timing).await;
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":2,"agent":second_pending_agent()}))
        .await;
    view_until(&ib, "two answerable cards", |v| v.cards.iter().filter(|c| c.answerable).count() == 2).await;
    (f, c, ib)
}

/// Starts and cancels a sentinel action on `m1/a2`, then reads outcomes up
/// to the sentinel's: none of them may belong to `id`.
async fn no_more_outcomes_for(ib: &Arc<Inbox>, rx: &mut tokio::sync::broadcast::Receiver<ActionEvent>, id: &str) {
    let sentinel = ib.pick("m1/a2", "r2", "deny", 1).unwrap();
    assert!(ib.cancel(&sentinel));
    loop {
        let e = tokio::time::timeout(Duration::from_secs(5), rx.recv()).await.unwrap().unwrap();
        assert_ne!(e.action_id, id, "a second outcome for one action: {:?}", e.outcome);
        if e.action_id == sentinel {
            return;
        }
    }
}

async fn deliver(f: &FakeServer, c: &FakeConn) {
    let frame = answer_frame(f).await;
    c.send(serde_json::json!({"type":"result","id":frame["id"],"ok":true,"outcome":"delivered"})).await;
}

#[tokio::test]
async fn escape_owned_cancels_only_that_owners_newest() {
    let (_f, _c, ib) = setup_two(held()).await;
    let mut rx = ib.action_outcomes();
    let (one, two) = (ActionOwner(1), ActionOwner(2));
    let a = ib.pick_owned(one, "m1/a1", ANSWER_REQ, "allow", 1).unwrap();
    let b = ib.pick_owned(two, "m1/a2", "r2", "allow", 1).unwrap();
    assert!(ib.escape_owned(one));
    assert_eq!(next_outcome(&mut rx, &a).await, ActionOutcome::Cancelled);
    assert!(!ib.escape_owned(one), "owner one has nothing left; two's countdown is not one's");
    view_until(&ib, "one countdown left", |v| v.actions.len() == 1 && v.actions[0].id == b).await;
    assert!(ib.cancel(&b), "a card's cancel control cancels any owner's action");
    assert_eq!(next_outcome(&mut rx, &b).await, ActionOutcome::Cancelled);
}

#[tokio::test]
async fn cancel_owned_ends_every_countdown_of_that_owner_and_nothing_fires() {
    let (f, _c, ib) = setup_two(held()).await;
    let mut rx = ib.action_outcomes();
    let a = ib.pick_owned(ActionOwner(7), "m1/a1", ANSWER_REQ, "allow", 1).unwrap();
    let b = ib.pick_owned(ActionOwner(7), "m1/a2", "r2", "deny", 1).unwrap();
    assert_eq!(ib.cancel_owned(ActionOwner(7)), 2);
    assert_eq!(ib.cancel_owned(ActionOwner(7)), 0);
    assert_eq!(next_outcome(&mut rx, &a).await, ActionOutcome::Cancelled);
    assert_eq!(next_outcome(&mut rx, &b).await, ActionOutcome::Cancelled);
    expire_expecting_no_send(&ib).await;
    view_until(&ib, "no countdowns", |v| v.actions.is_empty()).await;
    assert_eq!(answers(&f), 0);
}

#[tokio::test]
async fn escape_without_an_owner_still_takes_the_newest_of_any_owner() {
    let (_f, _c, ib) = setup_two(held()).await;
    ib.pick_owned(ActionOwner(1), "m1/a1", ANSWER_REQ, "allow", 1).unwrap();
    let newest = ib.pick_owned(ActionOwner(2), "m1/a2", "r2", "allow", 1).unwrap();
    let mut rx = ib.action_outcomes();
    assert!(ib.escape());
    assert_eq!(next_outcome(&mut rx, &newest).await, ActionOutcome::Cancelled);
}

#[tokio::test]
async fn outcomes_name_the_card() {
    let (_f, _c, ib) = setup_with(held()).await;
    let mut rx = ib.action_outcomes();
    let id = ib.pick("m1/a1", ANSWER_REQ, "allow", 1).unwrap();
    assert!(ib.cancel(&id));
    let event = rx.recv().await.unwrap();
    assert_eq!((event.action_id.as_str(), event.card_key.as_str()), (id.as_str(), "m1/a1"));
}

#[tokio::test]
async fn escape_owned_before_expiry_cancels_once_and_sends_nothing() {
    let (f, _c, ib) = setup_two(held()).await;
    let mut rx = ib.action_outcomes();
    let owner = ActionOwner(3);
    let id = ib.pick_owned(owner, "m1/a1", ANSWER_REQ, "allow", 1).unwrap();
    assert!(ib.escape_owned(owner));
    expire_expecting_no_send(&ib).await;
    assert_eq!(next_outcome(&mut rx, &id).await, ActionOutcome::Cancelled);
    no_more_outcomes_for(&ib, &mut rx, &id).await;
    assert_eq!(answers(&f), 0);
}

#[tokio::test]
async fn escape_owned_after_expiry_is_refused_and_the_send_ends_once() {
    let (f, c, ib) = setup_two(held()).await;
    let mut rx = ib.action_outcomes();
    let owner = ActionOwner(3);
    let id = ib.pick_owned(owner, "m1/a1", ANSWER_REQ, "allow", 1).unwrap();
    ib.expire_countdowns_for_test();
    assert_eq!(next_outcome(&mut rx, &id).await, ActionOutcome::Fired);
    assert!(!ib.escape_owned(owner), "too late once fired");
    deliver(&f, &c).await;
    assert_eq!(next_outcome(&mut rx, &id).await, ActionOutcome::Delivered);
    no_more_outcomes_for(&ib, &mut rx, &id).await;
}

#[tokio::test]
async fn cancel_owned_before_expiry_cancels_once_and_sends_nothing() {
    let (f, _c, ib) = setup_two(held()).await;
    let mut rx = ib.action_outcomes();
    let owner = ActionOwner(4);
    let id = ib.pick_owned(owner, "m1/a1", ANSWER_REQ, "allow", 1).unwrap();
    assert_eq!(ib.cancel_owned(owner), 1);
    expire_expecting_no_send(&ib).await;
    assert_eq!(next_outcome(&mut rx, &id).await, ActionOutcome::Cancelled);
    no_more_outcomes_for(&ib, &mut rx, &id).await;
    assert_eq!(answers(&f), 0);
}

#[tokio::test]
async fn cancel_owned_after_expiry_cancels_nothing_and_the_send_ends_once() {
    let (f, c, ib) = setup_two(held()).await;
    let mut rx = ib.action_outcomes();
    let owner = ActionOwner(4);
    let id = ib.pick_owned(owner, "m1/a1", ANSWER_REQ, "allow", 1).unwrap();
    ib.expire_countdowns_for_test();
    assert_eq!(next_outcome(&mut rx, &id).await, ActionOutcome::Fired);
    assert_eq!(ib.cancel_owned(owner), 0, "a disconnect after the countdown cannot stop it");
    deliver(&f, &c).await;
    assert_eq!(next_outcome(&mut rx, &id).await, ActionOutcome::Delivered);
    no_more_outcomes_for(&ib, &mut rx, &id).await;
}

/// A secret store whose reads, writes or deletes wait while held, as a
/// keyring prompt does.
#[derive(Default)]
struct Gate {
    inner: MemorySecrets,
    hold_get: AtomicBool,
    hold_set: AtomicBool,
    hold_delete: AtomicBool,
    entered: AtomicUsize,
}

/// Holds one of the gate's operations until dropped, panics included.
struct Hold<'a>(&'a AtomicBool);

impl Drop for Hold<'_> {
    fn drop(&mut self) {
        self.0.store(false, SeqCst);
    }
}

impl Gate {
    fn hold<'a>(&'a self, which: &'a AtomicBool) -> Hold<'a> {
        which.store(true, SeqCst);
        Hold(which)
    }
    fn wait(&self, hold: &AtomicBool) {
        if hold.load(SeqCst) {
            self.entered.fetch_add(1, SeqCst);
            while hold.load(SeqCst) {
                std::thread::yield_now();
            }
        }
    }
}

impl SecretStore for Gate {
    fn get(&self, key: &str) -> Result<Option<String>, SecretError> {
        self.wait(&self.hold_get);
        self.inner.get(key)
    }
    fn set(&self, key: &str, value: &str) -> Result<(), SecretError> {
        self.wait(&self.hold_set);
        self.inner.set(key, value)
    }
    fn delete(&self, key: &str) -> Result<(), SecretError> {
        self.wait(&self.hold_delete);
        self.inner.delete(key)
    }
}

/// Polls `cond` (no fixed sleep) for up to 5 s.
async fn until(what: &str, cond: impl Fn() -> bool) {
    tokio::time::timeout(Duration::from_secs(5), async {
        while !cond() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for {what}"));
}

fn box_secret(f: &FakeServer) -> String {
    MachineSecret { token: common::TOKEN.into(), pin: f.pin() }.to_json()
}

fn box_settings(f: &FakeServer) -> Settings {
    Settings {
        client_id: settings_client_id().into(),
        hotkey: DEFAULT_HOTKEY.into(),
        hotkey_migrated: true,
        show_idle: false,
        show_subagents: false,
        show_hook_only: false,
        machines: vec![MachineEntry {
            key: "m1".into(),
            name: "Box".into(),
            endpoint: EndpointConfig::Tcp { host: "127.0.0.1".into(), port: f.port() },
        }],
    }
}

fn options(timing: acd_client::Timing) -> InboxOptions {
    InboxOptions { timing, settings_path: None, client_name: "t".into(), client_version: "0".into() }
}

/// `setup_with` over a `Gate` store, optionally with a settings file.
async fn setup_gated(
    timing: acd_client::Timing,
    settings_path: Option<std::path::PathBuf>,
) -> (FakeServer, FakeConn, Arc<Inbox>, Arc<Gate>) {
    let f = FakeServer::start(common::TOKEN, Identity::Paired).await;
    let gate = Arc::new(Gate::default());
    gate.inner.set("m1", &box_secret(&f)).unwrap();
    let ib = Inbox::new(box_settings(&f), gate.clone(), InboxOptions { settings_path, ..options(timing) });
    ib.start();
    let c = f.next_connection().await;
    c.send(serde_json::json!({"type":"snapshot","epoch":"e1","seq":1,"agents":[pending_agent()]})).await;
    view_until(&ib, "answerable", |v| v.cards.iter().any(|c| c.answerable)).await;
    (f, c, ib, gate)
}

/// A pairing line for a second machine on the fake daemon's port.
fn localhost_line(f: &FakeServer) -> String {
    format!("acd://localhost:{}?pin={}#{}", f.port(), f.pin(), common::TOKEN)
}

/// The same machine as `m1`, re-paired.
fn m1_line(f: &FakeServer) -> String {
    format!("acd://127.0.0.1:{}?pin={}#{}", f.port(), f.pin(), common::TOKEN)
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    tokio::time::timeout(Duration::from_secs(2), tokio::task::spawn_blocking(f))
        .await
        .expect("the call waited for the secret store")
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_blocked_secret_write_never_stops_a_cancel_or_a_listing() {
    let (f, c, ib, gate) = setup_gated(held(), None).await;
    ib.set_show_idle(true).unwrap();
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":2,"agent":idle_with_incarnation("i1")})).await;
    view_until(&ib, "idle reply", |v| v.cards.iter().any(|c| c.key == "m1/a1#i1" && c.can_reply)).await;
    let id = ib.reply("m1/a1#i1", "next step".into()).unwrap();
    let pairing = {
        let _hold = gate.hold(&gate.hold_set);
        let pairing = {
            let (ib, line) = (ib.clone(), localhost_line(&f));
            tokio::task::spawn_blocking(move || ib.pair_machine(&line).map(|e| e.key))
        };
        until("the secret write", || gate.entered.load(SeqCst) == 1).await;
        let ib2 = ib.clone();
        let error = blocking(move || ib2.set_show_idle(false)).await.unwrap_err();
        assert!(error.contains("Nothing was hidden"));
        assert!(ib.settings().show_idle, "a refused hide leaves the view unchanged");
        let ib2 = ib.clone();
        assert!(blocking(move || ib2.cancel(&id)).await);
        let ib2 = ib.clone();
        assert_eq!(blocking(move || ib2.machines().len()).await, 1, "not committed before its secret is stored");
        pairing
    };
    assert!(pairing.await.unwrap().is_ok());
    assert_eq!(ib.settings().machines.len(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_countdown_fires_while_a_secret_write_is_blocked() {
    let (f, _c, ib, gate) = setup_gated(common::fast(), None).await;
    let pairing = {
        let _hold = gate.hold(&gate.hold_set);
        let pairing = {
            let (ib, line) = (ib.clone(), localhost_line(&f));
            tokio::task::spawn_blocking(move || ib.pair_machine(&line).map(|e| e.key))
        };
        until("the secret write", || gate.entered.load(SeqCst) == 1).await;
        ib.pick("m1/a1", ANSWER_REQ, "allow", 1).unwrap();
        answer_frame(&f).await;
        pairing
    };
    pairing.await.unwrap().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_blocked_secret_read_during_removal_never_stops_a_cancel() {
    let (_f, _c, ib, gate) = setup_gated(held(), None).await;
    let id = ib.pick("m1/a1", ANSWER_REQ, "allow", 1).unwrap();
    let removal = {
        let _hold = gate.hold(&gate.hold_get);
        let removal = {
            let ib = ib.clone();
            tokio::task::spawn_blocking(move || ib.remove_machine_checked("m1"))
        };
        until("the secret read", || gate.entered.load(SeqCst) == 1).await;
        let ib2 = ib.clone();
        assert!(blocking(move || ib2.cancel(&id)).await);
        removal
    };
    removal.await.unwrap().unwrap();
    assert!(ib.settings().machines.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn start_reads_secrets_outside_the_inbox_lock() {
    let f = FakeServer::start(common::TOKEN, Identity::Paired).await;
    let gate = Arc::new(Gate::default());
    gate.inner.set("m1", &box_secret(&f)).unwrap();
    let ib = Inbox::new(box_settings(&f), gate.clone(), options(common::fast()));
    let starting = {
        let _hold = gate.hold(&gate.hold_get);
        let starting = {
            let ib = ib.clone();
            tokio::task::spawn_blocking(move || ib.start())
        };
        until("start's secret read", || gate.entered.load(SeqCst) == 1).await;
        let ib2 = ib.clone();
        assert_eq!(blocking(move || ib2.settings()).await.machines.len(), 1);
        starting
    };
    starting.await.unwrap();
    f.next_connection().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_pairings_of_one_host_leave_one_machine() {
    let f = FakeServer::start(common::TOKEN, Identity::Paired).await;
    let gate = Arc::new(Gate::default());
    let ib = empty_inbox(gate.clone(), None);
    let line = m1_line(&f);
    let (first, second) = {
        let _hold = gate.hold(&gate.hold_set);
        let first = {
            let (ib, line) = (ib.clone(), line.clone());
            tokio::task::spawn_blocking(move || ib.pair_machine(&line).map(|e| e.key))
        };
        until("the first secret write", || gate.entered.load(SeqCst) == 1).await;
        let second = {
            let (ib, line) = (ib.clone(), line.clone());
            tokio::task::spawn_blocking(move || ib.pair_machine(&line).map(|e| e.key))
        };
        until("the second pairing to wait", || ib.edit_waiters_for_test() == 1).await;
        assert_eq!(gate.entered.load(SeqCst), 1, "the second pairing has not reached the store");
        (first, second)
    };
    let (a, b) = (first.await.unwrap().unwrap(), second.await.unwrap().unwrap());
    assert_eq!(a, b, "the second pairing re-pairs the machine the first one added");
    assert_eq!(ib.settings().machines.len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rename_during_a_re_pairing_is_kept() {
    // `rename_machine` validates the key, so this machine needs a UUID key
    // (the shared `m1` fixture key would be rejected).
    const KEY: &str = "00000000-0000-4000-8000-0000000000aa";
    let f = FakeServer::start(common::TOKEN, Identity::Paired).await;
    let gate = Arc::new(Gate::default());
    gate.inner.set(KEY, &box_secret(&f)).unwrap();
    let mut settings = box_settings(&f);
    settings.machines[0].key = KEY.into();
    let ib = Inbox::new(settings, gate.clone(), options(held()));
    let (pairing, rename) = {
        let _hold = gate.hold(&gate.hold_set);
        let pairing = {
            let (ib, line) = (ib.clone(), m1_line(&f));
            tokio::task::spawn_blocking(move || ib.pair_machine(&line).map(|e| e.key))
        };
        until("the re-pairing's secret write", || gate.entered.load(SeqCst) == 1).await;
        let rename = {
            let ib = ib.clone();
            tokio::task::spawn_blocking(move || ib.rename_machine(KEY, "Renamed"))
        };
        until("the rename to wait for the edit lock", || ib.edit_waiters_for_test() == 1).await;
        assert_eq!(ib.settings().machines[0].name, "Box");
        (pairing, rename)
    };
    assert_eq!(pairing.await.unwrap().unwrap(), KEY);
    rename.await.unwrap().unwrap();
    assert_eq!(ib.settings().machines[0].name, "Renamed");
    ib.reconnect_machine(KEY).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_settings_write_during_a_removal_never_brings_the_machine_back() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("settings.json");
    let (_f, _c, ib, gate) = setup_gated(held(), Some(path.clone())).await;
    let (removal, toggle) = {
        let _hold = gate.hold(&gate.hold_delete);
        let removal = {
            let ib = ib.clone();
            tokio::task::spawn_blocking(move || ib.remove_machine_checked("m1"))
        };
        until("the secret delete", || gate.entered.load(SeqCst) == 1).await;
        let toggle = {
            let ib = ib.clone();
            tokio::task::spawn_blocking(move || ib.set_show_subagents(true))
        };
        until("the settings write to wait for the edit lock", || ib.edit_waiters_for_test() == 1).await;
        (removal, toggle)
    };
    removal.await.unwrap().unwrap();
    toggle.await.unwrap().unwrap();
    let saved: Settings = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert!(saved.machines.is_empty(), "the removed machine came back in the file");
    assert!(saved.show_subagents);
    assert_eq!(ib.settings(), saved);
}

/// Records every store call; keys only, never values.
#[derive(Default)]
struct Recording {
    inner: MemorySecrets,
    ops: std::sync::Mutex<Vec<(&'static str, String)>>,
}

impl SecretStore for Recording {
    fn get(&self, key: &str) -> Result<Option<String>, SecretError> {
        self.ops.lock().unwrap().push(("get", key.into()));
        self.inner.get(key)
    }
    fn set(&self, key: &str, value: &str) -> Result<(), SecretError> {
        self.ops.lock().unwrap().push(("set", key.into()));
        self.inner.set(key, value)
    }
    fn delete(&self, key: &str) -> Result<(), SecretError> {
        self.ops.lock().unwrap().push(("delete", key.into()));
        self.inner.delete(key)
    }
}

#[tokio::test]
async fn a_failed_commit_deletes_a_new_machines_secret() {
    let f = FakeServer::start(common::TOKEN, Identity::Paired).await;
    let d = tempfile::tempdir().unwrap();
    let blocker = d.path().join("file");
    std::fs::write(&blocker, "block").unwrap();
    let store = Arc::new(Recording::default());
    let ib = empty_inbox(store.clone(), Some(blocker.join("settings.json")));
    assert!(matches!(ib.pair_machine(&m1_line(&f)), Err(MachineError::Settings(_))));
    let ops = store.ops.lock().unwrap().clone();
    let kinds: Vec<&str> = ops.iter().map(|(op, _)| *op).collect();
    assert_eq!(kinds, ["get", "set", "delete"]);
    assert!(ops.iter().all(|(_, key)| key == &ops[0].1));
    assert_eq!(store.inner.get(&ops[0].1).unwrap(), None);
    assert!(ib.settings().machines.is_empty());
}

#[tokio::test]
async fn a_failed_re_pair_commit_restores_the_previous_secret() {
    let f = FakeServer::start(common::TOKEN, Identity::Paired).await;
    let d = tempfile::tempdir().unwrap();
    let blocker = d.path().join("file");
    std::fs::write(&blocker, "block").unwrap();
    let store = Arc::new(Recording::default());
    let previous = MachineSecret { token: common::TOKEN.into(), pin: "old-pin".into() }.to_json();
    store.inner.set("m1", &previous).unwrap();
    let settings = box_settings(&f);
    let ib = Inbox::new(settings.clone(), store.clone(), InboxOptions {
        settings_path: Some(blocker.join("settings.json")),
        ..options(common::fast())
    });

    assert!(matches!(ib.pair_machine(&m1_line(&f)), Err(MachineError::Settings(_))));
    assert_eq!(store.inner.get("m1").unwrap().as_deref(), Some(previous.as_str()));
    assert_eq!(ib.settings(), settings);
    let ops = store.ops.lock().unwrap().clone();
    let kinds: Vec<&str> = ops.iter().map(|(op, _)| *op).collect();
    assert_eq!(kinds, ["get", "set", "set"]);
    assert!(ops.iter().all(|(_, key)| key == "m1"));
}

#[tokio::test]
async fn machine_errors_are_typed_and_keep_the_old_texts() {
    let ib = empty_inbox(Arc::new(MemorySecrets::default()), None);
    let bad = ib.pair_machine("hello #tok").unwrap_err();
    assert!(matches!(bad, MachineError::BadPairing));
    assert_eq!(ib.import_pairing("hello #tok").unwrap_err(), bad.to_string());
    assert_eq!(
        bad.to_string(),
        "That is not an acd pairing line. Run `acd pair` on the machine and copy its output."
    );
    assert!(matches!(ib.remove_machine_checked("nope"), Err(MachineError::UnknownMachine)));
    assert_eq!(ib.remove_machine("nope").unwrap_err(), "Unknown machine");
}

#[tokio::test]
async fn a_literal_address_outside_tailscale_is_refused_at_import() {
    let rec = Arc::new(Recording::default());
    let ib = empty_inbox(rec.clone(), None);
    let pin = acd_protocol::pairing::spki_pin(b"certificate");
    for (address, host) in [
        ("192.168.1.10", "192.168.1.10"),
        ("8.8.8.8", "8.8.8.8"),
        ("[fd7a:115c:a1e1::1]", "fd7a:115c:a1e1::1"),
        ("[2001:db8::1]", "2001:db8::1"),
    ] {
        let line = format!("acd://{address}:47800?pin={pin}#{}", common::TOKEN);
        let err = ib.pair_machine(&line).unwrap_err();
        assert!(matches!(err, MachineError::NotTailscale), "{host}: {err:?}");
        assert!(!err.to_string().contains(host), "the error names the address: {err}");
        assert!(!err.to_string().contains(common::TOKEN));
    }
    assert!(ib.settings().machines.is_empty(), "a refused line saved a machine");
    assert!(rec.ops.lock().unwrap().is_empty(), "a refused line touched the secret store");
}

#[tokio::test]
async fn loopback_and_tailscale_literals_still_import() {
    let rec = Arc::new(Recording::default());
    let ib = empty_inbox(rec.clone(), None);
    let pin = acd_protocol::pairing::spki_pin(b"certificate");
    for address in ["127.0.0.1", "[::1]", "100.100.100.100", "[fd7a:115c:a1e0::1]", "devbox.tail1234.ts.net"] {
        let line = format!("acd://{address}:47800?pin={pin}#{}", common::TOKEN);
        ib.pair_machine(&line).unwrap_or_else(|e| panic!("{address}: {e}"));
    }
    assert_eq!(ib.settings().machines.len(), 5);
}

/// A keyring that refuses every call while locked.
struct Lockable {
    inner: MemorySecrets,
    unlocked: AtomicBool,
}

impl SecretStore for Lockable {
    fn get(&self, key: &str) -> Result<Option<String>, SecretError> {
        if !self.unlocked.load(SeqCst) {
            return Err(SecretError::locked());
        }
        self.inner.get(key)
    }
    fn set(&self, key: &str, value: &str) -> Result<(), SecretError> {
        if !self.unlocked.load(SeqCst) {
            return Err(SecretError::locked());
        }
        self.inner.set(key, value)
    }
    fn delete(&self, key: &str) -> Result<(), SecretError> {
        if !self.unlocked.load(SeqCst) {
            return Err(SecretError::locked());
        }
        self.inner.delete(key)
    }
}

#[tokio::test]
async fn a_locked_secret_is_shown_as_locked_and_reconnect_creates_the_handle() {
    let f = FakeServer::start(common::TOKEN, Identity::Paired).await;
    let store = Arc::new(Lockable { inner: MemorySecrets::default(), unlocked: AtomicBool::new(false) });
    store.inner.set("m1", &box_secret(&f)).unwrap();
    let ib = Inbox::new(box_settings(&f), store.clone(), options(common::fast()));
    ib.start();
    let m = ib.machines().remove(0);
    assert_eq!((m.secret, m.pairing), (SecretStatus::Locked, PairingState::Unreadable));
    assert!(ib.conn_stamp("m1").is_none(), "no handle without a secret");
    assert!(matches!(
        ib.reconnect_machine("m1"),
        Err(MachineError::SecretRead(e)) if e.kind() == SecretErrorKind::Locked
    ));
    store.unlocked.store(true, SeqCst);
    ib.reconnect_machine("m1").unwrap();
    let c = f.next_connection().await;
    c.send(serde_json::json!({"type":"snapshot","epoch":"e1","seq":1,"agents":[pending_agent()]})).await;
    view_until(&ib, "answerable after reconnect", |v| v.cards.iter().any(|c| c.answerable)).await;
    assert_eq!(ib.machines()[0].secret, SecretStatus::Ok);
}

#[tokio::test]
async fn reconnect_keeps_an_online_handle_and_rejects_unknown_or_unpaired_machines() {
    let (f, _c, ib) = setup().await;
    let before = ib.conn_stamp("m1");
    ib.reconnect_machine("m1").unwrap();
    assert_eq!(ib.conn_stamp("m1"), before, "an online handle is kept, not rebuilt");
    assert!(matches!(ib.reconnect_machine("nope"), Err(MachineError::UnknownMachine)));
    let empty = Inbox::new(box_settings(&f), Arc::new(MemorySecrets::default()), options(common::fast()));
    assert!(matches!(empty.reconnect_machine("m1"), Err(MachineError::NotPaired)));
    assert_eq!(empty.machines()[0].secret, SecretStatus::Missing);
}

/// A keyring whose reads, or writes and deletes, report an unconfirmed
/// state; a successful write makes the item known again.
#[derive(Default)]
struct Uncertain {
    inner: MemorySecrets,
    unknown_reads: AtomicBool,
    unknown_writes: AtomicBool,
    marked: AtomicBool,
    restores: AtomicUsize,
}

impl SecretStore for Uncertain {
    fn get(&self, key: &str) -> Result<Option<String>, SecretError> {
        if self.unknown_reads.load(SeqCst) {
            return Err(SecretError::unknown());
        }
        self.inner.get(key)
    }
    fn set(&self, key: &str, value: &str) -> Result<(), SecretError> {
        if self.unknown_writes.load(SeqCst) {
            return Err(SecretError::unknown());
        }
        if self.inner.get(key).unwrap().is_some() && !self.unknown_reads.load(SeqCst) {
            self.restores.fetch_add(1, SeqCst);
        }
        self.unknown_reads.store(false, SeqCst);
        self.inner.set(key, value)
    }
    fn delete(&self, key: &str) -> Result<(), SecretError> {
        if self.unknown_writes.load(SeqCst) {
            return Err(SecretError::unknown());
        }
        self.restores.fetch_add(1, SeqCst);
        self.inner.delete(key)
    }
    fn mark_unknown(&self, _key: &str) {
        self.marked.store(true, SeqCst);
        self.unknown_reads.store(true, SeqCst);
    }
}

async fn uncertain_setup(store: Arc<Uncertain>, settings_path: Option<std::path::PathBuf>) -> (FakeServer, Arc<Inbox>) {
    let f = FakeServer::start(common::TOKEN, Identity::Paired).await;
    store.inner.set("m1", &box_secret(&f)).unwrap();
    let ib = Inbox::new(box_settings(&f), store, InboxOptions { settings_path, ..options(held()) });
    ib.start();
    (f, ib)
}

#[tokio::test]
async fn an_unconfirmed_secret_change_stops_the_machine_until_a_read_succeeds() {
    let store = Arc::new(Uncertain::default());
    let (f, ib) = uncertain_setup(store.clone(), None).await;
    let c = f.next_connection().await;
    c.send(serde_json::json!({"type":"snapshot","epoch":"e1","seq":1,"agents":[pending_agent()]})).await;
    view_until(&ib, "answerable", |v| v.cards.iter().any(|c| c.answerable)).await;
    let mut rx = ib.action_outcomes();
    let id = ib.pick("m1/a1", ANSWER_REQ, "allow", 1).unwrap();
    store.unknown_writes.store(true, SeqCst);
    let line = format!("acd://127.0.0.1:{}?pin={}#{}", f.port(), f.pin(), common::TOKEN);
    let e = ib.pair_machine(&line).unwrap_err();
    assert!(matches!(&e, MachineError::SecretWrite(s) if s.kind() == SecretErrorKind::Unknown), "{e:?}");
    assert!(ib.conn_stamp("m1").is_none(), "no connection with uncertain credentials");
    assert_eq!(next_outcome(&mut rx, &id).await, ActionOutcome::NotSent { reason: NotSentReason::Offline });
    store.unknown_writes.store(false, SeqCst);
    store.unknown_reads.store(true, SeqCst);
    assert_eq!(ib.machines()[0].secret, SecretStatus::Unknown);
    assert!(matches!(ib.reconnect_machine("m1"), Err(MachineError::SecretRead(_))));
    store.unknown_reads.store(false, SeqCst);
    ib.reconnect_machine("m1").unwrap();
    f.next_connection().await;
}

#[tokio::test]
async fn an_unconfirmed_delete_on_remove_stops_the_machine_and_ends_its_countdowns() {
    let store = Arc::new(Uncertain::default());
    let (f, ib) = uncertain_setup(store.clone(), None).await;
    let c = f.next_connection().await;
    c.send(serde_json::json!({"type":"snapshot","epoch":"e1","seq":1,"agents":[pending_agent()]})).await;
    view_until(&ib, "answerable", |v| v.cards.iter().any(|c| c.answerable)).await;
    let mut rx = ib.action_outcomes();
    let id = ib.pick("m1/a1", ANSWER_REQ, "allow", 1).unwrap();
    store.unknown_writes.store(true, SeqCst);
    let e = ib.remove_machine_checked("m1").unwrap_err();
    assert!(matches!(&e, MachineError::SecretDelete(s) if s.kind() == SecretErrorKind::Unknown), "{e:?}");
    assert!(ib.conn_stamp("m1").is_none(), "no connection with uncertain credentials");
    assert_eq!(next_outcome(&mut rx, &id).await, ActionOutcome::NotSent { reason: NotSentReason::Offline });
}

#[tokio::test]
async fn re_pairing_from_unknown_writes_the_new_secret_and_connects() {
    let store = Arc::new(Uncertain::default());
    store.unknown_reads.store(true, SeqCst);
    let (f, ib) = uncertain_setup(store.clone(), None).await;
    assert!(ib.conn_stamp("m1").is_none(), "unknown at start: no handle");
    let line = format!("acd://127.0.0.1:{}?pin={}#{}", f.port(), f.pin(), common::TOKEN);
    assert_eq!(ib.pair_machine(&line).unwrap().key, "m1", "nothing restorable is not an error");
    f.next_connection().await;
    assert_eq!(ib.machines()[0].secret, SecretStatus::Ok);
}

#[tokio::test]
async fn re_pairing_from_unknown_that_cannot_commit_stays_unknown_and_stopped() {
    let d = tempfile::tempdir().unwrap();
    let blocker = d.path().join("file");
    std::fs::write(&blocker, "block").unwrap();
    let store = Arc::new(Uncertain::default());
    store.unknown_reads.store(true, SeqCst);
    let (f, ib) = uncertain_setup(store.clone(), Some(blocker.join("settings.json"))).await;
    let line = format!("acd://127.0.0.1:{}?pin={}#{}", f.port(), f.pin(), common::TOKEN);
    assert!(matches!(ib.pair_machine(&line), Err(MachineError::Settings(_))));
    assert!(store.marked.load(SeqCst), "the store was told the state is unknown");
    assert_eq!(store.restores.load(SeqCst), 0, "no rollback guess: nothing restored or deleted");
    assert!(ib.conn_stamp("m1").is_none());
    assert_eq!(ib.machines()[0].secret, SecretStatus::Unknown);
}

#[test]
fn the_secret_status_is_json_but_not_in_the_mac_bindings() {
    let view = MachineEntryView {
        key: "local".into(),
        name: "Here".into(),
        endpoint: EndpointConfig::Local,
        pairing: PairingState::Paired,
        secret: SecretStatus::Ok,
    };
    assert_eq!(serde_json::to_value(&view).unwrap()["secret"], "ok");
}

fn notice_text(ib: &Inbox) -> Option<String> {
    ib.view().borrow().cards.iter().find(|c| c.key == "m1/a1").and_then(|c| c.notice.as_ref()).map(|n| n.text.clone())
}

async fn notice_until(ib: &Inbox, text: &str) {
    view_until(ib, text, |v| {
        v.cards.iter().any(|c| c.key == "m1/a1" && c.notice.as_ref().is_some_and(|n| n.text == text))
    })
    .await;
}



fn resolved_by_inbox(answer_id: Option<&Value>) -> Value {
    let mut v = serde_json::json!({"type":"request.resolved","epoch":"e1","seq":2,"request_id":ANSWER_REQ,"agent_id":"a1","by":"inbox","option_id":"allow"});
    if let Some(id) = answer_id {
        v["answer_id"] = id.clone();
    }
    v
}

/// The daemon names the command whose claim it confirmed: this inbox's own
/// answer reads confirmed (even before its result arrives), another
/// command's reads as another inbox's. An older daemon names none, and the
/// card says nothing it cannot know.
#[tokio::test]
async fn the_daemon_says_whose_answer_it_confirmed() {
    for (whose, expect) in [("mine", Some(NOTICE_CONFIRMED)), ("other", Some(NOTICE_ANSWERED_BY_ANOTHER)), ("none", None)] {
        let (f, c, ib) = setup().await;
        ib.pick("m1/a1", ANSWER_REQ, "allow", 1).unwrap();
        ib.expire_countdowns_for_test();
        let frame = answer_frame(&f).await;
        let other = Value::String("not-this-inbox".into());
        let id = match whose {
            "mine" => Some(&frame["id"]),
            "other" => Some(&other),
            _ => None,
        };
        c.send(resolved_by_inbox(id)).await;
        // A later resolution on another card proves this one was handled.
        c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":3,"agent":working_agent("a2")})).await;
        c.send(serde_json::json!({"type":"request.resolved","epoch":"e1","seq":4,"request_id":"r-a2","agent_id":"a2","by":"terminal"})).await;
        view_until(&ib, "marker", |v| v.cards.iter().any(|c| c.key == "m1/a2" && c.notice.is_some())).await;
        assert_eq!(notice_text(&ib).as_deref(), expect, "{whose}");
    }
}

#[tokio::test]
async fn receipt_confirmation_ends_the_submit_even_without_a_result() {
    let (f, c, ib) = setup().await;
    ib.pick("m1/a1", ANSWER_REQ, "allow", 1).unwrap();
    ib.expire_countdowns_for_test();
    let frame = answer_frame(&f).await;
    c.send(resolved_by_inbox(Some(&frame["id"]))).await;
    let mut done = pending_agent();
    done["pending"] = Value::Null;
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":3,"agent":done})).await;
    notice_until(&ib, NOTICE_CONFIRMED).await;
    view_until(&ib, "claim finished", |v| v.cards.iter().any(|c| c.key == "m1/a1" && !c.busy)).await;

    let mut next = pending_agent();
    next["pending"]["id"] = "r2".into();
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":4,"agent":next})).await;
    view_until(&ib, "new request", |v| v.cards.iter().any(|c| {
        c.agent.pending.as_ref().is_some_and(|p| p.id == "r2")
    })).await;
    assert_eq!(notice_text(&ib), None);
}

#[tokio::test]
async fn receipt_for_a_late_error_never_attaches_to_the_next_request() {
    let (f, c, ib) = setup().await;
    ib.pick("m1/a1", ANSWER_REQ, "allow", 1).unwrap();
    ib.expire_countdowns_for_test();
    let frame = answer_frame(&f).await;
    let mut next = pending_agent();
    next["pending"]["id"] = "r2".into();
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":2,"agent":next})).await;
    c.send(serde_json::json!({"type":"result","id":frame["id"],"ok":false,"error":{"code":"request_busy","message":"busy"}})).await;
    view_until(&ib, "next request ready", |v| v.cards.iter().any(|c| {
        !c.busy && c.agent.pending.as_ref().is_some_and(|p| p.id == "r2")
    })).await;
    assert_eq!(notice_text(&ib), None);
}

#[tokio::test]
async fn receipt_with_no_local_history_does_not_name_another_inbox() {
    let (_f, c, ib) = setup().await;
    c.send(resolved_by_inbox(Some(&Value::String("before-restart".into())))).await;
    notice_until(&ib, "Answered. Inbox unknown.").await;
}

/// The daemon's word holds even when this inbox lost its own result.
#[tokio::test]
async fn a_lost_result_is_still_confirmed_by_the_daemon() {
    let timing = acd_client::Timing { stale_inflight: Duration::ZERO, ..held() };
    let (f, c, ib) = setup_with(timing).await;
    let mut rx = ib.action_outcomes();
    let id = ib.pick("m1/a1", ANSWER_REQ, "allow", 1).unwrap();
    ib.expire_countdowns_for_test();
    let frame = answer_frame(&f).await;
    c.close(1001).await;
    let c2 = f.next_connection().await;
    loop {
        match next_outcome(&mut rx, &id).await {
            ActionOutcome::Uncertain => break,
            ActionOutcome::Fired => continue,
            o => panic!("{o:?}"),
        }
    }
    notice_until(&ib, NOTICE_NOT_CONFIRMED).await;
    c2.send(serde_json::json!({"type":"snapshot","epoch":"e1","seq":1,"agents":[pending_agent()]})).await;
    c2.send(resolved_by_inbox(Some(&frame["id"]))).await;
    notice_until(&ib, NOTICE_CONFIRMED).await;
}

/// A request the source lost while this inbox's answer was in flight keeps
/// "Check the terminal"; the late `request_gone` does not claim it was
/// answered elsewhere. A `request_gone` for a request still pending here
/// still says so.
#[tokio::test]
async fn a_late_refusal_keeps_the_resolution_notice() {
    let (f, c, ib) = setup().await;
    ib.pick("m1/a1", ANSWER_REQ, "allow", 1).unwrap();
    ib.expire_countdowns_for_test();
    let frame = answer_frame(&f).await;
    c.send(serde_json::json!({"type":"request.resolved","epoch":"e1","seq":2,"request_id":ANSWER_REQ,"agent_id":"a1","by":"lost"})).await;
    let mut gone = pending_agent();
    gone["pending"] = Value::Null;
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":3,"agent":gone})).await;
    notice_until(&ib, NOTICE_CHECK_TERMINAL).await;
    c.send(serde_json::json!({"type":"result","id":frame["id"],"ok":false,"error":{"code":"request_gone","message":"gone"}})).await;
    view_until(&ib, "the result handled", |v| v.cards.iter().any(|c| c.key == "m1/a1" && !c.busy)).await;
    assert_eq!(notice_text(&ib).as_deref(), Some(NOTICE_CHECK_TERMINAL));

    let (f, c, ib) = setup().await;
    ib.pick("m1/a1", ANSWER_REQ, "allow", 1).unwrap();
    ib.expire_countdowns_for_test();
    let frame = answer_frame(&f).await;
    c.send(serde_json::json!({"type":"result","id":frame["id"],"ok":false,"error":{"code":"request_gone","message":"gone"}})).await;
    notice_until(&ib, NOTICE_ANSWERED_ELSEWHERE).await;
}

/// A T3 input wait (needs you, no request) notifies once, without the
/// source's reason text (a notification holds no detail); replaying the same update or a reconnect snapshot does not
/// notify again, and ordinary background work never does.
#[tokio::test]
async fn an_input_wait_notifies_once() {
    let (f, c, ib) = setup().await;
    let mut events = ib.events();
    let mut busy = working_agent("w");
    busy["title"] = "soak".into();
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":2,"agent":busy})).await;
    let mut wait = working_agent("w");
    wait["title"] = "deploy".into();
    wait["state"] = "needs_you".into();
    wait["state_since"] = "2026-10-08T00:05:00.000Z".into();
    wait["waiting_on"] = "gcloud auth login".into();
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":3,"agent":wait.clone()})).await;
    let event = tokio::time::timeout(Duration::from_secs(5), events.recv()).await.expect("an event").unwrap();
    assert_eq!(
        event,
        InboxEvent::InputWait {
            machine_key: "m1".into(),
            machine_name: "Box".into(),
            agent_title: "deploy".into(),
        }
    );
    c.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":4,"agent":wait.clone()})).await;
    c.close(1001).await;
    let c2 = f.next_connection().await;
    c2.send(serde_json::json!({"type":"snapshot","epoch":"e1","seq":4,"agents":[pending_agent(), wait.clone()]})).await;
    // A wait that comes back after a source outage (`unknown`) is not new.
    let mut lost = wait.clone();
    lost["state"] = "unknown".into();
    lost["waiting_on"] = Value::Null;
    c2.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":5,"agent":lost})).await;
    let mut back = wait.clone();
    back["state_since"] = "2026-10-08T00:09:00.000Z".into();
    c2.send(serde_json::json!({"type":"agent.updated","epoch":"e1","seq":6,"agent":back})).await;
    // A request opened afterwards is the next event: nothing came in between.
    let mut pending = pending_agent()["pending"].clone();
    pending["id"] = "r9".into();
    c2.send(serde_json::json!({"type":"request.opened","epoch":"e1","seq":7,"request":pending})).await;
    assert_eq!(next_opened_id(&mut events).await, "r9");
}
