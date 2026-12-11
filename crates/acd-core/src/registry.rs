use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use acd_protocol::*;
use chrono::Utc;

/// How many resolved non-reusable keys keep their tombstone. Older ones are
/// forgotten, so the key table follows live state, not an agent's history.
/// A replay of an occurrence resolved this long ago would reopen it.
pub const RETIRED_KEYS_CAP: usize = 4096;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CorrelationKey(pub String);

#[derive(Clone, Debug, PartialEq)]
pub struct AgentObs {
    pub id: String,
    pub source: Source,
    pub kind: AgentKind,
    pub title: String,
    pub cwd: Option<String>,
    pub project: Option<String>,
    pub state: AgentState,
    pub failed: bool,
    pub last_message: Option<String>,
    pub can_send: bool,
    pub role: AgentRole,
    pub parent_title: Option<String>,
    /// Why the agent needs the user without a request (PROTOCOL.md §6).
    pub waiting_on: Option<String>,
    /// Where the agent opens in its source app (PROTOCOL.md §6).
    pub open: Option<OpenTarget>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RequestObs {
    pub agent_id: String,
    pub key: CorrelationKey,
    pub upgrade_from: Option<CorrelationKey>,
    pub kind: RequestKind,
    pub answer_path: AnswerPath,
    pub title: String,
    pub detail: String,
    pub options: Vec<RequestOption>,
    pub questions: Option<Vec<Question>>,
    pub free_text: bool,
    pub raw_screen: Option<String>,
    pub ready: bool,
    /// Whether the key can identify a later occurrence of the same dialog
    /// (Codex and herdr fingerprint keys). Claude `prompt_id` and T3 request
    /// ids are unique per occurrence, so once resolved they never reopen.
    pub reusable_key: bool,
    /// What the source supplied beside the request (PROTOCOL.md §6).
    pub evidence: Vec<RequestEvidence>,
}

/// A client keeps no agent that encodes to more than `MAX_AGENT_BYTES`
/// (PROTOCOL.md) and drops the connection on one. The budget is split so the
/// parts add up whatever order they arrive in: the request text (40 KiB), the
/// working directory (8 KiB encoded), and the rest, which the adapters cap
/// (id 128 bytes, title, project and parent title 200 characters, last
/// message 500: about 6 KiB at 4 bytes a character) with room to spare.
const MAX_REQUEST_BYTES: usize = 40 * 1024;
const MAX_CWD_BYTES: usize = 8 * 1024;
const TOO_LARGE: &str = "This request is too large to show here. Answer it in the terminal.";

/// `cwd` cut to what encodes to at most `MAX_CWD_BYTES` of JSON. The
/// adapters pass a T3 worktree path, a herdr cwd or a hook session cwd as
/// long as its sender says.
fn cut_cwd(cwd: String) -> String {
    let mut used = 0;
    let mut out = String::new();
    for c in cwd.chars() {
        used += match c {
            '"' | '\\' => 2,
            c if c.is_control() => 6,
            c => c.len_utf8(),
        };
        if used > MAX_CWD_BYTES {
            break;
        }
        out.push(c);
    }
    out
}

impl RequestObs {
    /// A request that does not fit is read-only, like a cut command: nothing
    /// is left that could be answered without seeing all of it.
    fn bounded(mut self) -> Self {
        let size = |o: &Self| {
            let ev = match o.evidence.is_empty() {
                true => Ok(0),
                false => serde_json::to_vec(&o.evidence).map(|v| v.len() + 1),
            };
            serde_json::to_vec(&(&o.title, &o.detail, &o.options, &o.questions, &o.raw_screen))
                .and_then(|v| ev.map(|e| v.len().saturating_add(e)))
                .unwrap_or(usize::MAX)
        };
        // Evidence repeats what the detail shows: drop it before it can make
        // an answerable request read-only.
        if size(&self) > MAX_REQUEST_BYTES {
            self.evidence.clear();
        }
        if size(&self) > MAX_REQUEST_BYTES {
            self.answer_path = AnswerPath::None;
            self.detail = TOO_LARGE.into();
            self.options.clear();
            self.questions = None;
            self.free_text = false;
            self.raw_screen = None;
        }
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Observation {
    AgentUpsert(AgentObs),
    /// The agent's `incarnation` (PROTOCOL.md). Send it before the upsert of
    /// a new agent, so the agent is first published with it.
    AgentIncarnation {
        agent_id: String,
        incarnation: String,
    },
    AgentGone {
        agent_id: String,
    },
    RequestSeen(RequestObs),
    RequestReady {
        agent_id: String,
        key: CorrelationKey,
        ready: bool,
    },
    RequestPath {
        agent_id: String,
        key: CorrelationKey,
        answer_path: AnswerPath,
    },
    RequestEnded {
        agent_id: String,
        key: CorrelationKey,
        by: ResolvedBy,
    },
    DialogGone {
        agent_id: String,
        key: CorrelationKey,
    },
    /// Ends exactly this request if it is still unresolved; otherwise a no-op.
    RequestEndedById {
        request_id: String,
        by: ResolvedBy,
    },
    /// `RequestEndedById` with a reason and a message for clients.
    RequestEndedWithReason {
        request_id: String,
        by: ResolvedBy,
        reason: Option<ResolveReason>,
        message: Option<String>,
    },
    /// Like `RequestEndedById`, but only while the request is `open`: a no-op
    /// once it is claimed (`answering`) or resolved.
    RequestEndedIfOpen {
        request_id: String,
        by: ResolvedBy,
    },
    /// Marks every key of this occurrence confirmed gone, resolved or not.
    DialogGoneById {
        request_id: String,
    },
    /// Like `RequestSeen`, but a no-op while a structured request is pending.
    FallbackSeen(RequestObs),
    /// Ends a fallback request and confirms only the fallback key gone.
    FallbackEnded {
        agent_id: String,
        key: CorrelationKey,
        request_id: String,
    },
    /// Moves `from`'s pending request (same id, status and revision) and
    /// its keys to `to`, then removes `from` (spec §6.2 Binding, D6).
    AgentMigrated {
        from: String,
        to: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
// `Agent` carries a whole request; boxing it would change every consumer's pattern.
#[allow(clippy::large_enum_variant)]
pub enum Change {
    AgentUpdated(Agent),
    AgentRemoved(String),
    RequestOpened(Request),
    RequestResolved {
        request_id: String,
        agent_id: String,
        by: ResolvedBy,
        option_id: Option<String>,
        reason: Option<ResolveReason>,
        message: Option<String>,
        /// The command that held the claim when the request resolved.
        answer_id: Option<String>,
    },
    MachineUpdated(Machine),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Option(String),
    Text(String),
}

struct ReqEntry {
    req: Request,
    key: CorrelationKey,
    ready: bool,
    claimed: Option<Answer>,
    /// The `id` of the `request.answer` that holds `claimed`.
    claimed_by: Option<String>,
}

#[derive(Default)]
struct KeyState {
    agent_id: String,
    generation: u64,
    open_request: Option<String>,
    confirmed_gone: bool,
    /// The last request this key claimed; kept after the request resolves so
    /// late observations can be matched to their occurrence.
    last_request: Option<String>,
    /// A non-reusable key is tombstoned once its request resolves.
    reusable: bool,
    /// Identifies the tombstone made when this key last resolved (0: none).
    /// A retirement entry only evicts the state whose token it carries.
    tomb: u64,
}

pub struct Registry {
    machine_id: String,
    agents: BTreeMap<String, Agent>,
    requests: HashMap<String, ReqEntry>,
    keys: HashMap<(String, CorrelationKey), KeyState>,
    /// Agents whose current `done` was marked seen; cleared when the agent leaves `done`.
    seen: HashSet<String>,
    /// Resolved non-reusable keys, oldest first; see `RETIRED_KEYS_CAP`.
    retired: VecDeque<(String, CorrelationKey, u64)>,
    next_tomb: u64,
    next_id: u64,
    /// Opaque incarnation per agent id, set by `Observation::AgentIncarnation`
    /// and published on the agent. Kept apart from `AgentObs`, which every
    /// source builds.
    incarnations: HashMap<String, String>,
}

impl Registry {
    pub fn new(machine_id: String) -> Self {
        Self {
            machine_id,
            agents: BTreeMap::new(),
            requests: HashMap::new(),
            keys: HashMap::new(),
            seen: HashSet::new(),
            retired: VecDeque::new(),
            next_tomb: 0,
            next_id: 0,
            incarnations: HashMap::new(),
        }
    }

    pub fn agents(&self) -> Vec<Agent> {
        self.agents.values().cloned().collect()
    }
    pub fn agent(&self, id: &str) -> Option<&Agent> {
        self.agents.get(id)
    }
    pub fn request(&self, id: &str) -> Option<&Request> {
        self.requests.get(id).map(|e| &e.req)
    }
    /// Entry counts of every map, for leak checks (`Core::sizes`).
    #[cfg(any(test, feature = "testing"))]
    pub fn sizes(&self) -> (usize, usize, usize, usize) {
        (self.agents.len(), self.requests.len(), self.keys.len(), self.seen.len())
    }
    pub fn is_ready(&self, id: &str) -> bool {
        self.requests.get(id).is_some_and(|e| e.ready)
    }

    pub fn apply(&mut self, obs: Observation) -> Vec<Change> {
        match obs {
            Observation::AgentUpsert(o) => self.upsert_agent(o),
            Observation::AgentIncarnation { agent_id, incarnation } => {
                self.incarnations.insert(agent_id.clone(), incarnation.clone());
                match self.agents.get_mut(&agent_id) {
                    Some(a) if a.incarnation.as_deref() != Some(&incarnation) => {
                        a.incarnation = Some(incarnation);
                        vec![Change::AgentUpdated(a.clone())]
                    }
                    _ => vec![],
                }
            }
            Observation::AgentGone { agent_id } => self.agent_gone(&agent_id),
            Observation::AgentMigrated { from, to } => self.migrate(&from, &to),
            Observation::RequestSeen(o) => self.request_seen(o),
            Observation::RequestReady {
                agent_id,
                key,
                ready,
            } => {
                if let Some(rid) = self.request_id_for(&agent_id, &key)
                    && let Some(e) = self.requests.get_mut(&rid)
                {
                    e.ready = ready;
                }
                vec![]
            }
            Observation::RequestPath {
                agent_id,
                key,
                answer_path,
            } => {
                let Some(rid) = self.request_id_for(&agent_id, &key) else {
                    return vec![];
                };
                let Some(e) = self.requests.get_mut(&rid) else {
                    return vec![];
                };
                if e.req.status != RequestStatus::Open || e.req.answer_path == answer_path {
                    return vec![];
                }
                e.req.revision = e
                    .req
                    .revision
                    .checked_add(1)
                    .expect("request revision overflow");
                e.req.answer_path = answer_path;
                self.sync_pending(&rid).into_iter().collect()
            }
            Observation::RequestEnded { agent_id, key, by } => {
                let confirming = matches!(
                    by,
                    ResolvedBy::Inbox | ResolvedBy::Terminal | ResolvedBy::Agent
                );
                if confirming && let Some(st) = self.keys.get_mut(&(agent_id.clone(), key.clone()))
                {
                    st.confirmed_gone = true;
                }
                let rid = if confirming {
                    self.open_request_for(&agent_id, &key)
                } else {
                    self.request_id_for(&agent_id, &key)
                };
                rid.map(|rid| self.resolve_request(&rid, by))
                    .unwrap_or_default()
            }
            Observation::DialogGone { agent_id, key } => {
                if let Some(st) = self.keys.get_mut(&(agent_id, key)) {
                    st.confirmed_gone = true;
                }
                vec![]
            }
            Observation::RequestEndedById { request_id, by } => {
                self.end_by_id(&request_id, by, None, None)
            }
            Observation::RequestEndedWithReason {
                request_id,
                by,
                reason,
                message,
            } => self.end_by_id(&request_id, by, reason, message),
            Observation::RequestEndedIfOpen { request_id, by } => {
                let open = self
                    .requests
                    .get(&request_id)
                    .is_some_and(|e| e.req.status == RequestStatus::Open);
                if open {
                    self.apply(Observation::RequestEndedById { request_id, by })
                } else {
                    vec![]
                }
            }
            Observation::DialogGoneById { request_id } => {
                self.mark_gone_by_id(&request_id);
                vec![]
            }
            Observation::FallbackSeen(o) => {
                let structured = self
                    .agents
                    .get(&o.agent_id)
                    .and_then(|a| a.pending.as_ref())
                    .is_some_and(|p| p.kind != RequestKind::BlockedUnparsed);
                if structured {
                    vec![]
                } else {
                    self.request_seen(o)
                }
            }
            Observation::FallbackEnded {
                agent_id,
                key,
                request_id,
            } => {
                let still_fallback = self.requests.get(&request_id).is_some_and(|e| {
                    e.req.kind == RequestKind::BlockedUnparsed
                        && e.req.answer_path == AnswerPath::None
                });
                if let Some(k) = self.keys.get_mut(&(agent_id, key))
                    && k.last_request.as_deref() == Some(request_id.as_str())
                {
                    k.confirmed_gone = true;
                }
                if still_fallback {
                    self.resolve_request(&request_id, ResolvedBy::Terminal)
                } else {
                    vec![]
                }
            }
        }
    }

    /// Ends a request by id. A resolution that confirms the dialog is gone
    /// (`Inbox`, `Terminal`, `Agent`) marks its key gone first.
    fn end_by_id(
        &mut self,
        request_id: &str,
        by: ResolvedBy,
        reason: Option<ResolveReason>,
        message: Option<String>,
    ) -> Vec<Change> {
        if !self.requests.contains_key(request_id) {
            return vec![];
        }
        if matches!(
            by,
            ResolvedBy::Inbox | ResolvedBy::Terminal | ResolvedBy::Agent
        ) {
            self.mark_gone_by_id(request_id);
        }
        self.resolve_request_with(request_id, by, reason, message)
    }

    /// Resolves an unresolved request without a reason. See
    /// `resolve_request_with`.
    pub fn resolve_request(&mut self, request_id: &str, by: ResolvedBy) -> Vec<Change> {
        self.resolve_request_with(request_id, by, None, None)
    }

    /// Resolves an unresolved request. `by` is taken as reported: the adapter
    /// decides between `Inbox` and `Terminal`. An `Inbox` resolution of a
    /// claimed request carries the claimed option. `reason` refines `by`;
    /// `message` is text a source reported for the user.
    pub fn resolve_request_with(
        &mut self,
        request_id: &str,
        by: ResolvedBy,
        reason: Option<ResolveReason>,
        message: Option<String>,
    ) -> Vec<Change> {
        let Some(e) = self.requests.remove(request_id) else {
            return vec![];
        };
        let option_id = match (by, &e.claimed) {
            (ResolvedBy::Inbox, Some(Answer::Option(o))) => Some(o.clone()),
            _ => None,
        };
        let answer_id = e.claimed.as_ref().and(e.claimed_by.clone());
        let mut unique = Vec::new();
        for (id, k) in self.keys.iter_mut() {
            if k.open_request.as_deref() == Some(request_id) {
                k.open_request = None;
                if !k.reusable {
                    unique.push(id.clone());
                }
            }
        }
        for id in unique {
            self.retire(id);
        }
        let mut out = vec![Change::RequestResolved {
            request_id: request_id.to_string(),
            agent_id: e.req.agent_id.clone(),
            by,
            option_id,
            reason,
            message,
            answer_id,
        }];
        if let Some(a) = self.agents.get_mut(&e.req.agent_id)
            && a.pending.as_ref().map(|p| p.id.as_str()) == Some(request_id)
        {
            a.pending = None;
            out.push(Change::AgentUpdated(a.clone()));
        }
        out
    }

    /// Remembers a resolved non-reusable key and forgets the oldest ones past
    /// the cap. Such a key never reopens, so its state is only a tombstone.
    fn retire(&mut self, id: (String, CorrelationKey)) {
        self.next_tomb += 1;
        let token = self.next_tomb;
        let Some(k) = self.keys.get_mut(&id) else { return };
        k.tomb = token;
        self.retired.push_back((id.0, id.1, token));
        while self.retired.len() > RETIRED_KEYS_CAP {
            let Some((a, key, t)) = self.retired.pop_front() else { break };
            let old = (a, key);
            if self.keys.get(&old).is_some_and(|k| k.tomb == t && k.open_request.is_none() && !k.reusable) {
                self.keys.remove(&old);
            }
        }
    }

    fn mark_gone_by_id(&mut self, request_id: &str) {
        for k in self.keys.values_mut() {
            if k.last_request.as_deref() == Some(request_id) {
                k.confirmed_gone = true;
            }
        }
    }

    fn open_request_for(&self, agent_id: &str, key: &CorrelationKey) -> Option<String> {
        self.keys
            .get(&(agent_id.to_string(), key.clone()))
            .and_then(|k| k.open_request.clone())
    }

    /// The agent's open request whose primary key is `key`. An alias left
    /// behind by an upgrade is skipped.
    pub fn request_id_for(&self, agent_id: &str, key: &CorrelationKey) -> Option<String> {
        self.open_request_for(agent_id, key)
            .filter(|rid| self.requests.get(rid).is_some_and(|e| e.key == *key))
    }

    pub fn pending_key(&self, agent_id: &str) -> Option<(String, CorrelationKey, RequestKind)> {
        let p = self.agents.get(agent_id)?.pending.as_ref()?;
        let e = self.requests.get(&p.id)?;
        Some((p.id.clone(), e.key.clone(), e.req.kind))
    }

    fn migrate(&mut self, from: &str, to: &str) -> Vec<Change> {
        if from == to || !self.agents.contains_key(from) || !self.agents.contains_key(to) {
            return vec![];
        }
        let mut out = Vec::new();
        let moving = self.agents.get(from).and_then(|a| a.pending.clone());
        if let Some(p) = moving {
            match self.agents.get(to).and_then(|a| a.pending.clone()) {
                Some(q)
                    if q.kind == RequestKind::BlockedUnparsed
                        && q.status == RequestStatus::Open =>
                {
                    out.extend(
                        self.resolve_request(&q.id, ResolvedBy::Superseded)
                            .into_iter()
                            .filter(|c| !matches!(c, Change::AgentUpdated(_))),
                    );
                }
                Some(_) => {
                    let by = if p.status == RequestStatus::Answering {
                        ResolvedBy::Uncertain
                    } else {
                        ResolvedBy::Lost
                    };
                    out.extend(
                        self.resolve_request(&p.id, by)
                            .into_iter()
                            .filter(|c| !matches!(c, Change::AgentUpdated(_))),
                    );
                    out.extend(self.agent_gone(from));
                    return out;
                }
                None => {}
            }
            if let Some(e) = self.requests.get_mut(&p.id) {
                e.req.agent_id = to.to_string();
            }
            let moved: Vec<(String, CorrelationKey)> = self
                .keys
                .keys()
                .filter(|(a, _)| a == from)
                .cloned()
                .collect();
            for (a, k) in moved {
                let mut st = self.keys.remove(&(a, k.clone())).expect("listed above");
                st.agent_id = to.to_string();
                // A leftover state on the target (an earlier, resolved
                // occurrence) must not hide the live request or a newer
                // tombstone: the source's whole state wins when it holds an
                // open request or has a higher generation.
                match self.keys.entry((to.to_string(), k)) {
                    Entry::Vacant(v) => {
                        v.insert(st);
                    }
                    Entry::Occupied(mut o) => {
                        let generation = o.get().generation.max(st.generation);
                        if st.open_request.is_some() || st.generation > o.get().generation {
                            o.insert(st);
                        }
                        o.get_mut().generation = generation;
                    }
                }
            }
            // The moved keys keep their place in the eviction order under
            // the target. An entry only counts while the state under its key
            // still carries its token: a target state that was replaced (or
            // kept over the source's) leaves its old entries stale.
            for r in self.retired.iter_mut().filter(|(a, _, _)| a == from) {
                r.0 = to.to_string();
            }
            let keys = &self.keys;
            self.retired
                .retain(|(a, k, t)| keys.get(&(a.clone(), k.clone())).is_some_and(|s| s.tomb == *t));
            let req = self
                .requests
                .get(&p.id)
                .map(|e| e.req.clone())
                .expect("moved request");
            self.seen.remove(to);
            let a = self.agents.get_mut(to).expect("checked above");
            a.pending = Some(req);
            if a.state != AgentState::NeedsYou {
                a.state = AgentState::NeedsYou;
                a.state_since = Utc::now();
            }
            out.push(Change::AgentUpdated(a.clone()));
        }
        // The request moved: nothing is resolved here.
        self.agents.remove(from);
        self.keys.retain(|_, k| k.agent_id != from);
        self.retired.retain(|(a, _, _)| a != from);
        self.seen.remove(from);
        out.push(Change::AgentRemoved(from.to_string()));
        out
    }

    fn upsert_agent(&mut self, mut o: AgentObs) -> Vec<Change> {
        let now = Utc::now();
        o.cwd = o.cwd.map(cut_cwd);
        // `Unknown` is a source outage, not a state change: the seen marker
        // survives it.
        if o.state != AgentState::Done && o.state != AgentState::Unknown {
            self.seen.remove(&o.id);
        } else if o.state == AgentState::Done && self.seen.contains(&o.id) {
            o.state = AgentState::Idle;
        }
        let (pending, state_since) = match self.agents.get(&o.id) {
            Some(a) => (
                a.pending.clone(),
                if a.state == o.state {
                    a.state_since
                } else {
                    now
                },
            ),
            None => (None, now),
        };
        // Only for an agent with nothing to answer (PROTOCOL.md §6.2).
        let waiting_on = o.waiting_on.filter(|_| pending.is_none());
        let agent = Agent {
            id: o.id.clone(),
            machine_id: self.machine_id.clone(),
            source: o.source,
            kind: o.kind,
            title: o.title,
            cwd: o.cwd,
            project: o.project,
            state: o.state,
            state_since,
            failed: o.failed,
            last_message: o.last_message,
            pending,
            can_send: o.can_send,
            role: o.role,
            parent_title: o.parent_title,
            incarnation: self.incarnations.get(&o.id).cloned(),
            waiting_on,
            open: o.open,
        };
        if self.agents.get(&o.id) == Some(&agent) {
            return vec![];
        }
        self.agents.insert(o.id, agent.clone());
        vec![Change::AgentUpdated(agent)]
    }

    fn agent_gone(&mut self, agent_id: &str) -> Vec<Change> {
        let Some(agent) = self.agents.get(agent_id) else {
            return vec![];
        };
        let mut out = Vec::new();
        if let Some(p) = agent.pending.clone() {
            let by = if p.status == RequestStatus::Answering {
                ResolvedBy::Uncertain
            } else {
                ResolvedBy::Lost
            };
            out.extend(
                self.resolve_request(&p.id, by)
                    .into_iter()
                    .filter(|c| !matches!(c, Change::AgentUpdated(_))),
            );
        }
        self.agents.remove(agent_id);
        self.incarnations.remove(agent_id);
        self.keys.retain(|_, k| k.agent_id != agent_id);
        self.retired.retain(|(a, _, _)| a != agent_id);
        self.seen.remove(agent_id);
        out.push(Change::AgentRemoved(agent_id.to_string()));
        out
    }

    fn request_seen(&mut self, o: RequestObs) -> Vec<Change> {
        let o = o.bounded();
        let Some(agent) = self.agents.get(&o.agent_id) else {
            return vec![];
        };
        let pending = agent.pending.clone();

        // 1. Same key with an open request: update it in place.
        if let Some(rid) = self.open_request_for(&o.agent_id, &o.key) {
            // An alias left by an upgrade must not overwrite structured content.
            if self.requests.get(&rid).is_some_and(|e| e.key != o.key) {
                return vec![];
            }
            return self.update_request(&rid, &o);
        }
        // 2. Replay of a resolved occurrence: its dialog was never confirmed
        //    gone, or its key is unique per occurrence and so never reopens.
        if let Some(k) = self.keys.get(&(o.agent_id.clone(), o.key.clone()))
            && k.generation > 0
            && (!k.confirmed_gone || !k.reusable)
        {
            return vec![];
        }
        // 3. Upgrade a fallback request in place.
        if let (Some(p), Some(from)) = (&pending, &o.upgrade_from)
            && p.status == RequestStatus::Open
            && self.open_request_for(&o.agent_id, from).as_deref() == Some(p.id.as_str())
        {
            let rid = p.id.clone();
            // Keep `from` aliased to the request so replays of it are ignored.
            self.claim_key(&o.key, &o.agent_id, &rid, o.reusable_key);
            if let Some(e) = self.requests.get_mut(&rid) {
                e.key = o.key.clone();
            }
            return self.update_request(&rid, &o);
        }
        let mut out = Vec::new();
        // 4. A different request on the same agent supersedes the pending one.
        if let Some(p) = pending {
            let by = if p.status == RequestStatus::Answering {
                ResolvedBy::Uncertain
            } else {
                ResolvedBy::Superseded
            };
            out.extend(self.resolve_request(&p.id, by));
        }
        // 5. Open a new occurrence. A new request means the agent's next
        //    `done` is a new completion, so the seen marker no longer applies.
        self.seen.remove(&o.agent_id);
        self.next_id += 1;
        let rid = format!("r{}", self.next_id);
        let req = Request {
            id: rid.clone(),
            revision: 1,
            agent_id: o.agent_id.clone(),
            kind: o.kind,
            status: RequestStatus::Open,
            answer_path: o.answer_path,
            title: o.title.clone(),
            detail: o.detail.clone(),
            options: o.options.clone(),
            questions: o.questions.clone(),
            free_text: o.free_text,
            raw_screen: o.raw_screen.clone(),
            opened_at: Utc::now(),
            evidence: o.evidence.clone(),
        };
        self.claim_key(&o.key, &o.agent_id, &rid, o.reusable_key);
        self.requests.insert(
            rid.clone(),
            ReqEntry {
                req: req.clone(),
                key: o.key,
                ready: o.ready,
                claimed: None,
                claimed_by: None,
            },
        );
        let a = self
            .agents
            .get_mut(&o.agent_id)
            .expect("agent checked above");
        if a.state != AgentState::NeedsYou {
            a.state = AgentState::NeedsYou;
            a.state_since = Utc::now();
        }
        a.pending = Some(req.clone());
        a.waiting_on = None;
        out.push(Change::RequestOpened(req));
        out.push(Change::AgentUpdated(a.clone()));
        out
    }

    fn claim_key(&mut self, key: &CorrelationKey, agent_id: &str, rid: &str, reusable: bool) {
        let k = self
            .keys
            .entry((agent_id.to_string(), key.clone()))
            .or_default();
        k.agent_id = agent_id.to_string();
        k.reusable = reusable;
        k.generation += 1;
        k.open_request = Some(rid.to_string());
        k.last_request = Some(rid.to_string());
        k.confirmed_gone = false;
    }

    fn update_request(&mut self, rid: &str, o: &RequestObs) -> Vec<Change> {
        let Some(e) = self.requests.get_mut(rid) else {
            return vec![];
        };
        // Content is frozen while a claimed answer is in flight, so what the
        // user approved cannot change before delivery.
        if e.req.status == RequestStatus::Answering {
            e.ready = o.ready;
            return vec![];
        }
        let before = e.req.clone();
        let semantic_changed = e.req.kind != o.kind
            || e.req.answer_path != o.answer_path
            || e.req.title != o.title
            || e.req.detail != o.detail
            || e.req.options != o.options
            || e.req.questions != o.questions
            || e.req.free_text != o.free_text
            || e.req.evidence != o.evidence;
        if semantic_changed {
            e.req.revision = e
                .req
                .revision
                .checked_add(1)
                .expect("request revision overflow");
        }
        e.req.kind = o.kind;
        if e.req.status == RequestStatus::Open {
            e.req.answer_path = o.answer_path;
        }
        e.req.title = o.title.clone();
        e.req.detail = o.detail.clone();
        e.req.options = o.options.clone();
        e.req.questions = o.questions.clone();
        e.req.free_text = o.free_text;
        e.req.raw_screen = o.raw_screen.clone();
        e.req.evidence = o.evidence.clone();
        e.ready = o.ready;
        if e.req == before {
            return vec![];
        }
        self.sync_pending(rid).into_iter().collect()
    }

    /// Copies the current request into its agent's `pending` field.
    pub(crate) fn sync_pending(&mut self, rid: &str) -> Option<Change> {
        let req = self.requests.get(rid)?.req.clone();
        let a = self.agents.get_mut(&req.agent_id)?;
        a.pending = Some(req);
        Some(Change::AgentUpdated(a.clone()))
    }
}

impl Registry {
    pub fn claim(
        &mut self,
        request_id: &str,
        answer: Answer,
        revision: Option<u64>,
    ) -> Result<(Request, Vec<Change>), ErrorCode> {
        let e = self
            .requests
            .get_mut(request_id)
            .ok_or(ErrorCode::RequestGone)?;
        match e.req.status {
            RequestStatus::Answering => return Err(ErrorCode::RequestBusy),
            RequestStatus::Resolved => return Err(ErrorCode::RequestGone),
            RequestStatus::Open => {}
            RequestStatus::Unknown => return Err(ErrorCode::NotAnswerable),
        }
        if !e.req.is_answerable() {
            return Err(ErrorCode::NotAnswerable);
        }
        if !e.ready {
            return Err(ErrorCode::RequestNotReady);
        }
        if revision.is_some_and(|revision| revision != e.req.revision) {
            return Err(ErrorCode::RequestChanged);
        }
        match &answer {
            Answer::Option(id) => {
                let valid = e
                    .req
                    .options
                    .iter()
                    .any(|o| &o.id == id && o.effect != Effect::Unknown);
                if !valid {
                    return Err(ErrorCode::BadRequest);
                }
            }
            Answer::Text(t) => {
                if !e.req.free_text
                    || t.trim().is_empty()
                    || acd_protocol::text::has_forbidden_chars(t)
                {
                    return Err(ErrorCode::BadRequest);
                }
            }
        }
        e.req.status = RequestStatus::Answering;
        e.claimed = Some(answer);
        let req = e.req.clone();
        Ok((req, self.sync_pending(request_id).into_iter().collect()))
    }

    pub fn release(&mut self, request_id: &str) -> Vec<Change> {
        let Some(e) = self.requests.get_mut(request_id) else {
            return vec![];
        };
        if e.req.status != RequestStatus::Answering {
            return vec![];
        }
        e.req.status = RequestStatus::Open;
        e.claimed = None;
        e.claimed_by = None;
        self.sync_pending(request_id).into_iter().collect()
    }

    /// Records which `request.answer` holds the claim on `request_id`, so its
    /// resolution can name it (`request.resolved.answer_id`).
    pub fn note_claim(&mut self, request_id: &str, command_id: &str) {
        if let Some(e) = self.requests.get_mut(request_id) {
            e.claimed_by = Some(command_id.to_owned());
        }
    }

    /// `incarnation` is the one the client last saw. An agent that has one
    /// takes only a send that carries it: the id may now name another agent.
    pub fn check_send(
        &self,
        agent_id: &str,
        text: &str,
        incarnation: Option<&str>,
    ) -> Result<Agent, ErrorCode> {
        let a = self.agents.get(agent_id).ok_or(ErrorCode::AgentGone)?;
        if a.incarnation.is_some() && a.incarnation.as_deref() != incarnation {
            return Err(ErrorCode::AgentGone);
        }
        if !a.can_send {
            return Err(ErrorCode::NotSupported);
        }
        if text.trim().is_empty() || acd_protocol::text::has_forbidden_chars(text) {
            return Err(ErrorCode::BadRequest);
        }
        if a.pending.is_some() || a.state == AgentState::NeedsYou {
            return Err(ErrorCode::AgentBusy);
        }
        Ok(a.clone())
    }

    pub fn mark_seen(&mut self, agent_id: &str) -> Result<Vec<Change>, ErrorCode> {
        let a = self.agents.get_mut(agent_id).ok_or(ErrorCode::AgentGone)?;
        if a.state != AgentState::Done {
            return Ok(vec![]);
        }
        a.state = AgentState::Idle;
        a.state_since = Utc::now();
        self.seen.insert(agent_id.to_string());
        Ok(vec![Change::AgentUpdated(a.clone())])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claim_of_unknown_status_is_not_answerable_and_remains_unclaimed() {
        let mut registry = Registry::new("machine".into());
        registry.requests.insert(
            "request".into(),
            ReqEntry {
                req: Request {
                    id: "request".into(),
                    revision: 1,
                    agent_id: "agent".into(),
                    kind: RequestKind::Permission,
                    status: RequestStatus::Unknown,
                    answer_path: AnswerPath::Hook,
                    title: "title".into(),
                    detail: "detail".into(),
                    options: vec![],
                    questions: None,
                    free_text: false,
                    raw_screen: None,
                    opened_at: Utc::now(),
                    evidence: Vec::new(),
                },
                key: CorrelationKey("key".into()),
                ready: true,
                claimed: None,
                claimed_by: None,
            },
        );

        assert_eq!(
            registry.claim("request", Answer::Option("allow".into()), None),
            Err(ErrorCode::NotAnswerable)
        );
        assert_eq!(
            registry.request("request").unwrap().status,
            RequestStatus::Unknown
        );
        assert!(registry.requests["request"].claimed.is_none());
    }

    fn upsert(registry: &mut Registry) {
        registry.apply(Observation::AgentUpsert(AgentObs {
            id: "agent".into(),
            source: Source::Herdr,
            kind: AgentKind::Claude,
            title: "agent".into(),
            cwd: Some("/work".into()),
            project: None,
            state: AgentState::Working,
            failed: false,
            last_message: None,
            can_send: true,
            role: AgentRole::Main,
            parent_title: None,
            waiting_on: None,
            open: None,
        }));
    }

    fn question_obs(text: &str, label: &str, n: usize) -> RequestObs {
        let option = |i: usize| RequestOption {
            id: format!("o{i}"),
            label: label.into(),
            description: Some(label.repeat(2)),
            effect: Effect::Choose,
            confirm: false,
        };
        let questions: Vec<Question> = (0..n)
            .map(|q| Question {
                id: format!("q{q}"),
                header: None,
                text: text.into(),
                multi_select: false,
                options: (0..9).map(option).collect(),
            })
            .collect();
        RequestObs {
            agent_id: "agent".into(),
            key: CorrelationKey("key".into()),
            upgrade_from: None,
            kind: RequestKind::Question,
            answer_path: AnswerPath::Keys,
            title: "Question".into(),
            detail: text.into(),
            options: questions[0].options.clone(),
            questions: Some(questions),
            free_text: false,
            raw_screen: None,
            ready: true,
            reusable_key: true,
            evidence: Vec::new(),
        }
    }

    /// Four questions at their per-field caps, in characters JSON escapes,
    /// encode to about 99 KB, and a client keeps no agent over 64 KiB
    /// (PROTOCOL.md), so it dropped the connection on every snapshot for as
    /// long as the question was pending. Too large to show whole means
    /// read-only, as for a cut command.
    #[test]
    fn a_request_too_large_for_the_agent_limit_is_published_read_only() {
        let mut registry = Registry::new("machine".into());
        upsert(&mut registry);
        let quote = "\"".repeat(4000);
        registry.apply(Observation::RequestSeen(question_obs(&quote, &"\"".repeat(199), 4)));
        let agent = registry.agents().remove(0);
        let size = serde_json::to_vec(&agent).unwrap().len();
        assert!(size <= MAX_AGENT_BYTES, "{size} bytes");
        let pending = agent.pending.expect("the request is still shown");
        assert!(!pending.is_answerable());
        assert_eq!(pending.answer_path, AnswerPath::None);
        assert!(pending.options.is_empty() && pending.questions.is_none());
        assert!(pending.detail.contains("too large"));
    }

    /// A T3 worktree path, a herdr cwd and a hook session cwd are as long as
    /// their sender says; one over 64 KiB made every client drop the agent's
    /// machine, for as long as the agent existed.
    #[test]
    fn an_agent_with_a_huge_cwd_is_published_within_the_agent_limit() {
        let mut registry = Registry::new("machine".into());
        registry.apply(Observation::AgentUpsert(AgentObs {
            id: "agent".into(),
            source: Source::T3,
            kind: AgentKind::Claude,
            title: "agent".into(),
            cwd: Some("é".repeat(70_000)),
            project: None,
            state: AgentState::Working,
            failed: false,
            last_message: None,
            can_send: true,
            role: AgentRole::Main,
            parent_title: None,
            waiting_on: None,
            open: None,
        }));
        let agent = registry.agents().remove(0);
        assert!(serde_json::to_vec(&agent).unwrap().len() <= MAX_AGENT_BYTES);
        assert_eq!(agent.cwd.unwrap().len(), 8 * 1024, "cut at 8 KiB encoded");
        upsert(&mut registry);
        assert_eq!(registry.agents()[0].cwd.as_deref(), Some("/work"));
    }

    /// The two caps have to add up: a request just under the request cap on
    /// an agent whose cwd is as long as the cwd cap allows, whichever of the
    /// two the registry saw last.
    #[test]
    fn the_request_cap_and_the_cwd_cap_together_stay_within_the_agent_limit() {
        let screen = |n: usize| RequestObs {
            agent_id: "agent".into(),
            key: CorrelationKey("key".into()),
            upgrade_from: None,
            kind: RequestKind::BlockedUnparsed,
            answer_path: AnswerPath::None,
            title: "t".repeat(200),
            detail: "d".into(),
            options: vec![],
            questions: None,
            free_text: false,
            raw_screen: Some("x".repeat(n)),
            ready: false,
            reusable_key: true,
            evidence: Vec::new(),
        };
        let agent_with = |cwd: String| AgentObs {
            id: "agent".into(),
            source: Source::Herdr,
            kind: AgentKind::Claude,
            title: "😀".repeat(200),
            cwd: Some(cwd),
            project: Some("😀".repeat(200)),
            state: AgentState::Working,
            failed: false,
            last_message: Some("😀".repeat(500)),
            can_send: true,
            role: AgentRole::Main,
            parent_title: Some("😀".repeat(200)),
            waiting_on: None,
            open: None,
        };
        for cwd in ["😀".repeat(5000), "\"".repeat(5000)] {
            for screen_len in [40_000, 48_000] {
                // The request last, then the agent last.
                let mut a = Registry::new("machine".into());
                a.apply(Observation::AgentUpsert(agent_with("/w".into())));
                a.apply(Observation::RequestSeen(screen(screen_len)));
                a.apply(Observation::AgentUpsert(agent_with(cwd.clone())));
                let mut b = Registry::new("machine".into());
                b.apply(Observation::AgentUpsert(agent_with(cwd.clone())));
                b.apply(Observation::RequestSeen(screen(screen_len)));
                for registry in [a, b] {
                    let agent = registry.agents().remove(0);
                    let size = serde_json::to_vec(&agent).unwrap().len();
                    assert!(size <= MAX_AGENT_BYTES, "{size} bytes (screen {screen_len})");
                }
            }
        }
    }

    #[test]
    fn a_request_within_the_agent_limit_is_published_unchanged() {
        let mut registry = Registry::new("machine".into());
        upsert(&mut registry);
        let obs = question_obs("Which one?", "Option", 1);
        registry.apply(Observation::RequestSeen(obs.clone()));
        let pending = registry.agents().remove(0).pending.unwrap();
        assert!(pending.is_answerable());
        assert_eq!(pending.questions, obs.questions);
        assert_eq!(pending.detail, obs.detail);
    }

    #[test]
    #[should_panic(expected = "request revision overflow")]
    fn semantic_revision_overflow_panics_instead_of_wrapping() {
        let mut registry = Registry::new("machine".into());
        registry.apply(Observation::AgentUpsert(AgentObs {
            id: "agent".into(),
            source: Source::Herdr,
            kind: AgentKind::Claude,
            title: "agent".into(),
            cwd: None,
            project: None,
            state: AgentState::Working,
            failed: false,
            last_message: None,
            can_send: true,
            role: AgentRole::Main,
            parent_title: None,
            waiting_on: None,
            open: None,
        }));
        let mut request = RequestObs {
            agent_id: "agent".into(),
            key: CorrelationKey("key".into()),
            upgrade_from: None,
            kind: RequestKind::Permission,
            answer_path: AnswerPath::Hook,
            title: "title".into(),
            detail: "first".into(),
            options: vec![],
            questions: None,
            free_text: false,
            raw_screen: None,
            ready: true,
            reusable_key: true,
            evidence: Vec::new(),
        };
        registry.apply(Observation::RequestSeen(request.clone()));
        let id = registry.agents()[0].pending.as_ref().unwrap().id.clone();
        registry.requests.get_mut(&id).unwrap().req.revision = u64::MAX;
        request.detail = "second".into();
        registry.apply(Observation::RequestSeen(request));
    }
}
