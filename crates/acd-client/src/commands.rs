use std::collections::HashMap;
use std::fmt;

use acd_protocol::{ClientMessage, CommandResult, ErrorCode, Outcome as ProtocolOutcome};
use tokio::{sync::oneshot, time::Instant};

#[derive(Clone, PartialEq, Eq)]
pub enum Command {
    Answer {
        request_id: String,
        revision: u64,
        option_id: String,
    },
    /// A typed answer (`request.answer` with `text`).
    AnswerText {
        request_id: String,
        revision: u64,
        text: String,
    },
    Send {
        agent_id: String,
        text: String,
        /// The agent's `incarnation` as the user last saw it (PROTOCOL.md §4).
        incarnation: Option<String>,
    },
    MarkSeen {
        agent_id: String,
    },
}

/// Typed text and daemon messages stay out of `Debug` (voice spec §3.7):
/// lengths only.
impl fmt::Debug for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Answer { request_id, revision, option_id } => f
                .debug_struct("Answer")
                .field("request_id", request_id)
                .field("revision", revision)
                .field("option_id", option_id)
                .finish(),
            Self::AnswerText { request_id, revision, text } => f
                .debug_struct("AnswerText")
                .field("request_id", request_id)
                .field("revision", revision)
                .field("text_bytes", &text.len())
                .finish(),
            Self::Send { agent_id, text, incarnation } => f
                .debug_struct("Send")
                .field("agent_id", agent_id)
                .field("text_bytes", &text.len())
                .field("incarnation", incarnation)
                .finish(),
            Self::MarkSeen { agent_id } => f.debug_struct("MarkSeen").field("agent_id", agent_id).finish(),
        }
    }
}

impl fmt::Debug for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Delivered => f.write_str("Delivered"),
            Self::Done => f.write_str("Done"),
            Self::Failed { code, message } => f
                .debug_struct("Failed")
                .field("code", code)
                .field("message_bytes", &message.len())
                .finish(),
            Self::Uncertain => f.write_str("Uncertain"),
            Self::NotSent(n) => f.debug_tuple("NotSent").field(n).finish(),
        }
    }
}

impl Command {
    pub fn capability(&self) -> &'static str {
        match self {
            Self::Answer { .. } | Self::AnswerText { .. } => "answer",
            Self::Send { .. } => "send",
            Self::MarkSeen { .. } => "mark_seen",
        }
    }
}

#[derive(Clone, PartialEq)]
pub enum Outcome {
    Delivered,
    Done,
    Failed { code: ErrorCode, message: String },
    Uncertain,
    NotSent(NotSent),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotSent {
    Offline,
    NotAdvertised,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    Unknown,
    NotDelivered,
}

pub(crate) struct Inflight {
    pub cmd: Command,
    pub msg: ClientMessage,
    pub first_sent: Instant,
    pub retry_at: Option<Instant>,
    pub delivery: Delivery,
    pub cred: [u8; 32],
    pub reply: oneshot::Sender<Outcome>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AnswerOwner {
    ThisInbox,
    OtherInbox,
    Unknown,
}

/// Bounded, per-machine history for this daemon epoch.
const RECEIPT_HISTORY: usize = 256;

#[derive(Default)]
pub(crate) struct Commands {
    items: HashMap<String, Inflight>,
    /// Openings and local answer IDs survive a result until the later resolution.
    answers: std::collections::VecDeque<(String, Option<String>)>,
}

impl Commands {
    pub fn begin(
        &mut self,
        cmd: Command,
        reply: oneshot::Sender<Outcome>,
        caps: &[String],
        cred: [u8; 32],
        now: Instant,
    ) -> Option<ClientMessage> {
        if !caps.iter().any(|cap| cap == cmd.capability()) {
            let _ = reply.send(Outcome::NotSent(NotSent::NotAdvertised));
            return None;
        }
        let id = uuid::Uuid::new_v4().to_string();
        if let Command::Answer { request_id, .. } | Command::AnswerText { request_id, .. } = &cmd {
            self.remember(request_id, Some(id.clone()));
        }
        let mut msg = message(&cmd, id.clone());
        if !caps.iter().any(|cap| cap == "answer.revision")
            && let ClientMessage::RequestAnswer { revision, .. } = &mut msg
        {
            *revision = None;
        }
        self.items.insert(
            id.clone(),
            Inflight {
                cmd,
                msg: msg.clone(),
                first_sent: now,
                retry_at: None,
                delivery: Delivery::Unknown,
                cred,
                reply,
            },
        );
        Some(msg)
    }

    /// None records a live request.opened, never a snapshot taken mid-claim.
    pub fn remember(&mut self, request_id: &str, answer_id: Option<String>) {
        if self.answers.len() == RECEIPT_HISTORY {
            self.answers.pop_front();
        }
        self.answers.push_back((request_id.to_owned(), answer_id));
    }

    pub fn confirmed(&mut self, request_id: &str, answer_id: &str) -> AnswerOwner {
        // A resolution can arrive before the result, even after history eviction.
        let inflight = self.items.get(answer_id).is_some_and(|item| matches!(
            &item.cmd, Command::Answer { request_id: r, .. } | Command::AnswerText { request_id: r, .. }
                if r == request_id
        ));
        if inflight {
            self.finish(answer_id, Outcome::Delivered);
            return AnswerOwner::ThisInbox;
        }
        let mut known = AnswerOwner::Unknown;
        for (request, answer) in &self.answers {
            if request == request_id {
                if answer.as_deref() == Some(answer_id) {
                    return AnswerOwner::ThisInbox;
                }
                known = AnswerOwner::OtherInbox;
            }
        }
        known
    }

    pub fn on_result(&mut self, r: &CommandResult, now: Instant, t: &crate::Timing) {
        let Some(item) = self.items.get_mut(&r.id) else {
            return;
        };
        if r.ok {
            let outcome = if r.outcome == Some(ProtocolOutcome::Delivered) {
                Outcome::Delivered
            } else {
                Outcome::Done
            };
            self.finish(&r.id, outcome);
        } else {
            let code = r
                .error
                .as_ref()
                .map(|e| e.code)
                .unwrap_or(ErrorCode::BadRequest);
            let mut message = r
                .error
                .as_ref()
                .map(|e| e.message.clone())
                .unwrap_or_default();
            crate::session::clean(&mut message);
            if code == ErrorCode::RequestNotReady {
                item.delivery = Delivery::NotDelivered;
                let next = now + t.not_ready_interval;
                if next <= item.first_sent + t.not_ready_window {
                    item.retry_at = Some(next);
                } else {
                    self.finish(&r.id, Outcome::Failed { code, message });
                }
            } else {
                self.finish(&r.id, Outcome::Failed { code, message });
            }
        }
    }

    pub fn due(&mut self, now: Instant, caps: &[String], t: &crate::Timing) -> Vec<ClientMessage> {
        let due: Vec<_> = self
            .items
            .iter()
            .filter(|(_, i)| i.retry_at.is_some_and(|at| at <= now))
            .map(|(id, _)| id.clone())
            .collect();
        let mut messages = Vec::new();
        for id in due {
            let expired = now > self.items[&id].first_sent + t.not_ready_window;
            let missing = !caps
                .iter()
                .any(|cap| cap == self.items[&id].cmd.capability());
            let missing_revision = frame_requires_revision(&self.items[&id].msg)
                && !caps.iter().any(|cap| cap == "answer.revision");
            if expired {
                self.finish(
                    &id,
                    Outcome::Failed {
                        code: ErrorCode::RequestNotReady,
                        message: ErrorCode::RequestNotReady.describe().into(),
                    },
                );
            } else if missing || missing_revision {
                self.finish(&id, Outcome::Uncertain);
            } else {
                let i = self.items.get_mut(&id).unwrap();
                i.retry_at = None;
                i.delivery = Delivery::Unknown;
                messages.push(i.msg.clone());
            }
        }
        messages
    }

    pub fn next_due(&self) -> Option<Instant> {
        self.items.values().filter_map(|i| i.retry_at).min()
    }

    pub fn on_welcome(
        &mut self,
        change: crate::session::EpochChange,
        caps: &[String],
        now: Instant,
        t: &crate::Timing,
    ) -> Vec<ClientMessage> {
        if change == crate::session::EpochChange::New {
            self.answers.clear();
            self.revoke_all();
            return Vec::new();
        }
        let ids: Vec<_> = self.items.keys().cloned().collect();
        let mut resend = Vec::new();
        for id in ids {
            let Some(i) = self.items.get(&id) else {
                continue;
            };
            if i.delivery == Delivery::NotDelivered {
                continue;
            }
            if now.saturating_duration_since(i.first_sent) > t.stale_inflight
                || !caps.iter().any(|cap| cap == i.cmd.capability())
                || (frame_requires_revision(&i.msg)
                    && !caps.iter().any(|cap| cap == "answer.revision"))
            {
                self.finish(&id, Outcome::Uncertain);
            } else {
                resend.push(i.msg.clone());
            }
        }
        let retry_ids: Vec<_> = self
            .items
            .iter()
            .filter(|(_, i)| i.delivery == Delivery::NotDelivered)
            .map(|(id, _)| id.clone())
            .collect();
        for id in retry_ids {
            let item = self.items.get(&id).unwrap();
            if now > item.first_sent + t.not_ready_window {
                self.finish(
                    &id,
                    Outcome::Failed {
                        code: ErrorCode::RequestNotReady,
                        message: ErrorCode::RequestNotReady.describe().into(),
                    },
                );
            } else if item.retry_at.is_none_or(|at| at <= now) {
                if !caps.iter().any(|cap| cap == item.cmd.capability())
                    || (frame_requires_revision(&item.msg)
                        && !caps.iter().any(|cap| cap == "answer.revision"))
                {
                    self.finish(&id, Outcome::Uncertain);
                } else {
                    let item = self.items.get_mut(&id).unwrap();
                    item.retry_at = None;
                    item.delivery = Delivery::Unknown;
                    resend.push(item.msg.clone());
                }
            }
        }
        resend
    }

    pub fn revoke_all(&mut self) {
        let ids: Vec<_> = self.items.keys().cloned().collect();
        for id in ids {
            self.finish(&id, Outcome::Uncertain);
        }
    }

    pub fn revoke_other_creds(&mut self, cred: [u8; 32]) {
        let ids: Vec<_> = self
            .items
            .iter()
            .filter(|(_, i)| i.cred != cred)
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            self.finish(&id, Outcome::Uncertain);
        }
    }

    fn finish(&mut self, id: &str, outcome: Outcome) {
        if let Some(item) = self.items.remove(id) {
            let _ = item.reply.send(outcome);
        }
    }
}

fn message(cmd: &Command, id: String) -> ClientMessage {
    match cmd {
        Command::Answer {
            request_id,
            option_id,
            revision,
        } => ClientMessage::RequestAnswer {
            id,
            request_id: request_id.clone(),
            revision: Some(*revision),
            option_id: Some(option_id.clone()),
            text: None,
        },
        Command::AnswerText {
            request_id,
            revision,
            text,
        } => ClientMessage::RequestAnswer {
            id,
            request_id: request_id.clone(),
            revision: Some(*revision),
            option_id: None,
            text: Some(text.clone()),
        },
        Command::Send { agent_id, text, incarnation } => ClientMessage::AgentSend {
            id,
            agent_id: agent_id.clone(),
            text: text.clone(),
            incarnation: incarnation.clone(),
        },
        Command::MarkSeen { agent_id } => ClientMessage::AgentMarkSeen {
            id,
            agent_id: agent_id.clone(),
        },
    }
}

fn frame_requires_revision(msg: &ClientMessage) -> bool {
    matches!(
        msg,
        ClientMessage::RequestAnswer {
            revision: Some(_),
            ..
        }
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn caps() -> Vec<String> {
        vec!["answer".into(), "send".into(), "mark_seen".into()]
    }
    fn t() -> crate::Timing {
        crate::Timing::default()
    }
    fn answer() -> Command {
        Command::Answer {
            request_id: "r".into(),
            revision: 7,
            option_id: "o".into(),
        }
    }
    fn not_ready(id: &str) -> CommandResult {
        CommandResult::err(id, ErrorCode::RequestNotReady, "m")
    }
    fn id_of(m: &ClientMessage) -> String {
        m.command_id().unwrap().to_owned()
    }
    const C1: [u8; 32] = [1; 32];
    const C2: [u8; 32] = [2; 32];

    #[test]
    fn receipt_identity_requires_the_same_request_and_epoch() {
        let mut c = Commands::default();
        let (tx, mut rx) = oneshot::channel();
        let now = Instant::now();
        let id = id_of(&c.begin(answer(), tx, &caps(), C1, now).unwrap());
        assert_eq!(c.confirmed("different", &id), AnswerOwner::Unknown);
        assert!(matches!(rx.try_recv(), Err(oneshot::error::TryRecvError::Empty)));
        assert_eq!(c.confirmed("r", &id), AnswerOwner::ThisInbox);
        assert_eq!(rx.try_recv().unwrap(), Outcome::Delivered);
        assert!(c.on_welcome(crate::session::EpochChange::Same, &caps(), now, &t()).is_empty());
        assert_eq!(c.confirmed("r", &id), AnswerOwner::ThisInbox);
        c.on_welcome(crate::session::EpochChange::New, &caps(), now, &t());
        assert_eq!(c.confirmed("r", &id), AnswerOwner::Unknown);
    }

    #[test]
    fn receipt_eviction_forgets_ownership() {
        let mut c = Commands::default();
        c.remember("r", Some("mine".into()));
        for i in 0..RECEIPT_HISTORY {
            c.remember(&i.to_string(), None);
        }
        assert_eq!(c.confirmed("r", "mine"), AnswerOwner::Unknown);
    }

    #[test]
    fn a_sent_retry_is_unknown_again_and_never_expires_as_not_ready() {
        let t0 = Instant::now();
        let mut c = Commands::default();
        let (tx, mut rx) = oneshot::channel();
        let m = c.begin(answer(), tx, &caps(), C1, t0).unwrap();
        c.on_result(
            &not_ready(&id_of(&m)),
            t0 + Duration::from_millis(100),
            &t(),
        );
        assert_eq!(
            c.due(t0 + Duration::from_millis(350), &caps(), &t()),
            vec![m.clone()]
        );
        assert_eq!(
            c.on_welcome(
                crate::session::EpochChange::Same,
                &caps(),
                t0 + Duration::from_secs(10),
                &t()
            ),
            vec![m]
        );
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn answer_frame_includes_revision_only_for_advertising_servers() {
        let t0 = Instant::now();
        let mut c = Commands::default();
        let (tx, _rx) = oneshot::channel();
        let frame = c
            .begin(
                answer(),
                tx,
                &["answer".into(), "answer.revision".into()],
                C1,
                t0,
            )
            .unwrap();
        assert!(matches!(
            frame,
            ClientMessage::RequestAnswer {
                revision: Some(7),
                ..
            }
        ));
        let (tx, _rx) = oneshot::channel();
        let legacy = c.begin(answer(), tx, &["answer".into()], C1, t0).unwrap();
        assert!(matches!(
            legacy,
            ClientMessage::RequestAnswer { revision: None, .. }
        ));
    }

    #[test]
    fn a_daemon_error_message_is_cleaned_before_it_is_stored() {
        let t0 = Instant::now();
        let mut c = Commands::default();
        let (tx, mut rx) = oneshot::channel();
        let msg = c
            .begin(answer(), tx, &["answer".into(), "answer.revision".into()], C1, t0)
            .unwrap();
        c.on_result(
            &CommandResult::err(&id_of(&msg), ErrorCode::BadRequest, "ok\u{202E}fdp"),
            t0,
            &t(),
        );
        assert_eq!(
            rx.try_recv().unwrap(),
            Outcome::Failed { code: ErrorCode::BadRequest, message: "ok\\u{202e}fdp".into() }
        );
    }

    #[test]
    fn request_changed_finishes_without_retry() {
        let t0 = Instant::now();
        let mut c = Commands::default();
        let (tx, mut rx) = oneshot::channel();
        let msg = c
            .begin(
                answer(),
                tx,
                &["answer".into(), "answer.revision".into()],
                C1,
                t0,
            )
            .unwrap();
        c.on_result(
            &CommandResult::err(
                &id_of(&msg),
                ErrorCode::RequestChanged,
                ErrorCode::RequestChanged.describe(),
            ),
            t0,
            &t(),
        );
        assert_eq!(
            rx.try_recv().unwrap(),
            Outcome::Failed {
                code: ErrorCode::RequestChanged,
                message: ErrorCode::RequestChanged.describe().into()
            }
        );
        assert!(
            c.due(
                t0 + Duration::from_secs(1),
                &["answer".into(), "answer.revision".into()],
                &t()
            )
            .is_empty()
        );
    }

    #[test]
    fn on_welcome_sends_due_not_delivered_retries_and_keeps_future_retries_waiting() {
        let t0 = Instant::now();
        let mut c = Commands::default();
        let (tx, _rx) = oneshot::channel();
        let m = c.begin(answer(), tx, &caps(), C1, t0).unwrap();
        c.on_result(&not_ready(&id_of(&m)), t0, &t());
        assert!(
            c.on_welcome(
                crate::session::EpochChange::Same,
                &caps(),
                t0 + Duration::from_millis(100),
                &t()
            )
            .is_empty()
        );
        assert_eq!(
            c.on_welcome(
                crate::session::EpochChange::Same,
                &caps(),
                t0 + Duration::from_millis(250),
                &t()
            ),
            vec![m]
        );
    }

    #[test]
    fn a_changed_credential_revokes_older_commands() {
        let t0 = Instant::now();
        let mut c = Commands::default();
        let (tx1, mut rx1) = oneshot::channel();
        let (tx2, mut rx2) = oneshot::channel();
        c.begin(answer(), tx1, &caps(), C1, t0).unwrap();
        c.begin(answer(), tx2, &caps(), C2, t0).unwrap();
        c.revoke_other_creds(C2);
        assert_eq!(rx1.try_recv().unwrap(), Outcome::Uncertain);
        assert!(rx2.try_recv().is_err());
        assert_eq!(
            c.on_welcome(crate::session::EpochChange::Same, &caps(), t0, &t())
                .len(),
            1
        );
    }

    #[test]
    fn overdue_retry_after_disconnect_fails_without_sending() {
        let t0 = Instant::now();
        let mut c = Commands::default();
        let (tx, mut rx) = oneshot::channel();
        let m = c.begin(answer(), tx, &caps(), C1, t0).unwrap();
        c.on_result(
            &not_ready(&id_of(&m)),
            t0 + Duration::from_millis(100),
            &t(),
        );
        assert!(
            c.due(t0 + Duration::from_secs(10), &caps(), &t())
                .is_empty()
        );
        assert!(matches!(
            rx.try_recv().unwrap(),
            Outcome::Failed {
                code: ErrorCode::RequestNotReady,
                ..
            }
        ));
    }

    #[test]
    fn retry_inside_the_window_reuses_the_message() {
        let t0 = Instant::now();
        let mut c = Commands::default();
        let (tx, _rx) = oneshot::channel();
        let m = c.begin(answer(), tx, &caps(), C1, t0).unwrap();
        c.on_result(
            &not_ready(&id_of(&m)),
            t0 + Duration::from_millis(100),
            &t(),
        );
        assert!(
            c.due(t0 + Duration::from_millis(300), &caps(), &t())
                .is_empty()
        );
        assert_eq!(
            c.due(t0 + Duration::from_millis(350), &caps(), &t()),
            vec![m]
        );
    }

    #[test]
    fn reconnect_after_the_window_fails_known_not_delivered() {
        let t0 = Instant::now();
        let mut c = Commands::default();
        let (tx, mut rx) = oneshot::channel();
        let m = c.begin(answer(), tx, &caps(), C1, t0).unwrap();
        c.on_result(&not_ready(&id_of(&m)), t0, &t());
        assert!(
            c.on_welcome(
                crate::session::EpochChange::Same,
                &caps(),
                t0 + Duration::from_secs(5),
                &t()
            )
            .is_empty()
        );
        assert!(matches!(
            rx.try_recv().unwrap(),
            Outcome::Failed {
                code: ErrorCode::RequestNotReady,
                ..
            }
        ));
    }

    #[test]
    fn unknown_result_is_resent_identically_in_the_same_epoch() {
        let t0 = Instant::now();
        let mut c = Commands::default();
        let (tx, _rx) = oneshot::channel();
        let m = c.begin(answer(), tx, &caps(), C1, t0).unwrap();
        assert_eq!(
            c.on_welcome(
                crate::session::EpochChange::Same,
                &caps(),
                t0 + Duration::from_secs(1),
                &t()
            ),
            vec![m]
        );
    }

    #[test]
    fn capability_lost_before_resend_is_uncertain_and_not_sent() {
        let t0 = Instant::now();
        let mut c = Commands::default();
        let (tx, mut rx) = oneshot::channel();
        c.begin(answer(), tx, &caps(), C1, t0).unwrap();
        assert!(
            c.on_welcome(
                crate::session::EpochChange::Same,
                &["send".into()],
                t0,
                &t()
            )
            .is_empty()
        );
        assert_eq!(rx.try_recv().unwrap(), Outcome::Uncertain);
    }

    #[test]
    fn revision_capability_lost_before_resend_finishes_without_rewriting() {
        let t0 = Instant::now();
        let mut c = Commands::default();
        let revision_caps = ["answer".into(), "answer.revision".into()];
        let answer_only = ["answer".into()];

        let (tx, mut rx) = oneshot::channel();
        let msg = c.begin(answer(), tx, &revision_caps, C1, t0).unwrap();
        assert!(matches!(
            msg,
            ClientMessage::RequestAnswer {
                revision: Some(7),
                ..
            }
        ));
        assert!(
            c.on_welcome(crate::session::EpochChange::Same, &answer_only, t0, &t())
                .is_empty()
        );
        assert_eq!(rx.try_recv().unwrap(), Outcome::Uncertain);

        let (tx, mut rx) = oneshot::channel();
        let msg = c.begin(answer(), tx, &revision_caps, C1, t0).unwrap();
        c.on_result(&not_ready(&id_of(&msg)), t0, &t());
        assert!(
            c.on_welcome(
                crate::session::EpochChange::Same,
                &answer_only,
                t0 + Duration::from_millis(250),
                &t()
            )
            .is_empty()
        );
        assert_eq!(rx.try_recv().unwrap(), Outcome::Uncertain);

        let (tx, mut rx) = oneshot::channel();
        let msg = c.begin(answer(), tx, &revision_caps, C1, t0).unwrap();
        c.on_result(&not_ready(&id_of(&msg)), t0, &t());
        assert!(
            c.due(t0 + Duration::from_millis(250), &answer_only, &t())
                .is_empty()
        );
        assert_eq!(rx.try_recv().unwrap(), Outcome::Uncertain);
    }

    #[test]
    fn new_epoch_and_revocation_are_uncertain() {
        let t0 = Instant::now();
        let mut c = Commands::default();
        let (tx1, mut rx1) = oneshot::channel();
        let (tx2, mut rx2) = oneshot::channel();
        c.begin(answer(), tx1, &caps(), C1, t0).unwrap();
        assert!(
            c.on_welcome(crate::session::EpochChange::New, &caps(), t0, &t())
                .is_empty()
        );
        assert_eq!(rx1.try_recv().unwrap(), Outcome::Uncertain);
        c.begin(answer(), tx2, &caps(), C1, t0).unwrap();
        c.revoke_all();
        assert_eq!(rx2.try_recv().unwrap(), Outcome::Uncertain);
    }

    #[test]
    fn missing_capability_at_begin_is_not_sent() {
        let (tx, mut rx) = oneshot::channel();
        assert!(
            Commands::default()
                .begin(
                    Command::Send {
                        agent_id: "a".into(),
                        text: "x".into(),
                        incarnation: None
                    },
                    tx,
                    &["answer".into()],
                    C1,
                    Instant::now()
                )
                .is_none()
        );
        assert_eq!(
            rx.try_recv().unwrap(),
            Outcome::NotSent(NotSent::NotAdvertised)
        );
    }
}

#[cfg(test)]
#[path = "mutants_commands.rs"]
mod mutants_commands;
