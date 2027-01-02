use acd_client::inbox::InboxEvent;
use serde::Serialize;
use tauri::AppHandle;
use tokio::sync::broadcast;

/// What macOS allows for this app's notifications (the settings view shows it).
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Authorization {
    Granted,
    Denied,
    NotDetermined,
    /// Not a bundled app, or macOS did not answer in time.
    Unavailable,
}

/// Maps an `UNAuthorizationStatus` raw value: 0 not determined, 1 denied,
/// 2 authorized, 3 provisional, 4 ephemeral.
pub fn authorization_from_status(raw: isize) -> Authorization {
    match raw {
        0 => Authorization::NotDetermined,
        1 => Authorization::Denied,
        2..=4 => Authorization::Granted,
        _ => Authorization::Unavailable,
    }
}

/// How long the permission button waits for the user to answer the prompt.
const PROMPT_WAIT: std::time::Duration = std::time::Duration::from_secs(120);

/// Call once at startup, before the first post.
pub fn init() {
    platform::show_while_active();
}

/// Asks macOS for notification permission at startup. Does nothing in an
/// unbundled build. The answer is not awaited: startup must not block on it.
pub fn request_authorization() {
    let _ = platform::request();
}

/// The current state. Runs the blocking macOS query off the async workers.
#[tauri::command]
pub async fn notification_authorization() -> Authorization {
    tokio::task::spawn_blocking(platform::read)
        .await
        .unwrap_or(Authorization::Unavailable)
}

/// Asks macOS for permission (it prompts only while the state is not
/// determined) and reports the state once the user has answered. macOS
/// answers asynchronously, so the answer is awaited, not read straight away.
#[tauri::command]
pub async fn request_notification_authorization() -> Authorization {
    tokio::task::spawn_blocking(|| match platform::request() {
        Some(answer) => match answer.recv_timeout(PROMPT_WAIT) {
            Ok(true) => Authorization::Granted,
            // Denied, or no answer in time: the stored state is authoritative.
            _ => platform::read(),
        },
        None => Authorization::Unavailable,
    })
    .await
    .unwrap_or(Authorization::Unavailable)
}

pub fn text(e: &InboxEvent) -> (String, String) {
    match e {
        InboxEvent::RequestOpened { machine_name, agent_title, request_title, .. } => {
            (format!("{agent_title} on {machine_name}"), request_title.clone())
        }
        // No reason text: it is the source's and may hold a command (D12).
        InboxEvent::InputWait { machine_name, agent_title, .. } => {
            (format!("{agent_title} on {machine_name}"), "Waiting on you".to_owned())
        }
    }
}

pub async fn run(app: AppHandle, mut events: broadcast::Receiver<InboxEvent>) {
    loop {
        match events.recv().await {
            Ok(e) if !crate::panel::is_visible() => {
                let (title, body) = text(&e);
                // The macOS backend can block for up to 2 s waiting for
                // delivery, so keep it off the async workers.
                let app = app.clone();
                tokio::task::spawn_blocking(move || {
                    if let Err(error) = show(&app, &title, &body) {
                        tracing::error!(%error, "could not show notification");
                    }
                });
            }
            Ok(_) => {}
            Err(broadcast::error::RecvError::Lagged(_)) => continue,
            Err(broadcast::error::RecvError::Closed) => break,
        }
    }
}

/// How long a post waits for macOS to accept or refuse it.
#[cfg(target_os = "macos")]
const POST_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

/// macOS's answer to one post. No answer is a failure, never a success.
#[cfg(target_os = "macos")]
fn accepted(answer: &std::sync::mpsc::Receiver<Result<(), String>>, wait: std::time::Duration) -> Result<(), String> {
    answer
        .recv_timeout(wait)
        .unwrap_or_else(|_| Err("macOS did not confirm the notification".to_owned()))
}

#[cfg(target_os = "macos")]
fn show(_app: &AppHandle, title: &str, body: &str) -> Result<(), String> {
    platform::post(title, body)
}

#[cfg(not(target_os = "macos"))]
fn show(app: &AppHandle, title: &str, body: &str) -> Result<(), String> {
    use tauri_plugin_notification::NotificationExt;

    app.notification()
        .builder()
        .title(title)
        .body(body)
        .show()
        .map_err(|error| error.to_string())
}

/// Permission and delivery both go through UNUserNotificationCenter. macOS
/// refuses posts through the older NSUserNotificationCenter from a process that
/// has used this one, and does not tell the app.
#[cfg(target_os = "macos")]
mod platform {
    use super::{Authorization, POST_WAIT, accepted, authorization_from_status};
    use block2::{DynBlock, RcBlock};
    use objc2::rc::Retained;
    use objc2::runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject};
    use objc2::{AnyThread, define_class, msg_send};
    use objc2_foundation::{NSBundle, NSError, NSString, NSUUID};
    use objc2_user_notifications::{
        UNAuthorizationOptions, UNMutableNotificationContent, UNNotification,
        UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationSettings,
        UNUserNotificationCenter, UNUserNotificationCenterDelegate,
    };
    use std::ptr::NonNull;
    use std::sync::mpsc;
    use std::time::Duration;

    define_class!(
        // SAFETY: NSObject has no subclassing requirements, and this has no Drop.
        #[unsafe(super(NSObject))]
        struct Presenter;

        // SAFETY: NSObjectProtocol has no safety requirements.
        unsafe impl NSObjectProtocol for Presenter {}

        // SAFETY: the signature matches the protocol's.
        unsafe impl UNUserNotificationCenterDelegate for Presenter {
            #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
            fn will_present(
                &self,
                _center: &UNUserNotificationCenter,
                _notification: &UNNotification,
                answer: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
            ) {
                answer.call((UNNotificationPresentationOptions::Banner | UNNotificationPresentationOptions::List,));
            }
        }
    );

    /// macOS hides the banners of the active app unless a delegate asks for
    /// them. Clicking a banner makes this app active with its panel closed, so
    /// without this the next request would go unnoticed.
    pub fn show_while_active() {
        if !bundled() {
            return;
        }
        let presenter = Presenter::alloc().set_ivars(());
        // SAFETY: plain NSObject initializer.
        let presenter: Retained<Presenter> = unsafe { msg_send![super(presenter), init] };
        UNUserNotificationCenter::currentNotificationCenter()
            .setDelegate(Some(ProtocolObject::from_ref(&*presenter)));
        // The center holds its delegate weakly; this one lives as long as the app.
        std::mem::forget(presenter);
    }

    /// `currentNotificationCenter` raises an Objective-C exception, which
    /// aborts the process, outside a bundle (`tauri dev`, unit-test binaries).
    /// Those builds report `Unavailable` and post nothing.
    fn bundled() -> bool {
        NSBundle::mainBundle().bundlePath().to_string().ends_with(".app")
    }

    /// Starts the request. The receiver gets macOS's `granted` answer when
    /// the prompt is closed; `None` when the build is not bundled. A failed
    /// request sends `false`, so the caller falls back to reading the stored
    /// state at once.
    pub fn request() -> Option<mpsc::Receiver<bool>> {
        if !bundled() {
            return None;
        }
        let (tx, rx) = mpsc::channel();
        let options = UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound;
        let block = RcBlock::new(move |granted: Bool, error: *mut NSError| {
            if error.is_null() {
                let _ = tx.send(granted.as_bool());
            } else {
                tracing::warn!("notification permission request failed");
                // Answer now so the caller falls back to the stored state
                // instead of waiting out the prompt timeout.
                let _ = tx.send(false);
            }
        });
        UNUserNotificationCenter::currentNotificationCenter()
            .requestAuthorizationWithOptions_completionHandler(options, &block);
        Some(rx)
    }

    pub fn read() -> Authorization {
        if !bundled() {
            return Authorization::Unavailable;
        }
        let (tx, rx) = mpsc::channel();
        let block = RcBlock::new(move |settings: NonNull<UNNotificationSettings>| {
            // SAFETY: the framework passes a settings object that stays valid
            // for the duration of this callback.
            let raw = unsafe { settings.as_ref() }.authorizationStatus().0;
            let _ = tx.send(raw);
        });
        UNUserNotificationCenter::currentNotificationCenter()
            .getNotificationSettingsWithCompletionHandler(&block);
        match rx.recv_timeout(Duration::from_secs(2)) {
            Ok(raw) => authorization_from_status(raw),
            Err(_) => Authorization::Unavailable,
        }
    }

    /// Posts at once, without sound, under a new id so no post replaces
    /// another. Blocks until macOS accepts or refuses it.
    pub fn post(title: &str, body: &str) -> Result<(), String> {
        if !bundled() {
            return Err("macOS notifications need the app bundle".to_owned());
        }
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(title));
        content.setBody(&NSString::from_str(body));
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
            &NSUUID::new().UUIDString(),
            &content,
            None,
        );
        let (tx, rx) = mpsc::channel();
        let block = RcBlock::new(move |error: *mut NSError| {
            // SAFETY: null, or an error that stays valid during this callback.
            let _ = tx.send(match unsafe { error.as_ref() } {
                None => Ok(()),
                Some(e) => Err(format!("macOS refused the notification: {} {}", e.domain(), e.code())),
            });
        });
        UNUserNotificationCenter::currentNotificationCenter()
            .addNotificationRequest_withCompletionHandler(&request, Some(&block));
        accepted(&rx, POST_WAIT)
    }
}

#[cfg(not(target_os = "macos"))]
mod platform {
    use super::Authorization;

    pub fn show_while_active() {}

    pub fn request() -> Option<std::sync::mpsc::Receiver<bool>> {
        None
    }

    pub fn read() -> Authorization {
        Authorization::Unavailable
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notification_status_values_map_to_the_settings_states() {
        assert_eq!(authorization_from_status(0), Authorization::NotDetermined);
        assert_eq!(authorization_from_status(1), Authorization::Denied);
        assert_eq!(authorization_from_status(2), Authorization::Granted);
        assert_eq!(authorization_from_status(3), Authorization::Granted);
        assert_eq!(authorization_from_status(4), Authorization::Granted);
        assert_eq!(authorization_from_status(9), Authorization::Unavailable);
    }

    #[test]
    fn an_unbundled_test_process_reports_unavailable_without_asking_macos() {
        // Asking UNUserNotificationCenter here would abort the test binary.
        assert_eq!(platform::read(), Authorization::Unavailable);
        assert!(platform::request().is_none());
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn a_post_macos_did_not_accept_is_an_error() {
        use std::{sync::mpsc, time::Duration};
        // An unbundled process cannot post, and must not claim it did.
        assert!(platform::post("title", "body").is_err());

        let answer = |sent: Option<Result<(), String>>| {
            let (tx, rx) = mpsc::channel();
            if let Some(sent) = sent {
                tx.send(sent).unwrap();
            }
            // `tx` stays open, so a missing answer runs into the timeout.
            let result = accepted(&rx, Duration::from_millis(10));
            drop(tx);
            result
        };
        assert_eq!(answer(Some(Ok(()))), Ok(()));
        assert_eq!(answer(Some(Err("refused".into()))), Err("refused".into()));
        assert!(answer(None).is_err());
    }

    /// Only a live check can show a banner. This keeps the mixed-API failure
    /// out: on macOS the plugin links the older API next to this one.
    #[test]
    fn the_mac_app_does_not_link_the_legacy_notification_api() {
        let manifest = include_str!("../Cargo.toml");
        assert!(!manifest.contains("mac-notification-sys"));
        let (_, rest) = manifest.split_once("[target.'cfg(not(target_os = \"macos\"))'.dependencies]").unwrap();
        let elsewhere = rest.split("\n[").next().unwrap();
        assert!(elsewhere.contains("tauri-plugin-notification"));
        assert_eq!(manifest.matches("tauri-plugin-notification").count(), 1);
    }

    #[test]
    fn notification_text_never_includes_detail() {
        let e = InboxEvent::RequestOpened {
            machine_key: "m".into(),
            machine_name: "devbox".into(),
            agent_title: "api refactor".into(),
            request_title: "Bash".into(),
            request_id: "r".into(),
        };
        assert_eq!(
            text(&e),
            ("api refactor on devbox".to_string(), "Bash".to_string())
        );
        let w = InboxEvent::InputWait {
            machine_key: "m".into(),
            machine_name: "devbox".into(),
            agent_title: "deploy".into(),
        };
        assert_eq!(text(&w), ("deploy on devbox".to_string(), "Waiting on you".to_string()));
    }
}
