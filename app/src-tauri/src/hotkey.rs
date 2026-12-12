use std::sync::Mutex;
use tauri::{AppHandle, Runtime};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

static CURRENT_SHORTCUT: Mutex<Option<Shortcut>> = Mutex::new(None);

/// The voice toggle (plan S12); registered only while voice is on.
static VOICE_SHORTCUT: Mutex<Option<Shortcut>> = Mutex::new(None);

#[derive(Debug, PartialEq, Eq)]
pub enum Fired {
    Panel,
    Voice,
    Ignore,
}

/// An old registration can still fire after unregister failed.
fn route(fired: &Shortcut, voice: Option<Shortcut>, panel: Option<Shortcut>) -> Fired {
    if voice.as_ref() == Some(fired) {
        Fired::Voice
    } else if panel.as_ref() == Some(fired) {
        Fired::Panel
    } else {
        Fired::Ignore
    }
}

pub fn voice_shortcut() -> Option<Shortcut> {
    VOICE_SHORTCUT.lock().ok().and_then(|v| *v)
}

/// Parses a voice toggle and refuses the inbox hotkey.
pub fn check_voice(hotkey: &str, panel: Option<Shortcut>) -> Result<Shortcut, String> {
    let shortcut = parse_shortcut(hotkey)?;
    if Some(shortcut) == panel {
        return Err("That is the inbox hotkey. Choose another voice shortcut.".into());
    }
    Ok(shortcut)
}

/// Whether `hotkey` equals the voice toggle `voice`.
pub fn conflicts(hotkey: &str, voice: Option<Shortcut>) -> bool {
    parse_shortcut(hotkey).ok().is_some_and(|s| Some(s) == voice)
}

/// Whether `hotkey` is the voice toggle, registered or only saved (voice may
/// be off); the inbox hotkey must not be either.
pub fn conflicts_with_voice(hotkey: &str, saved: Option<&str>) -> bool {
    conflicts(hotkey, voice_shortcut()) || conflicts(hotkey, saved.and_then(|s| parse_shortcut(s).ok()))
}

/// Registers the voice toggle, or unregisters it with `None`. If the new
/// shortcut cannot be registered, the old one stays live.
pub fn apply_voice(app: &AppHandle, hotkey: Option<&str>) -> Result<(), String> {
    let next = hotkey.map(|h| check_voice(h, current_shortcut())).transpose()?;
    let shortcuts = app.global_shortcut();
    let mut voice = VOICE_SHORTCUT.lock().map_err(|_| "Voice shortcut lock poisoned".to_string())?;
    if *voice == next {
        return Ok(());
    }
    if let Some(shortcut) = next {
        shortcuts
            .register(shortcut)
            .map_err(|error| format!("Could not register {shortcut}: {error}"))?;
    }
    if let Some(old) = std::mem::replace(&mut *voice, next)
        && let Err(error) = shortcuts.unregister(old)
    {
        tracing::warn!(%error, "could not unregister the previous voice shortcut");
    }
    Ok(())
}

fn route_press(shortcut: &Shortcut) -> Fired {
    // Registration may be waiting on the worker dispatching this event.
    let (Ok(voice), Ok(panel)) = (VOICE_SHORTCUT.try_lock(), CURRENT_SHORTCUT.try_lock()) else {
        return Fired::Ignore;
    };
    route(shortcut, *voice, *panel)
}

pub fn plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri_plugin_global_shortcut::Builder::new()
        .with_handler(|app, shortcut, event| {
            if event.state != ShortcutState::Pressed {
                return;
            }
            match route_press(shortcut) {
                Fired::Ignore => {}
                Fired::Voice => {
                    tracing::info!("voice shortcut pressed");
                    #[cfg(target_os = "macos")]
                    crate::voice::trigger::toggle(app);
                }
                Fired::Panel => {
                    tracing::info!("hotkey pressed");
                    crate::panel::toggle(app);
                }
            }
        })
        .build()
}

pub fn apply<R: Runtime>(app: &AppHandle<R>, hotkey: &str) -> Result<(), String> {
    let shortcut = parse_shortcut(hotkey)?;
    apply_shortcut(app, shortcut)
}

pub fn current_shortcut() -> Option<Shortcut> {
    CURRENT_SHORTCUT.lock().ok().and_then(|current| *current)
}

pub fn restore<R: Runtime>(app: &AppHandle<R>, previous: Option<Shortcut>) -> Result<(), String> {
    let shortcuts = app.global_shortcut();
    let mut current = CURRENT_SHORTCUT
        .lock()
        .map_err(|_| "Hotkey state lock poisoned".to_string())?;
    if *current == previous {
        return Ok(());
    }
    if let Some(previous) = previous {
        shortcuts
            .register(previous)
            .map_err(|error| format!("Could not restore previous hotkey: {error}"))?;
    }
    let old = *current;
    *current = previous;
    if let Some(old) = old
        && let Err(error) = shortcuts.unregister(old)
    {
        tracing::warn!(%error, "could not unregister the hotkey being rolled back");
    }
    Ok(())
}

fn apply_shortcut<R: Runtime>(app: &AppHandle<R>, shortcut: Shortcut) -> Result<(), String> {
    let label = shortcut.to_string();
    let shortcuts = app.global_shortcut();
    let mut current = CURRENT_SHORTCUT
        .lock()
        .map_err(|_| "Hotkey state lock poisoned".to_string())?;
    if current.as_ref() == Some(&shortcut) {
        return Ok(());
    }
    shortcuts
        .register(shortcut)
        .map_err(|error| format!("Could not register {label}: {error}"))?;
    // The new shortcut is live from here on, so record it even if the old
    // one fails to unregister.
    if let Some(old) = current.replace(shortcut)
        && let Err(error) = shortcuts.unregister(old)
    {
        tracing::warn!(%error, "could not unregister the previous hotkey");
    }
    Ok(())
}

fn parse_shortcut(hotkey: &str) -> Result<Shortcut, String> {
    hotkey
        .parse()
        .map_err(|error| format!("Not a valid shortcut: {error}"))
}

#[cfg(test)]
mod tests {
    use super::{CURRENT_SHORTCUT, Fired, check_voice, conflicts, parse_shortcut, route, route_press};

    #[test]
    fn parses_new_shortcut_before_any_registration_change() {
        let parsed = parse_shortcut("Control+Alt+Space");
        assert!(parsed.is_ok());

        let invalid = parse_shortcut("not a shortcut");
        assert!(invalid.is_err());
    }

    #[test]
    fn only_the_voice_shortcut_triggers_voice() {
        let voice = parse_shortcut("Control+Alt+V").unwrap();
        let panel = parse_shortcut("Control+Alt+Space").unwrap();
        let next = parse_shortcut("Control+Alt+M").unwrap();
        assert_eq!(route(&voice, Some(voice), Some(panel)), Fired::Voice);
        assert_eq!(route(&panel, Some(voice), Some(panel)), Fired::Panel);
        assert_eq!(route(&panel, None, Some(panel)), Fired::Panel);
        assert_eq!(route(&voice, Some(next), Some(panel)), Fired::Ignore);
        assert_eq!(route(&voice, None, Some(panel)), Fired::Ignore);
        assert_eq!(route(&panel, Some(voice), None), Fired::Ignore);
        let _registration = CURRENT_SHORTCUT.lock().unwrap();
        assert_eq!(route_press(&panel), Fired::Ignore);
    }

    /// Plan S12: the two shortcuts can never be the same.
    #[test]
    fn the_voice_shortcut_cannot_be_the_inbox_hotkey() {
        let panel = parse_shortcut("Control+Alt+Space").unwrap();
        assert!(check_voice("Control+Alt+Space", Some(panel)).is_err());
        assert!(check_voice("not a shortcut", Some(panel)).is_err());
        assert_eq!(check_voice("Control+Alt+V", Some(panel)), parse_shortcut("Control+Alt+V"));
    }

    /// `set_hotkey` refuses the voice toggle, registered (voice on) or only
    /// saved (voice off, the default Control+Alt+V).
    #[test]
    fn the_inbox_hotkey_cannot_be_the_voice_toggle() {
        let voice = parse_shortcut("Control+Alt+V").unwrap();
        assert!(conflicts("Control+Alt+V", Some(voice)), "voice on");
        assert!(conflicts("Control+Alt+V", parse_shortcut("Control+Alt+V").ok()), "voice off, saved default");
        assert!(!conflicts("Control+Alt+Space", Some(voice)));
        assert!(!conflicts("Control+Alt+V", None), "no toggle");
        assert!(!conflicts("not a shortcut", Some(voice)));
    }
}
