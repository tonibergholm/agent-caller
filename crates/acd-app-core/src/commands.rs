//! The command set both apps expose, as plain functions over the inbox. Each
//! shell wraps these in `#[tauri::command]` functions that keep the IPC names
//! and argument shapes the Svelte UI calls. Functions that need the Tauri
//! runtime take a `tokio::runtime::Handle` instead.

use std::sync::Arc;

use acd_client::{
    inbox::Inbox,
    view::{InboxView, MachineEntryView},
};
use tokio::runtime::Handle;

/// Tauri managed state in both shells.
pub struct AppState {
    pub inbox: Arc<Inbox>,
    /// The pairing line last previewed, for the confirm to match (finding 19).
    pub pairing: crate::pairing::PendingPairing,
}

pub fn get_view(inbox: &Arc<Inbox>) -> InboxView {
    inbox.view().borrow().clone()
}

pub fn pick_option(
    inbox: &Arc<Inbox>,
    card_key: &str,
    request_id: &str,
    option_id: &str,
    revision: u64,
) -> Result<String, String> {
    inbox
        .pick(card_key, request_id, option_id, revision)
        .map_err(|e| e.to_string())
}

pub fn send_reply(inbox: &Arc<Inbox>, card_key: &str, text: String) -> Result<String, String> {
    inbox.reply(card_key, text).map_err(|e| e.to_string())
}

pub fn answer_text(
    inbox: &Arc<Inbox>,
    card_key: &str,
    request_id: &str,
    revision: u64,
    text: String,
) -> Result<String, String> {
    inbox
        .answer_text(card_key, request_id, revision, text)
        .map_err(|e| e.to_string())
}

pub fn cancel_action(inbox: &Arc<Inbox>, action_id: &str) -> bool {
    inbox.cancel(action_id)
}

/// Undoes the newest countdown. The Mac app checks its voice controller first.
pub fn escape(inbox: &Arc<Inbox>) -> bool {
    inbox.escape()
}

/// Opens the card's agent in its source app (T3 Code), with the link built
/// from the daemon's ids (`acd_client::view::open_url`), never one the UI
/// passes in. macOS only; elsewhere there is nothing to open with.
pub fn open_source(inbox: &Arc<Inbox>, card_key: &str) -> Result<(), String> {
    let view = inbox.view().borrow().clone();
    let card = view.cards.iter().find(|c| c.key == card_key).ok_or("unknown card")?;
    let url = card
        .agent
        .open
        .as_ref()
        .and_then(acd_client::view::open_url)
        .ok_or("This agent has no link to open")?;
    open_link(&url)
}

#[cfg(target_os = "macos")]
fn open_link(url: &str) -> Result<(), String> {
    // The URL starts with `t3code://`, so open(1) can never read it as an
    // option; it hands it to the app registered for the scheme.
    std::process::Command::new("/usr/bin/open")
        .arg(url)
        .status()
        .map_err(|_| "Could not open T3 Code".to_owned())
        .and_then(|s| if s.success() { Ok(()) } else { Err("Could not open T3 Code".into()) })
}

#[cfg(not(target_os = "macos"))]
fn open_link(_url: &str) -> Result<(), String> {
    Err("Opening the source app is not supported here".into())
}

pub fn mark_seen(inbox: &Arc<Inbox>, runtime: &Handle, card_key: &str) -> Result<(), String> {
    let _runtime_guard = runtime.enter();
    inbox.mark_seen(card_key).map_err(|e| e.to_string())
}

pub fn set_show_idle(inbox: &Arc<Inbox>, on: bool) -> Result<(), String> {
    inbox.set_show_idle(on)
}

pub fn set_show_subagents(inbox: &Arc<Inbox>, on: bool) -> Result<(), String> {
    inbox.set_show_subagents(on)
}

pub fn set_show_hook_only(inbox: &Arc<Inbox>, on: bool) -> Result<(), String> {
    inbox.set_show_hook_only(on)
}

pub fn list_machines(inbox: &Arc<Inbox>) -> Vec<MachineEntryView> {
    inbox.machines()
}

pub fn rename_machine(inbox: &Arc<Inbox>, key: &str, name: &str) -> Result<(), String> {
    inbox.rename_machine(key, name)
}

pub fn remove_machine(inbox: &Arc<Inbox>, key: &str) -> Result<(), String> {
    inbox.remove_machine(key)
}

pub fn retry_machine(inbox: &Arc<Inbox>, key: &str) {
    inbox.retry_machine(key);
}
