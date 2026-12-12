use chrono::{DateTime, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub type Timestamp = DateTime<Utc>;

/// RFC 3339 UTC with millisecond precision, as required by acd/1.
pub(crate) mod ts {
    use chrono::{DateTime, SecondsFormat, SubsecRound, Utc};
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(t: &DateTime<Utc>, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&t.to_rfc3339_opts(SecondsFormat::Millis, true))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<DateTime<Utc>, D::Error> {
        let s = String::deserialize(d)?;
        DateTime::parse_from_rfc3339(&s)
            // The wire has millisecond precision (PROTOCOL.md): a finer
            // time is cut on the way in, so parse(serialise(x)) == x.
            .map(|t| t.with_timezone(&Utc).trunc_subsecs(3))
            .map_err(serde::de::Error::custom)
    }
}

/// `ts`, for an optional timestamp.
pub(crate) mod ts_opt {
    use chrono::{DateTime, SecondsFormat, Utc};
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(t: &Option<DateTime<Utc>>, s: S) -> Result<S::Ok, S::Error> {
        match t {
            Some(t) => s.serialize_str(&t.to_rfc3339_opts(SecondsFormat::Millis, true)),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<DateTime<Utc>>, D::Error> {
        Option::<String>::deserialize(d)?
            .map(|s| {
                DateTime::parse_from_rfc3339(&s)
                    .map(|t| t.with_timezone(&Utc))
                    .map_err(serde::de::Error::custom)
            })
            .transpose()
    }
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Herdr,
    T3,
    Hooks,
    /// A local producer that publishes its own questions over `hook.sock`.
    External,
    #[serde(other)]
    Unknown,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum AgentKind {
    Claude,
    Codex,
    Other,
    #[serde(other)]
    Unknown,
}

/// Whether an agent is a thread the user works in or one an agent spawned.
/// Clients that predate the field treat every agent as `main`.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(
    Serialize, Deserialize, JsonSchema, Clone, Copy, Debug, Default, PartialEq, Eq, Hash,
)]
#[serde(rename_all = "snake_case")]
pub enum AgentRole {
    Subagent,
    #[default]
    #[serde(other)]
    Main,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum AgentState {
    Working,
    NeedsYou,
    Done,
    Idle,
    #[serde(other)]
    Unknown,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum RequestKind {
    Permission,
    Question,
    BlockedUnparsed,
    #[serde(other)]
    Unknown,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum RequestStatus {
    Open,
    Answering,
    Resolved,
    #[serde(other)]
    Unknown,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum AnswerPath {
    Hook,
    Keys,
    T3,
    /// The answer is queued for the producer that published the request.
    External,
    None,
    #[serde(other)]
    Unknown,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    Allow,
    AllowAlways,
    Deny,
    Choose,
    #[serde(other)]
    Unknown,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum ResolvedBy {
    Inbox,
    Terminal,
    Agent,
    Superseded,
    Uncertain,
    Lost,
    #[serde(other)]
    Unknown,
}

/// Why a request resolved the way it did, when that matters to the user.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum ResolveReason {
    /// A key may have landed in the agent's input box (spec §6.2).
    StrayKeystroke,
    /// The producer refused the answer before acting on it.
    Rejected,
    #[serde(other)]
    Unknown,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum SourceState {
    Ok,
    Degraded,
    Disabled,
    Unconfigured,
    #[serde(other)]
    Unknown,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Serialize, Deserialize, JsonSchema, Clone, Debug, PartialEq, Eq)]
pub struct SourceStatus {
    pub state: SourceState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

impl SourceStatus {
    pub fn unconfigured() -> Self {
        Self {
            state: SourceState::Unconfigured,
            message: None,
        }
    }
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Serialize, Deserialize, JsonSchema, Clone, Debug, PartialEq, Eq)]
pub struct Sources {
    pub hooks: SourceStatus,
    pub herdr: SourceStatus,
    pub t3: SourceStatus,
    /// Whether this daemon serves the producer API on `hook.sock`. Absent
    /// from older daemons, which read as `false`.
    #[serde(default)]
    pub external: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Serialize, Deserialize, JsonSchema, Clone, Debug, PartialEq, Eq)]
pub struct Machine {
    pub id: String,
    pub name: String,
    pub acd_version: String,
    pub sources: Sources,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Serialize, Deserialize, JsonSchema, Clone, Debug, PartialEq, Eq)]
pub struct RequestOption {
    pub id: String,
    pub label: String,
    pub description: Option<String>,
    pub effect: Effect,
    /// Clients ask for a second tap before sending this option.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub confirm: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Serialize, Deserialize, JsonSchema, Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub id: String,
    pub header: Option<String>,
    pub text: String,
    pub multi_select: bool,
    pub options: Vec<RequestOption>,
}

/// Material the source supplied next to a request, so the user can judge it
/// without leaving the inbox. Additive: absent means none. A client shows
/// only the types it knows; an unknown `type` decodes as `unknown` and is
/// ignored. Evidence never widens what an answer approves: the request's
/// `detail` and options stay the authority.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Serialize, Deserialize, JsonSchema, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RequestEvidence {
    /// The exact command a permission would run, escaped as the detail
    /// shows it (`command` equals the command lines of `detail`), and the
    /// directory the source reported it runs in. Sent only when the
    /// directory can be shown as is, with no control or invisible character.
    Command { command: String, cwd: String },
    #[serde(other)]
    Unknown,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Serialize, Deserialize, JsonSchema, Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub id: String,
    #[serde(default)]
    pub revision: u64,
    pub agent_id: String,
    pub kind: RequestKind,
    pub status: RequestStatus,
    pub answer_path: AnswerPath,
    pub title: String,
    pub detail: String,
    pub options: Vec<RequestOption>,
    pub questions: Option<Vec<Question>>,
    pub free_text: bool,
    pub raw_screen: Option<String>,
    #[serde(with = "ts")]
    #[schemars(with = "String", extend("format" = "date-time"))]
    #[cfg_attr(feature = "ts", ts(type = "string"))]
    pub opened_at: Timestamp,
    /// Additive: absent means none (older daemons and sources without it).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<RequestEvidence>,
}

impl Request {
    /// Spec §5: answerable iff a real answer path exists, the kind is not
    /// blocked_unparsed/unknown, and questions are exactly one single-select.
    pub fn is_answerable(&self) -> bool {
        if matches!(self.answer_path, AnswerPath::None | AnswerPath::Unknown) {
            return false;
        }
        match self.kind {
            RequestKind::Permission => true,
            RequestKind::Question => match &self.questions {
                Some(qs) => qs.len() == 1 && !qs[0].multi_select,
                None => false,
            },
            RequestKind::BlockedUnparsed | RequestKind::Unknown => false,
        }
    }
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Serialize, Deserialize, JsonSchema, Clone, Debug, PartialEq, Eq)]
pub struct Agent {
    pub id: String,
    pub machine_id: String,
    pub source: Source,
    pub kind: AgentKind,
    pub title: String,
    pub cwd: Option<String>,
    pub project: Option<String>,
    pub state: AgentState,
    #[serde(with = "ts")]
    #[schemars(with = "String", extend("format" = "date-time"))]
    #[cfg_attr(feature = "ts", ts(type = "string"))]
    pub state_since: Timestamp,
    pub failed: bool,
    pub last_message: Option<String>,
    pub pending: Option<Request>,
    pub can_send: bool,
    /// `subagent` for a thread another agent spawned (T3 lineage). Additive:
    /// absent means `main`.
    #[serde(default)]
    pub role: AgentRole,
    /// The parent thread's title, for a subagent when known.
    #[serde(default)]
    pub parent_title: Option<String>,
    /// Opaque. Changes whenever the agent behind `id` changes (herdr: another
    /// agent took the pane). Absent when the source cannot tell. A client
    /// echoes it in `agent.send`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub incarnation: Option<String>,
    /// Why the agent needs the user when there is no request to answer
    /// (T3: a background task waiting on the user), in the source's own
    /// words. Set only with `state: needs_you` and `pending: null`. Absent
    /// otherwise and from older daemons.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting_on: Option<String>,
    /// Where the user can open this agent in its source app. Absent when the
    /// source cannot say, and from older daemons.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<OpenTarget>,
}

impl Agent {
    /// A pane-backed question belongs to the herdr agent after migration.
    /// Read-only alone says nothing about binding (e.g. clipped permissions).
    pub fn has_hooks_only_question(&self) -> bool {
        self.source == Source::Hooks && self.kind == AgentKind::Claude
            && self.pending.as_ref().is_some_and(|r| {
                r.kind == RequestKind::Question && r.status == RequestStatus::Open
                    && r.answer_path == AnswerPath::None
            })
    }
}

/// A place in a source app that a client may open for the user. The client
/// builds the link itself from these parts; a daemon never sends a URL.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Serialize, Deserialize, JsonSchema, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OpenTarget {
    /// A T3 Code thread: `t3code://threads/<environment_id>/<thread_id>`.
    T3Thread { environment_id: String, thread_id: String },
    #[serde(other)]
    Unknown,
}
