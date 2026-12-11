use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use acd_protocol::*;
use sha2::{Digest, Sha256};
use tokio::sync::broadcast;

use crate::adapter::{Adapter, DeliverError};
use crate::idem::{Begin, IdemCache, Origin};
use crate::log::EventLog;
use crate::push::{PushControl, PushRegistration};
use crate::registry::{Answer, Change, CorrelationKey, Observation, Registry};

pub const RING_CAPACITY: usize = 1000;
pub const IDEM_TTL: Duration = Duration::from_secs(900);
/// Longest command `id`, `request_id`, `agent_id` or `client.id`, in bytes.
pub const MAX_ID_BYTES: usize = 128;
/// Longest answer or follow-up `text`, in bytes.
pub const MAX_TEXT_BYTES: usize = 64 * 1024;
/// Longest `push.register` handle, in bytes (relay spec §5.3.2).
pub const MAX_PUSH_HANDLE_BYTES: usize = 512;
/// Longest `push.register` relay URL, in bytes.
pub const MAX_PUSH_RELAY_BYTES: usize = 2048;

struct Inner {
    machine: Machine,
    registry: Registry,
    log: EventLog,
    idem: IdemCache,
}

/// The registry inside `Core::transact`.
pub struct Txn<'a> {
    registry: &'a mut Registry,
    changes: Vec<Change>,
}

impl Txn<'_> {
    pub fn apply(&mut self, obs: Observation) {
        let changes = apply_bounded(self.registry, obs);
        self.changes.extend(changes);
    }
    pub fn agent(&self, agent_id: &str) -> Option<&Agent> {
        self.registry.agent(agent_id)
    }
    pub fn request(&self, request_id: &str) -> Option<&Request> {
        self.registry.request(request_id)
    }
    pub fn request_id_for(&self, agent_id: &str, key: &CorrelationKey) -> Option<String> {
        self.registry.request_id_for(agent_id, key)
    }
}

/// A client cannot address an agent whose id is over the command limit
/// (`check_limits`), so publishing one is a source bug. Drop it loudly
/// rather than truncate, which could merge two agents.
fn apply_bounded(registry: &mut Registry, obs: Observation) -> Vec<Change> {
    let published = match &obs {
        Observation::AgentUpsert(a) => Some(&a.id),
        Observation::AgentIncarnation { agent_id, .. } => Some(agent_id),
        Observation::RequestSeen(r) => Some(&r.agent_id),
        Observation::AgentMigrated { to, .. } => Some(to),
        _ => None,
    };
    if let Some(id) = published.filter(|id| id.len() > MAX_ID_BYTES) {
        tracing::error!(
            len = id.len(),
            "adapter published an agent id over 128 bytes; dropped"
        );
        return Vec::new();
    }
    registry.apply(obs)
}

/// How many entries each of the core's tables holds. Enabled by the
/// `testing` feature; used by leak tests and the load-test harness.
#[cfg(any(test, feature = "testing"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sizes {
    pub agents: usize,
    pub requests: usize,
    /// Correlation-key states, including those of resolved requests.
    pub keys: usize,
    pub seen: usize,
    pub idem: usize,
    pub ring: usize,
    pub receivers: usize,
}

pub struct Core {
    inner: Mutex<Inner>,
    events: broadcast::Sender<ServerMessage>,
    adapters: Vec<Arc<dyn Adapter>>,
    /// Set once at start-up when `[push]` is on (see `crate::push`).
    push: OnceLock<Arc<dyn PushControl>>,
}

impl Core {
    pub fn new(machine: Machine, adapters: Vec<Arc<dyn Adapter>>) -> Arc<Core> {
        let epoch = uuid::Uuid::new_v4().simple().to_string();
        let (events, _) = broadcast::channel(RING_CAPACITY);
        Arc::new(Core {
            inner: Mutex::new(Inner {
                registry: Registry::new(machine.id.clone()),
                machine,
                log: EventLog::new(epoch, RING_CAPACITY),
                idem: IdemCache::new(IDEM_TTL),
            }),
            events,
            adapters,
            push: OnceLock::new(),
        })
    }

    /// Turns push on: `welcome` then advertises `push`, `push.*` commands go
    /// to `push` and it hears of every opened request. Only the first call
    /// has an effect; returns whether it was that one.
    pub fn set_push(&self, push: Arc<dyn PushControl>) -> bool {
        self.push.set(push).is_ok()
    }

    #[cfg(any(test, feature = "testing"))]
    pub fn sizes(&self) -> Sizes {
        let st = self.inner.lock().unwrap();
        let (agents, requests, keys, seen) = st.registry.sizes();
        Sizes { agents, requests, keys, seen, idem: st.idem.entry_count(), ring: st.log.held(), receivers: self.events.receiver_count() }
    }

    pub fn epoch(&self) -> String {
        self.inner.lock().unwrap().log.epoch().to_string()
    }

    pub fn agent(&self, agent_id: &str) -> Option<Agent> {
        self.inner.lock().unwrap().registry.agent(agent_id).cloned()
    }
    pub fn request(&self, request_id: &str) -> Option<Request> {
        self.inner
            .lock()
            .unwrap()
            .registry
            .request(request_id)
            .cloned()
    }
    pub fn request_id_for(&self, agent_id: &str, key: &CorrelationKey) -> Option<String> {
        self.inner
            .lock()
            .unwrap()
            .registry
            .request_id_for(agent_id, key)
    }

    pub fn pending_key(&self, agent_id: &str) -> Option<(String, CorrelationKey, RequestKind)> {
        self.inner.lock().unwrap().registry.pending_key(agent_id)
    }

    pub fn observe(&self, obs: Observation) {
        let mut st = self.inner.lock().unwrap();
        let changes = apply_bounded(&mut st.registry, obs);
        self.publish(&mut st, changes);
    }

    /// Runs `f` against the registry under one lock and publishes every
    /// change it made, in order, after it returns. Nothing else reads or
    /// claims in between. `f` must not call back into the core.
    pub fn transact<R>(&self, f: impl FnOnce(&mut Txn<'_>) -> R) -> R {
        let mut st = self.inner.lock().unwrap();
        let mut txn = Txn {
            registry: &mut st.registry,
            changes: Vec::new(),
        };
        let out = f(&mut txn);
        let changes = txn.changes;
        self.publish(&mut st, changes);
        out
    }

    pub fn set_source_status(&self, source: Source, status: SourceStatus) {
        let mut st = self.inner.lock().unwrap();
        let slot = match source {
            Source::Hooks => &mut st.machine.sources.hooks,
            Source::Herdr => &mut st.machine.sources.herdr,
            Source::T3 => &mut st.machine.sources.t3,
            Source::External | Source::Unknown => return,
        };
        if *slot == status {
            return;
        }
        *slot = status;
        let machine = st.machine.clone();
        self.publish(&mut st, vec![Change::MachineUpdated(machine)]);
    }

    pub fn welcome(&self) -> ServerMessage {
        let st = self.inner.lock().unwrap();
        ServerMessage::Welcome {
            machine: st.machine.clone(),
            capabilities: CAPABILITIES
                .iter()
                .copied()
                .chain(self.push.get().map(|_| "push"))
                .map(str::to_string)
                .collect(),
            epoch: st.log.epoch().to_string(),
            seq: st.log.seq(),
        }
    }

    /// The initial messages for a new session, plus a live receiver. Both
    /// are taken under one lock, so every live event has a seq greater
    /// than the initial messages (spec §7.4).
    pub fn attach(
        &self,
        resume: Option<&Cursor>,
    ) -> (Vec<ServerMessage>, broadcast::Receiver<ServerMessage>) {
        let st = self.inner.lock().unwrap();
        let rx = self.events.subscribe();
        let initial = match resume.and_then(|c| st.log.replay_after(c)) {
            Some(events) => events,
            None => vec![ServerMessage::Snapshot {
                epoch: st.log.epoch().to_string(),
                seq: st.log.seq(),
                agents: st.registry.agents(),
            }],
        };
        (initial, rx)
    }

    /// `handle_from` for a command that came in on the local socket, from a
    /// session of token generation 0.
    pub async fn handle(&self, client_id: &str, msg: ClientMessage) -> CommandResult {
        self.handle_from(client_id, Origin::Local, 0, msg).await
    }

    /// Runs one command. `origin` is the connection's source, which the
    /// idempotency table charges alongside `client_id` (the peer chooses that).
    /// `generation` is the token generation the session authenticated under;
    /// `push.register` carries it to the store, which refuses a revoked one.
    pub async fn handle_from(
        &self,
        client_id: &str,
        origin: Origin,
        generation: u64,
        msg: ClientMessage,
    ) -> CommandResult {
        if let ClientMessage::Hello { .. } | ClientMessage::Ping { .. } = msg {
            let id = msg.command_id().unwrap_or("");
            return CommandResult::err(id, ErrorCode::BadRequest, "not a command");
        }
        let Some(id) = msg.command_id().map(str::to_owned) else {
            return CommandResult::err("", ErrorCode::BadRequest, "not a command");
        };
        // Checked before the reservation, so an oversized command never holds an id.
        if let Err(why) = check_limits(&msg) {
            return CommandResult::err(&id, ErrorCode::BadRequest, why);
        }
        let mut hash = [0u8; 32];
        hash.copy_from_slice(&Sha256::digest(
            serde_json::to_vec(&msg).expect("serializable"),
        ));
        // Re-running mark_seen gives the same result and delivers nothing, so
        // it needs no exactly-once entry. Keeping it out of the table means a
        // peer cannot fill the table with it. It still may not reuse the id of
        // a command that holds an entry.
        if let ClientMessage::AgentMarkSeen { .. } = msg {
            if self.inner.lock().unwrap().idem.conflicts(client_id, &id, hash, Instant::now()) {
                return CommandResult::err(
                    &id,
                    ErrorCode::DuplicateMismatch,
                    ErrorCode::DuplicateMismatch.describe(),
                );
            }
            let phase = Mutex::new(Phase::Start);
            return self.execute(client_id, generation, &id, msg, &phase).await.0;
        }
        let begin = self
            .inner
            .lock()
            .unwrap()
            .idem
            .begin_from(client_id, origin, &id, hash, Instant::now());
        match begin {
            Begin::Done(result) => return result,
            Begin::Mismatch => {
                return CommandResult::err(
                    &id,
                    ErrorCode::DuplicateMismatch,
                    ErrorCode::DuplicateMismatch.describe(),
                );
            }
            Begin::Full => {
                return CommandResult::err(
                    &id,
                    ErrorCode::BadRequest,
                    "too many recent commands; retry later",
                );
            }
            Begin::Wait(mut rx) => loop {
                if let Some(result) = rx.borrow().clone() {
                    return result;
                }
                if rx.changed().await.is_err() {
                    return CommandResult::err(
                        &id,
                        ErrorCode::SourceUnavailable,
                        "command abandoned",
                    );
                }
            },
            Begin::Run => {}
        }
        let mut guard = AbandonGuard {
            core: self,
            client_id,
            id: &id,
            phase: Mutex::new(Phase::Start),
            armed: true,
        };
        let (result, delivery) = self.execute(client_id, generation, &id, msg, &guard.phase).await;
        guard.armed = false;
        // Only a command that reached the agent is cached (exactly-once). Any
        // refusal changed no state and is cheap to recompute, so it releases
        // its reservation: a client cannot fill the table with refusals.
        let cacheable = delivery != Delivery::NotDelivered && result.ok;
        self.inner.lock().unwrap().idem.finish(
            client_id,
            &id,
            result.clone(),
            cacheable,
            Instant::now(),
        );
        result
    }

    async fn execute(
        &self,
        client_id: &str,
        generation: u64,
        id: &str,
        msg: ClientMessage,
        phase: &Mutex<Phase>,
    ) -> (CommandResult, Delivery) {
        let result = match msg {
            ClientMessage::RequestAnswer {
                request_id,
                revision,
                option_id,
                text,
                ..
            } => {
                let answer = match (option_id, text) {
                    (Some(o), None) => Answer::Option(o),
                    (None, Some(t)) => Answer::Text(t),
                    _ => {
                        return (
                            CommandResult::err(
                                id,
                                ErrorCode::BadRequest,
                                "exactly one of option_id or text is required",
                            ),
                            Delivery::Attempted,
                        );
                    }
                };
                // The daemon always advertises `answer.revision`: an answer that
                // omits it would skip the changed-content check (PROTOCOL.md §4).
                let Some(revision) = revision else {
                    return (
                        CommandResult::err(id, ErrorCode::BadRequest, ErrorCode::BadRequest.describe()),
                        Delivery::Attempted,
                    );
                };
                // Route first, outside the lock: adapter callbacks may panic, and a
                // panic here (Phase::Start) must leave nothing claimed.
                let Some(path) = self
                    .inner
                    .lock()
                    .unwrap()
                    .registry
                    .request(&request_id)
                    .map(|r| r.answer_path)
                else {
                    return (
                        CommandResult::err(
                            id,
                            ErrorCode::RequestGone,
                            ErrorCode::RequestGone.describe(),
                        ),
                        Delivery::Attempted,
                    );
                };
                let adapter = self
                    .adapters
                    .iter()
                    .find(|a| a.answer_paths().contains(&path))
                    .cloned();
                let request = {
                    let mut st = self.inner.lock().unwrap();
                    match st.registry.claim(&request_id, answer.clone(), Some(revision)) {
                        Ok((req, changes)) => {
                            if adapter.is_none() || req.answer_path != path {
                                // Undo without publishing: clients never see answering -> open churn.
                                let _ = st.registry.release(&request_id);
                                return (
                                    CommandResult::err(
                                        id,
                                        ErrorCode::SourceUnavailable,
                                        ErrorCode::SourceUnavailable.describe(),
                                    ),
                                    Delivery::Attempted,
                                );
                            }
                            *phase.lock().unwrap() = Phase::Claimed(request_id.clone());
                            st.registry.note_claim(&request_id, id);
                            self.publish(&mut st, changes);
                            req
                        }
                        Err(code) => {
                            return (
                                CommandResult::err(id, code, code.describe()),
                                Delivery::Attempted,
                            );
                        }
                    }
                };
                let adapter = adapter.expect("checked under the lock");
                *phase.lock().unwrap() = Phase::Delivering(Some(request_id.clone()));
                match adapter.deliver(&request, &answer).await {
                    Ok(()) => CommandResult::delivered(id),
                    Err(DeliverError::NotDelivered(code)) => {
                        self.release(&request_id);
                        return (
                            CommandResult::err(id, code, code.describe()),
                            Delivery::NotDelivered,
                        );
                    }
                    Err(DeliverError::Uncertain(why)) => {
                        tracing::warn!(request_id, adapter = adapter.name(), %why, "answer delivery uncertain");
                        let mut st = self.inner.lock().unwrap();
                        let changes = st
                            .registry
                            .resolve_request(&request_id, ResolvedBy::Uncertain);
                        self.publish(&mut st, changes);
                        CommandResult::delivered(id)
                    }
                }
            }
            ClientMessage::AgentSend { agent_id, text, incarnation, .. } => {
                let agent = match self
                    .inner
                    .lock()
                    .unwrap()
                    .registry
                    .check_send(&agent_id, &text, incarnation.as_deref())
                {
                    Ok(a) => a,
                    Err(code) => {
                        return (
                            CommandResult::err(id, code, code.describe()),
                            Delivery::Attempted,
                        );
                    }
                };
                let Some(adapter) = self.adapter_for_source(agent.source) else {
                    return (
                        CommandResult::err(
                            id,
                            ErrorCode::SourceUnavailable,
                            ErrorCode::SourceUnavailable.describe(),
                        ),
                        Delivery::Attempted,
                    );
                };
                *phase.lock().unwrap() = Phase::Delivering(None);
                match adapter.send(&agent, &text).await {
                    Ok(()) => CommandResult::delivered(id),
                    Err(DeliverError::NotDelivered(code)) => {
                        return (
                            CommandResult::err(id, code, code.describe()),
                            Delivery::NotDelivered,
                        );
                    }
                    Err(DeliverError::Uncertain(why)) => {
                        tracing::warn!(agent_id, %why, "follow-up delivery uncertain");
                        CommandResult::delivered(id)
                    }
                }
            }
            ClientMessage::AgentMarkSeen { agent_id, .. } => {
                let agent = {
                    let mut st = self.inner.lock().unwrap();
                    match st.registry.mark_seen(&agent_id) {
                        Ok(changes) => self.publish(&mut st, changes),
                        Err(code) => {
                            return (
                                CommandResult::err(id, code, code.describe()),
                                Delivery::Attempted,
                            );
                        }
                    }
                    st.registry.agent(&agent_id).cloned()
                };
                if let (Some(agent), Some(adapter)) = (
                    agent.as_ref(),
                    agent
                        .as_ref()
                        .and_then(|a| self.adapter_for_source(a.source)),
                ) && let Err(e) = adapter.mark_seen(agent).await
                {
                    tracing::debug!(agent_id, error = %e, "adapter mark_seen failed; acd keeps its own flag");
                }
                CommandResult::ok(id)
            }
            ClientMessage::PushRegister {
                relay,
                handle,
                platform,
                expires_at,
                ..
            } => match self.push.get() {
                None => push_off(id),
                Some(push) => {
                    let reg = PushRegistration {
                        relay,
                        handle,
                        platform,
                        expires_at,
                    };
                    match push.register(client_id, generation, reg).await {
                        Ok(()) => CommandResult::ok(id),
                        Err(f) => CommandResult::err(id, f.code, f.message),
                    }
                }
            },
            ClientMessage::PushUnregister { .. } => match self.push.get() {
                None => push_off(id),
                Some(push) => match push.unregister(client_id).await {
                    Ok(()) => CommandResult::ok(id),
                    Err(f) => CommandResult::err(id, f.code, f.message),
                },
            },
            ClientMessage::PushStatus { .. } => match self.push.get() {
                None => push_off(id),
                Some(push) => CommandResult::push_status(id, push.status(client_id).await),
            },
            ClientMessage::Hello { .. } | ClientMessage::Ping { .. } => {
                unreachable!("rejected in Core::handle")
            }
        };
        (result, Delivery::Attempted)
    }

    fn adapter_for_source(&self, source: Source) -> Option<Arc<dyn Adapter>> {
        self.adapters
            .iter()
            .find(|a| a.sources().contains(&source))
            .cloned()
    }

    fn release(&self, request_id: &str) {
        let mut st = self.inner.lock().unwrap();
        let changes = st.registry.release(request_id);
        self.publish(&mut st, changes);
    }

    fn publish(&self, st: &mut Inner, changes: Vec<Change>) {
        for change in changes {
            if let (Change::RequestOpened(_), Some(push)) = (&change, self.push.get()) {
                push.request_opened();
            }
            let msg = st.log.record(change);
            let _ = self.events.send(msg);
        }
    }
}

fn push_off(id: &str) -> CommandResult {
    CommandResult::err(id, ErrorCode::NotSupported, "push is not enabled on this daemon")
}

/// Size limits on a command's ids and text (PROTOCOL.md §1, Limits).
fn check_limits(msg: &ClientMessage) -> Result<(), &'static str> {
    let (ids, text): (Vec<&str>, Option<&str>) = match msg {
        ClientMessage::RequestAnswer {
            id,
            request_id,
            text,
            ..
        } => (vec![id, request_id], text.as_deref()),
        ClientMessage::AgentSend { id, agent_id, text, .. } => (vec![id, agent_id], Some(text)),
        ClientMessage::AgentMarkSeen { id, agent_id } => (vec![id, agent_id], None),
        ClientMessage::PushRegister {
            id, relay, handle, ..
        } => {
            if relay.len() > MAX_PUSH_RELAY_BYTES {
                return Err("relay longer than 2048 bytes");
            }
            if handle.len() > MAX_PUSH_HANDLE_BYTES {
                return Err("handle longer than 512 bytes");
            }
            (vec![id], None)
        }
        ClientMessage::PushUnregister { id } | ClientMessage::PushStatus { id } => {
            (vec![id], None)
        }
        ClientMessage::Hello { .. } | ClientMessage::Ping { .. } => (vec![], None),
    };
    if ids.iter().any(|s| s.len() > MAX_ID_BYTES) {
        return Err("id longer than 128 bytes");
    }
    if text.is_some_and(|t| t.len() > MAX_TEXT_BYTES) {
        return Err("text longer than 64 KiB");
    }
    Ok(())
}

/// Whether a finished command reported that nothing reached the agent.
#[derive(PartialEq, Eq)]
enum Delivery {
    /// The adapter returned `NotDelivered`: never cached.
    NotDelivered,
    /// Anything else; caching follows the error code.
    Attempted,
}

/// How far a command got. Decides what an abandoned command may do (spec §5.1:
/// a request returns to open only if nothing reached the agent).
enum Phase {
    Start,
    /// Claimed, adapter not yet called.
    Claimed(String),
    /// Adapter call in flight; the request id is set for `request.answer`.
    Delivering(Option<String>),
}

/// Runs if `execute` never completes (panic, or the `handle` future dropped).
/// Before delivery it releases the claim and finishes the id as an uncached
/// error. During delivery something may have reached the agent, so it resolves
/// the request `uncertain` and caches `delivered`, so a retry never re-sends.
struct AbandonGuard<'a> {
    core: &'a Core,
    client_id: &'a str,
    id: &'a str,
    phase: Mutex<Phase>,
    armed: bool,
}

impl Drop for AbandonGuard<'_> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let phase = match self.phase.get_mut() {
            Ok(p) => std::mem::replace(p, Phase::Start),
            Err(e) => std::mem::replace(e.into_inner(), Phase::Start),
        };
        let mut st = match self.core.inner.lock() {
            Ok(st) => st,
            Err(e) => e.into_inner(),
        };
        let (result, cacheable) = match phase {
            Phase::Start => (
                CommandResult::err(self.id, ErrorCode::SourceUnavailable, "command abandoned"),
                false,
            ),
            Phase::Claimed(rid) => {
                let changes = st.registry.release(&rid);
                self.core.publish(&mut st, changes);
                (
                    CommandResult::err(self.id, ErrorCode::SourceUnavailable, "command abandoned"),
                    false,
                )
            }
            Phase::Delivering(rid) => {
                if let Some(rid) = rid {
                    let changes = st.registry.resolve_request(&rid, ResolvedBy::Uncertain);
                    self.core.publish(&mut st, changes);
                }
                (CommandResult::delivered(self.id), true)
            }
        };
        st.idem
            .finish(self.client_id, self.id, result, cacheable, Instant::now());
    }
}
