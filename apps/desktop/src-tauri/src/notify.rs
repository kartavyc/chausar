//! Notification click targets are opaque and never confer access.
#[cfg(target_os = "macos")]
pub(super) mod mac;
#[cfg(any(target_os = "macos", test))]
mod receipts;
#[cfg(target_os = "macos")]
pub use receipts::Target as Click;

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::AppHandle;
use tauri::{Emitter, Manager, WebviewWindow};

/// Local to this installation. A second workspace or remote server cannot change it.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq)]
pub struct Preferences {
    pub enabled: bool,
    previews: bool,
    muted_until: u64,
}

impl Preferences {
    fn read(path: &Path) -> Result<Self, &'static str> {
        match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| "settings"),
            // Keep the desktop shell's existing notifications, but hide work by default.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                Ok(Self { enabled: true, previews: false, muted_until: 0 })
            }
            Err(_) => Err("settings"),
        }
    }

    fn save(&self, path: &Path) -> Result<(), &'static str> {
        let tmp = path.with_extension("new");
        fs::create_dir_all(path.parent().ok_or("settings")?).map_err(|_| "settings")?;
        fs::write(&tmp, serde_json::to_vec(self).map_err(|_| "settings")?).map_err(|_| "settings")?;
        fs::rename(tmp, path).map_err(|_| "settings")
    }

    pub fn allows(&self, now: u64) -> bool {
        self.enabled && self.muted_until <= now
    }

    pub(super) fn allows_reply_titles(&self, now: u64) -> bool {
        self.previews && self.allows(now)
    }

    pub(super) fn text<'a>(&self, title: &'a str, body: &'a str) -> (&'a str, &'a str) {
        if self.previews {
            (title, body)
        } else if title.chars().any(|c| ('\u{0900}'..='\u{097f}').contains(&c)) {
            ("Chausar", "अपडेट देखने के लिए Chausar खोलें।")
        } else {
            ("Chausar", "Open Chausar to see the update.")
        }
    }

    fn change(&mut self, change: Change, now: u64) -> Result<(), &'static str> {
        match change {
            Change::Enabled { on } => {
                self.enabled = on;
                self.muted_until = 0;
                if !on {
                    self.previews = false;
                }
            }
            Change::Previews { on } if self.enabled => self.previews = on,
            Change::Mute { minutes: 0 } => self.muted_until = 0,
            Change::Mute { minutes } if self.enabled && matches!(minutes, 15 | 60 | 480) => {
                self.muted_until = now.saturating_add(minutes as u64 * 60_000);
            }
            _ => return Err("settings"),
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Change {
    Enabled { on: bool },
    Previews { on: bool },
    Mute { minutes: u16 },
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

fn file(app: &AppHandle) -> Result<std::path::PathBuf, &'static str> {
    Ok(app.path().app_config_dir().map_err(|_| "settings")?.join("notices-v1.json"))
}

static WRITING: Mutex<()> = Mutex::new(());

/// Fail quiet if an existing preference cannot be read. Never fall back to showing details.
fn configured(app: &AppHandle) -> Preferences {
    file(app).and_then(|p| Preferences::read(&p)).unwrap_or(Preferences {
        enabled: false,
        previews: false,
        muted_until: 0,
    })
}

pub fn current(app: &AppHandle) -> Preferences {
    let preferences = configured(app);
    #[cfg(target_os = "macos")]
    if !mac::permitted() {
        return Preferences { enabled: false, previews: false, ..preferences };
    }
    #[cfg(target_os = "macos")]
    if preferences.previews && !crate::screen_key::unlocked() {
        return Preferences { previews: false, ..preferences };
    }
    preferences
}

#[tauri::command]
pub fn notice_preferences(
    window: WebviewWindow,
    change: Option<Change>,
    test: Option<bool>,
    hindi: Option<bool>,
) -> Result<Preferences, &'static str> {
    let local = local(&window);
    let test = test.unwrap_or(false);
    if !local || ((test || change.is_some()) && !window.is_focused().unwrap_or(false)) {
        return Err("local");
    }
    let app = window.app_handle();
    let path = file(app)?;
    let _guard = WRITING.lock().map_err(|_| "settings")?;
    let mut prefs = Preferences::read(&path)?;
    if let Some(change) = change {
        #[cfg(target_os = "macos")]
        let before = prefs;
        prefs.change(change, now())?;
        prefs.save(&path)?;
        #[cfg(target_os = "macos")]
        if !prefs.allows(now()) || (before.previews && !prefs.previews) {
            mac::clear(app);
        }
        #[cfg(target_os = "macos")]
        if !before.enabled && prefs.enabled {
            mac::enable();
        }
        if !prefs.enabled {
            super::joined_notices::disabled(app);
        }
        let _ = app.emit("notice-preferences-changed", prefs);
    } else if test {
        if !prefs.allows(now()) {
            return Err("muted");
        }
        let message = if hindi == Some(true) {
            "यह एक नमूना सूचना है।"
        } else {
            "This is a test notice."
        };
        show(app, "Chausar", message, None, true);
    }
    Ok(prefs)
}

fn local(window: &WebviewWindow) -> bool {
    window.url().is_ok_and(|u| crate::permissions::local(window.label(), &u))
}

#[cfg(not(target_os = "macos"))]
#[derive(Serialize)]
pub enum Click {
    Computer,
    Workspace,
}

#[cfg(not(target_os = "macos"))]
impl Click {
    pub fn from_notice(_: &serde_json::Value, n: &serde_json::Value) -> Option<Self> {
        n["things"].get(0)?.as_str().map(|_| Click::Workspace)
    }
}

fn allowed(app: &AppHandle) -> bool {
    #[cfg(target_os = "macos")]
    if !crate::screen_key::unlocked() {
        return false;
    }
    // On cold launch the OS permission query may still be pending. It
    // governs delivery only. A click always checks the saved device choice.
    configured(app).allows(now())
}

#[tauri::command]
pub fn notice_open_allowed(window: WebviewWindow) -> bool {
    window.label() == "main" && local(&window) && allowed(window.app_handle())
}

#[tauri::command]
pub fn take_notice(window: WebviewWindow) -> Option<Click> {
    if window.label() != "main" || !local(&window) {
        return None;
    }
    #[cfg(target_os = "macos")]
    return mac::take(window.app_handle());
    #[cfg(not(target_os = "macos"))]
    None
}

pub fn workspace(app: &AppHandle, title: &str, body: &str, click: Click) {
    let preferences = current(app);
    if preferences.allows(now()) {
        #[cfg(not(target_os = "macos"))]
        let (title, body) = preferences.text(title, body);
        show(app, title, body, Some(click), false);
    }
}

/// A notice as the engine wrote it, in the workspace's language.
pub fn deliver(app: &AppHandle, title: &str, summary: &str, path: &str) {
    let preferences = current(app);
    if preferences.allows(now()) {
        #[cfg(not(target_os = "macos"))]
        let (title, summary) = preferences.text(title, summary);
        // Device-wide control alerts are the only notices without a workspace.
        let click = (path == "/settings/computer").then_some(Click::Computer);
        show(app, title, summary, click, false);
    }
}

pub fn page_answer(app: &AppHandle, message: &str) {
    if current(app).allows(now()) {
        show(app, "Chausar", message, None, false);
    }
}

fn show(app: &AppHandle, title: &str, summary: &str, click: Option<Click>, test: bool) {
    #[cfg(target_os = "macos")]
    mac::show(app, title, summary, click, test);
    #[cfg(not(target_os = "macos"))]
    {
        use tauri_plugin_notification::NotificationExt;
        let _ = (click, test);
        let _ = app.notification().builder().title(title).body(summary).show();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_defaults_hide_work_and_only_explicit_previews_show_it() {
        let dir = std::env::temp_dir().join(format!("chausar-notice-{}-{}", std::process::id(), now()));
        let path = dir.join("device.json");
        let mut prefs = Preferences::read(&path).unwrap();
        assert!(prefs.enabled);
        assert!(!prefs.allows_reply_titles(0));
        assert_eq!(
            prefs.text("Request · Team", "Private name"),
            ("Chausar", "Open Chausar to see the update.")
        );
        assert_eq!(prefs.text("अपडेट · Team", "Private name"), ("Chausar", "अपडेट देखने के लिए Chausar खोलें।"));
        prefs.change(Change::Previews { on: true }, 0).unwrap();
        assert!(prefs.allows_reply_titles(0));
        prefs.save(&path).unwrap();
        assert_eq!(
            Preferences::read(&path).unwrap().text("Request · Team", "Private name"),
            ("Request · Team", "Private name")
        );
        prefs.change(Change::Enabled { on: false }, 0).unwrap();
        prefs.save(&path).unwrap();
        let mut next = Preferences::read(&path).unwrap();
        assert!(!next.allows(now()));
        assert!(next.change(Change::Previews { on: true }, 0).is_err());
        next.change(Change::Enabled { on: true }, 0).unwrap();
        assert!(!next.previews);
        fs::write(&path, b"invalid").unwrap();
        assert!(Preferences::read(&path).is_err());
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn mute_has_a_deadline_and_can_end_early() {
        let mut prefs = Preferences { enabled: true, previews: true, muted_until: 0 };
        prefs.change(Change::Mute { minutes: 60 }, 12).unwrap();
        assert!(!prefs.allows(3_600_011));
        assert!(!prefs.allows_reply_titles(3_600_011));
        assert!(prefs.allows(3_600_012));
        assert!(prefs.change(Change::Mute { minutes: 61 }, 20).is_err());
        prefs.change(Change::Mute { minutes: 0 }, 20).unwrap();
        assert!(prefs.allows(20));
    }
}
