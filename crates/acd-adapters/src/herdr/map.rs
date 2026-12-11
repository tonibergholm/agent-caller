//! Maps herdr wire types to registry observations (spec §6.4).
use std::path::Path;

use acd_core::AgentObs;
use acd_protocol::{AgentKind, AgentState, Source};
use sha2::{Digest, Sha256};

use super::wire;
use crate::text::{TITLE_CHARS, clean_display};

/// 12 lowercase hex chars of `sha256(path)`; namespaces agent ids per herdr socket.
pub fn socket_hash(path: &Path) -> String {
    let digest = Sha256::digest(path.as_os_str().as_encoded_bytes());
    digest.iter().take(6).map(|b| format!("{b:02x}")).collect()
}

/// Pane ids contain colons (`w1:p7`), so ids are never parsed back; callers
/// keep a map from agent id to `(socket, pane_id)`.
pub fn agent_id(socket_hash: &str, pane_id: &str) -> String {
    crate::ids::bounded(&format!("herdr:{socket_hash}:"), pane_id)
}

/// The agent's `incarnation` on the wire: a tag random per daemon process,
/// the pane incarnation (new for every replacement the reconciler sees, never
/// repeated in a process) and the terminal it runs in. The process tag keeps
/// a value from before a restart from matching after it, since the counter
/// starts again at 1. Opaque to clients; `send` recomputes it from the pane.
pub fn incarnation_id(incarnation: u64, terminal_id: Option<&str>) -> String {
    static PROCESS: std::sync::LazyLock<u64> = std::sync::LazyLock::new(|| {
        use std::hash::BuildHasher;
        // RandomState is seeded from the OS RNG; no new dependency needed.
        std::collections::hash_map::RandomState::new().hash_one(0u8)
    });
    let terminal: String = terminal_id
        .map(|t| Sha256::digest(t.as_bytes()).iter().take(6).map(|b| format!("{b:02x}")).collect())
        .unwrap_or_default();
    format!("{:016x}.{incarnation}.{terminal}", *PROCESS)
}

/// `None` for a pane with no detected agent.
pub fn kind(agent: Option<&str>) -> Option<AgentKind> {
    agent.map(|a| match a {
        "claude" => AgentKind::Claude,
        "codex" => AgentKind::Codex,
        _ => AgentKind::Other,
    })
}

pub fn state(s: wire::AgentStatus) -> AgentState {
    match s {
        wire::AgentStatus::Blocked => AgentState::NeedsYou,
        wire::AgentStatus::Working => AgentState::Working,
        wire::AgentStatus::Done => AgentState::Done,
        wire::AgentStatus::Idle => AgentState::Idle,
        wire::AgentStatus::Unknown => AgentState::Unknown,
    }
}

/// Codex sets the terminal title from its first user message, and that
/// message can be its own `<environment_context>` block, which is not a name.
fn is_codex_context(title: &str) -> bool {
    title.contains("<environment_context>")
}

pub fn agent_obs(socket_hash: &str, info: &wire::AgentInfo) -> Option<AgentObs> {
    let kind = kind(info.agent.as_deref())?;
    // Only the terminal title can carry Codex's echoed context block; an
    // explicit name or title is the user's and is kept as written.
    let title = [
        (&info.name, false),
        (&info.title, false),
        (&info.terminal_title_stripped, true),
    ]
    .into_iter()
    // Check the marker on the whole title: capping first could cut it off.
    .filter_map(|(s, terminal)| s.as_ref().map(|s| (clean_display(s, usize::MAX), terminal)))
    .find(|(s, terminal)| !s.is_empty() && !(*terminal && kind == AgentKind::Codex && is_codex_context(s)))
    .map(|(s, _)| clean_display(&s, TITLE_CHARS))
    .unwrap_or_else(|| clean_display(&info.pane_id, TITLE_CHARS));
    let cwd = info
        .cwd
        .as_deref()
        .map(|c| clean_display(c, usize::MAX))
        .filter(|c| !c.is_empty());
    let project = cwd
        .as_deref()
        .and_then(|c| Path::new(c).file_name())
        .map(|n| clean_display(&n.to_string_lossy(), TITLE_CHARS))
        .filter(|p| !p.is_empty());
    Some(AgentObs {
        id: agent_id(socket_hash, &info.pane_id),
        source: Source::Herdr,
        kind,
        title,
        cwd,
        project,
        state: state(info.agent_status),
        failed: false,
        last_message: None,
        // herdr refuses agent.prompt while blocked; the core rejects send while needs_you.
        can_send: true,
        role: acd_protocol::AgentRole::Main,
        parent_title: None,
        waiting_on: None,
        open: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A restarted daemon counts pane incarnations from 1 again; the value
    /// must still differ, or a reply kept across the restart would match.
    #[test]
    fn an_incarnation_differs_between_daemon_processes() {
        if std::env::var_os("ACD_INCARNATION_CHILD").is_some() {
            println!("INC={}", incarnation_id(1, Some("t")));
            return;
        }
        let run = || {
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "herdr::map::tests::an_incarnation_differs_between_daemon_processes", "--nocapture"])
                .env("ACD_INCARNATION_CHILD", "1")
                .output()
                .unwrap();
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .find_map(|l| l.strip_prefix("INC=").map(str::to_owned))
                .expect("the child prints its incarnation")
        };
        assert_ne!(run(), run());
        assert_eq!(incarnation_id(1, Some("t")), incarnation_id(1, Some("t")));
    }

    fn info(v: serde_json::Value) -> wire::AgentInfo {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn ids_are_namespaced_and_never_parsed() {
        let h = socket_hash(Path::new("/Users/user/.config/herdr/herdr.sock"));
        assert_eq!(h.len(), 12);
        assert_eq!(h, "15f4d901f9d1");
        assert!(
            h.chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        );
        assert_ne!(
            h,
            socket_hash(Path::new(
                "/Users/user/.config/herdr/sessions/p0/herdr.sock"
            ))
        );
        assert_eq!(agent_id(&h, "w1:p7"), format!("herdr:{h}:w1:p7"));
    }

    #[test]
    fn maps_states_kinds_and_titles() {
        let base = serde_json::json!({
            "pane_id": "w1:p2", "terminal_id": "t1", "workspace_id": "w1", "tab_id": "w1:t1",
            "focused": false, "revision": 3, "agent_status": "blocked", "agent": "claude",
            "cwd": "/Users/user/src/app", "title": "fix tests", "some_future_field": 1
        });
        let o = agent_obs("abc", &info(base.clone())).unwrap();
        assert_eq!(o.id, "herdr:abc:w1:p2");
        assert_eq!(
            (o.kind, o.state, o.source),
            (AgentKind::Claude, AgentState::NeedsYou, Source::Herdr)
        );
        assert_eq!(o.project.as_deref(), Some("app"));
        assert_eq!(o.title, "fix tests");
        assert!(o.can_send);

        let mut v = base.clone();
        v["agent"] = "aider".into();
        v["agent_status"] = "done".into();
        let o = agent_obs("abc", &info(v)).unwrap();
        assert_eq!((o.kind, o.state), (AgentKind::Other, AgentState::Done));

        let mut v = base.clone();
        v["agent"] = serde_json::Value::Null;
        assert!(
            agent_obs("abc", &info(v)).is_none(),
            "a plain shell pane is not an agent"
        );

        let mut v = base.clone();
        v["agent_status"] = "hibernating".into();
        assert_eq!(
            agent_obs("abc", &info(v)).unwrap().state,
            AgentState::Unknown
        );

        let mut v = base;
        v["title"] = serde_json::Value::Null;
        v["cwd"] = serde_json::Value::Null;
        let o = agent_obs("abc", &info(v)).unwrap();
        assert_eq!(o.title, "w1:p2");
        assert_eq!((o.cwd, o.project), (None, None));
    }

    #[test]
    fn a_codex_context_terminal_title_is_not_the_agent_title() {
        // The recorded Codex agent_info, with the terminal title replaced by
        // the context block Codex can echo from its first user message.
        let mut v: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../tests/fixtures/herdr/agent-info-codex-with-agent-session.json"
        ))
        .unwrap();
        let context = "<environment_context>  <cwd>/tmp/acp3/codex/d1</cwd>  </environment_context> | d1";
        v["result"]["agent"]["terminal_title"] = context.into();
        v["result"]["agent"]["terminal_title_stripped"] = context.into();
        let agent = v["result"]["agent"].clone();
        let o = agent_obs("abc", &info(agent.clone())).unwrap();
        assert_eq!(o.title, "w1:p1", "the pane id is the fallback title");
        assert_eq!(o.cwd.as_deref(), Some("/tmp/acp3/codex/d1"));
        let mut named = agent.clone();
        named["name"] = "api refactor".into();
        assert_eq!(agent_obs("abc", &info(named)).unwrap().title, "api refactor");
        // The user's own name is kept even when it mentions the tag.
        let mut tagged = agent.clone();
        tagged["name"] = "Fix <environment_context> parsing".into();
        assert_eq!(
            agent_obs("abc", &info(tagged)).unwrap().title,
            "Fix <environment_context> parsing"
        );
        // The marker is found even when it sits past the display cap.
        let mut far = agent.clone();
        let padding = "x".repeat(TITLE_CHARS + 20);
        far["terminal_title_stripped"] = format!("{padding} <environment_context>").into();
        assert_eq!(agent_obs("abc", &info(far)).unwrap().title, "w1:p1");
        // Only Codex echoes the block; another agent's terminal title is kept.
        let mut other = agent.clone();
        other["agent"] = "claude".into();
        assert_eq!(
            agent_obs("abc", &info(other)).unwrap().title,
            context
        );
    }

    #[test]
    fn titles_are_sanitized() {
        let v = serde_json::json!({
            "pane_id": "w1:p2", "agent": "codex", "name": "\u{1b}\u{7}\u{202E}",
            "title": "ok\u{1b}[0m", "cwd": "/a/b\u{7}c"
        });
        let o = agent_obs("abc", &info(v)).unwrap();
        assert_eq!(
            o.title, "ok[0m",
            "a name empty after cleaning falls through"
        );
        assert_eq!(
            (o.cwd.as_deref(), o.project.as_deref()),
            (Some("/a/bc"), Some("bc"))
        );
        let v =
            serde_json::json!({ "pane_id": "w1:p2", "agent": "codex", "title": "t".repeat(300) });
        assert_eq!(
            agent_obs("abc", &info(v)).unwrap().title.chars().count(),
            200
        );
        let v = serde_json::json!({ "pane_id": "w1:p2", "agent": "codex", "name": "\u{7}" });
        assert_eq!(agent_obs("abc", &info(v)).unwrap().title, "w1:p2");
    }
}
