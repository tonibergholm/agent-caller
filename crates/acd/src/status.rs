use std::io::Write as _;
use std::path::Path;
use std::time::Duration;

use acd_protocol::{
    Agent, AgentState, AnswerPath, ClientInfo, ClientMessage, ErrorCode, PROTOCOL,
    RequestStatus, ServerMessage, Source, SourceState, decode_server,
};
use anyhow::{Context, Result, bail};
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::{client_async, tungstenite::Message};

use crate::{daemon::socket_path, secrets};

/// Connects through `<config_dir>/acd.sock` only. The token never goes over
/// TCP, where any local process holding the port could receive it.
pub async fn status(dir: &Path, redacted: bool) -> Result<()> {
    crate::preflight(dir)?;
    let token = secrets::read_secret(&dir.join("client.token"))?;
    if !redacted {
        for w in crate::hooks_install::legacy_warnings(dir) {
            eprintln!("warning: {w}");
        }
    }
    let sock = socket_path(dir);
    let connected = tokio::time::timeout(
        Duration::from_secs(3),
        tokio::net::UnixStream::connect(&sock),
    )
    .await;
    if !redacted && !matches!(connected, Ok(Ok(_)))
        && let Ok(cfg) = crate::config::Config::load(dir)
        && let Some(w) = hook_port_warning(dir, cfg.hook_port)
    {
        eprintln!("warning: {w}");
    }
    let stream = connected
        .context("timed out connecting to the local acd")?
        .with_context(|| {
            format!(
                "cannot connect to {}; is `acd run` running?",
                sock.display()
            )
        })?;
    let (mut ws, _) = tokio::time::timeout(
        Duration::from_secs(3),
        client_async("ws://localhost/", stream),
    )
    .await
    .context("timed out connecting to the local acd")?
    .context("WebSocket handshake with the local acd failed")?;
    let hello = ClientMessage::Hello {
        protocol: PROTOCOL.into(),
        token,
        client: ClientInfo {
            id: "acd-status".into(),
            name: "acd status".into(),
            version: env!("CARGO_PKG_VERSION").into(),
        },
        resume: None,
    };
    ws.send(Message::text(serde_json::to_string(&hello)?))
        .await?;
    let mut out = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), read_status(&mut ws, &mut out, redacted))
        .await
        .context("timed out waiting for the daemon's snapshot")??;
    // From the config and push.json, not from the daemon.
    if !redacted && let Ok(cfg) = crate::config::Config::load(dir) {
        writeln!(out, "{}", crate::push::report(dir, &cfg))?;
    }
    finish(&mut std::io::stdout().lock(), &out)
}

/// Writes the report in one piece. A reader that stops early (`acd status |
/// head`) is a normal end, not a failure: `println!` would panic on it.
fn finish(stdout: &mut impl std::io::Write, report: &[u8]) -> Result<()> {
    match stdout.write_all(report).and_then(|()| stdout.flush()) {
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        other => other.context("could not write the status"),
    }
}

/// Best effort (amendment A1): when acd is not running but something holds
/// the hook port, a Claude session that still runs the legacy http hook would
/// send that process its hooks and the token. The shim hook never uses the port.
/// Connects and test-binds the port; never sends a byte. Every probe is
/// bounded, so a saturated `acd.sock` cannot hang the caller.
pub fn hook_port_warning(dir: &Path, hook_port: u16) -> Option<String> {
    // acd counts as down only when nothing listens on acd.sock. A connect
    // that succeeds or times out (a listener with a full backlog) means
    // something is serving there.
    match crate::local_socket::connect_within(&socket_path(dir), Duration::from_millis(500)) {
        Ok(()) => return None,
        Err(e) if e.kind() == std::io::ErrorKind::TimedOut => return None,
        Err(_) => {}
    }
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], hook_port));
    let held = std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(300)).is_ok()
        || std::net::TcpListener::bind(addr)
            .err()
            .is_some_and(|e| e.kind() == std::io::ErrorKind::AddrInUse);
    held.then(|| {
        format!(
            "{addr} (hook_port) is held by another process while acd is not running; a Claude session that still runs the legacy http hook (see `acd hooks status`) would send it the hook token and payloads, and it could answer Claude permission prompts. Stop that process, then start acd."
        )
    })
}

#[derive(Debug)]
struct Incompatible;

impl std::fmt::Display for Incompatible {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("unsupported protocol")
    }
}

pub fn safe_error(e: &anyhow::Error) -> &'static str {
    if e.is::<Incompatible>() {
        "incompatible protocol. Update the CLI and daemon together and restart the service."
    } else {
        "local status unavailable. Check that acd is running and inspect plain `acd status` privately."
    }
}

async fn read_status<S>(ws: &mut S, out: &mut impl std::io::Write, redacted: bool) -> Result<()>
where
    S: futures_util::Stream<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    let mut welcome = None;
    while let Some(frame) = ws.next().await {
        let t = match frame? {
            Message::Text(t) => t,
            Message::Close(Some(c)) if u16::from(c.code) == acd_core::server::CLOSE_BAD_PROTOCOL => {
                bail!(Incompatible)
            }
            _ => continue,
        };
        // A newer daemon may send message types this version does not know.
        let Some(msg) = decode_server(t.as_str())? else {
            continue;
        };
        match msg {
            ServerMessage::Welcome { machine, epoch, .. } => welcome = Some((machine, epoch)),
            ServerMessage::Snapshot { agents, .. } => {
                let Some((machine, epoch)) = welcome else {
                    bail!("snapshot before welcome")
                };
                if redacted {
                    writeln!(out, "local daemon connected ({PROTOCOL}), redacted")?;
                } else {
                    writeln!(out, "machine: {} ({})  epoch {}", machine.name, machine.id, epoch)?;
                }
                writeln!(
                    out,
                    "sources: hooks={:?} herdr={:?} t3={:?} external={}",
                    machine.sources.hooks.state,
                    machine.sources.herdr.state,
                    machine.sources.t3.state,
                    machine.sources.external
                )?;
                for (name, source) in [
                    ("hooks", &machine.sources.hooks),
                    ("herdr", &machine.sources.herdr),
                    ("t3", &machine.sources.t3),
                ] {
                    if redacted && (source.state == SourceState::Degraded || source.message.is_some()) {
                        writeln!(out, "  {name}: check source details privately with `acd status`")?;
                    } else if !redacted && let Some(message) = &source.message {
                        writeln!(out, "  {name}: {message}")?;
                    }
                }
                writeln!(out, "agents: {}", agents.len())?;
                if redacted {
                    return summary(out, &agents);
                }
                for a in &agents {
                    writeln!(out, "  {}", line(a))?;
                }
                return Ok(());
            }
            ServerMessage::Error { code: ErrorCode::UnsupportedProtocol, .. } if redacted => bail!(Incompatible),
            ServerMessage::Error { message, .. } => bail!("daemon refused: {message}"),
            _ => {}
        }
    }
    bail!("connection closed before snapshot")
}

fn summary(out: &mut impl std::io::Write, agents: &[Agent]) -> Result<()> {
    let needs = agents.iter().filter(|a| a.state == AgentState::NeedsYou).count();
    let waits = agents.iter().filter(|a| a.waiting_on.is_some() && a.pending.is_none()).count();
    let open = agents.iter().filter_map(|a| a.pending.as_ref())
        .filter(|r| r.status == RequestStatus::Open);
    let readonly = open.clone().filter(|r| !r.is_answerable()).count();
    writeln!(out, "needs you: {needs}, open requests: {}, read-only: {readonly}", open.count())?;
    if waits > 0 {
        writeln!(out, "waiting for input without a request: {waits}. Continue in the source app.")?;
    }
    if agents.iter().any(Agent::has_hooks_only_question) {
        writeln!(out, "A Claude question has no linked herdr pane in the inbox. Answer in the terminal.")?;
    }
    if agents.iter().any(|a| a.source == Source::Hooks && !a.has_hooks_only_question() && a.pending.as_ref().is_some_and(|r|
        r.status == RequestStatus::Open && r.answer_path == AnswerPath::None)) {
        writeln!(out, "Read-only hook request. Answer in the terminal. For key replies, check that herdr can match the pane and dialog.")?;
    }
    Ok(())
}

fn line(a: &Agent) -> String {
    let pending = a
        .pending
        .as_ref()
        .map(|r| format!("  [{}: {} {}]", r.id, r.title, r.detail))
        .unwrap_or_default();
    format!(
        "{:?} {:?} {} {}{}",
        a.state,
        a.kind,
        a.title,
        a.cwd.as_deref().unwrap_or(""),
        pending
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn redacted_status_only_prints_known_states_counts_and_hints() {
        let welcome = include_str!("../../acd-protocol/examples/server/welcome.json")
            .replace("t3 unreachable", "PRIVATE source error");
        let mut snapshot: serde_json::Value = serde_json::from_str(
            include_str!("../../acd-protocol/examples/server/snapshot.json")
        ).unwrap();
        let agents = &mut snapshot["agents"];
        agents[0]["source"] = "hooks".into();
        agents[0]["pending"]["status"] = "open".into();
        agents[0]["pending"]["detail"] = "PRIVATE command".into();
        agents[2]["state"] = "needs_you".into();
        agents[2]["waiting_on"] = "PRIVATE prompt".into();
        let raw = [welcome, snapshot.to_string()];
        let mut ws = futures_util::stream::iter(raw.map(|t| Ok(Message::text(t))));
        let mut out = Vec::new();
        read_status(&mut ws, &mut out, true).await.unwrap();
        let report = String::from_utf8(out).unwrap();
        for secret in ["PRIVATE", "Mac", "1a2b3c4d", "epoch", "Blocked", "/src", "Allow command", "OAuth2"] {
            assert!(!report.contains(secret), "{report}");
        }
        assert!(report.contains("t3=Degraded"));
        assert!(report.contains("needs you: 2, open requests: 1, read-only: 1"));
        assert!(report.contains("waiting for input without a request: 1"));
        assert!(report.contains("match the pane"));
        assert!(!report.contains("no linked herdr pane"));
    }

    #[test]
    fn separate_read_only_hooks_keep_both_hints() {
        let snapshot: serde_json::Value = serde_json::from_str(
            include_str!("../../acd-protocol/examples/server/snapshot.json")
        ).unwrap();
        let mut a: Agent = serde_json::from_value(snapshot["agents"][0].clone()).unwrap();
        a.source = Source::Hooks;
        a.kind = acd_protocol::AgentKind::Claude;
        let r = a.pending.as_mut().unwrap();
        r.status = RequestStatus::Open;
        r.kind = acd_protocol::RequestKind::Question;
        let mut permission = a.clone();
        permission.id = "second".into();
        let r = permission.pending.as_mut().unwrap();
        r.agent_id = permission.id.clone();
        r.id = "second-request".into();
        r.kind = acd_protocol::RequestKind::Permission;
        let mut out = Vec::new();
        summary(&mut out, &[a, permission]).unwrap();
        let report = String::from_utf8(out).unwrap();
        assert!(report.contains("no linked herdr pane"));
        assert!(report.contains("match the pane and dialog"));
    }

    #[tokio::test]
    async fn protocol_errors_use_a_static_upgrade_hint() {
        let raw = r#"{"type":"error","code":"unsupported_protocol","message":"PRIVATE"}"#;
        let mut ws = futures_util::stream::iter([Ok(Message::text(raw))]);
        let error = read_status(&mut ws, &mut Vec::new(), true).await.unwrap_err();
        assert!(safe_error(&error).contains("Update the CLI"));
        assert!(!safe_error(&error).contains("PRIVATE"));
    }

    #[tokio::test]
    async fn unknown_message_types_are_skipped() {
        let welcome = include_str!("../../acd-protocol/examples/server/welcome.json");
        let snapshot = r#"{"type":"snapshot","epoch":"e1","seq":42,"agents":[]}"#;
        let raw = [welcome, r#"{"type":"agent.launched","x":1}"#, snapshot];
        let mut ws = futures_util::stream::iter(raw.map(|t| Ok(Message::text(t))));
        read_status(&mut ws, &mut Vec::new(), false).await.unwrap();
    }

    struct ClosedPipe;
    impl std::io::Write for ClosedPipe {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    struct FullDisk;
    impl std::io::Write for FullDisk {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("no space left"))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_reader_that_stops_early_is_not_an_error() {
        finish(&mut ClosedPipe, b"machine: m\n").unwrap();
    }

    #[test]
    fn other_write_failures_still_fail() {
        assert!(finish(&mut FullDisk, b"machine: m\n").is_err());
    }

    #[test]
    fn the_report_is_written_whole() {
        let mut out = Vec::new();
        finish(&mut out, b"machine: m\n").unwrap();
        assert_eq!(out, b"machine: m\n");
    }
}
