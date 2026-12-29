//! The tray owns the last focused desk's menu, with a short lease. The desk
//! keeps the destinations and resolves a selection using its own connection.

use serde::Deserialize;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tauri::menu::{MenuItem, Submenu};
use tauri::{AppHandle, Emitter, EventTarget, Manager, WebviewWindow, Wry};

const ITEM: &str = "tray-recent-agent-";
const LIMIT: usize = 5;
const MAX_AGE: Duration = Duration::from_secs(30);

#[derive(Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Entry {
    key: String,
    name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    scope: u32,
    revision: u32,
    entries: Option<Vec<Entry>>,
}

#[derive(Default)]
struct Desk {
    owner: Option<String>,
    scope: u32,
    revision: u32,
    reading: Option<(Instant, Vec<Entry>)>,
}

impl Desk {
    fn reset(&mut self) {
        self.scope = self.scope.wrapping_add(1);
        self.revision = 0;
        self.reading = None;
    }

    fn focus(&mut self, label: &str) {
        // Floating agent windows and previews don't publish a desk menu.
        if !crate::permissions::app_label(label) || crate::dock::is_dock(label) {
            return;
        }
        if self.owner.as_deref() != Some(label) {
            self.reset();
            self.owner = Some(label.into());
        }
    }

    fn scope(&self, label: &str) -> Option<u32> {
        (self.owner.as_deref() == Some(label)).then_some(self.scope)
    }

    fn report(&mut self, label: &str, report: Report, now: Instant) -> bool {
        if self.scope(label) != Some(report.scope) || report.revision <= self.revision {
            return false;
        }
        self.revision = report.revision;
        self.reading = report.entries.and_then(|entries| {
            if entries.len() > LIMIT {
                return None;
            }
            let mut clean: Vec<Entry> = Vec::with_capacity(entries.len());
            for Entry { key, name } in entries {
                // Only the desk's opaque selection key and a short, plain-text name.
                let name = super::sessions::menu_name(&name);
                if key.len() != 32
                    || !key.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
                    || name.is_empty()
                    || clean.iter().any(|entry| entry.key == key)
                {
                    return None;
                }
                clean.push(Entry { key, name });
            }
            Some((now, clean))
        });
        true
    }

    fn entries(&self, now: Instant) -> Option<&[Entry]> {
        let (when, entries) = self.reading.as_ref()?;
        (now.saturating_duration_since(*when) < MAX_AGE).then_some(entries)
    }

    fn selected(&self, key: &str, now: Instant) -> Option<&str> {
        self.entries(now)?.iter().any(|entry| entry.key == key).then_some(self.owner.as_deref()?)
    }
}

struct Recent {
    list: Submenu<Wry>,
    desk: Mutex<Desk>,
    shown: Mutex<Option<Vec<Entry>>>,
    hindi: AtomicBool,
}

pub fn install(app: &AppHandle) -> tauri::Result<Submenu<Wry>> {
    let list = Submenu::with_id(app, "tray-recent-agents", "Recent agents", false)?;
    app.manage(Recent {
        list: list.clone(),
        desk: Mutex::default(),
        shown: Mutex::default(),
        hindi: false.into(),
    });
    Ok(list)
}

impl Recent {
    // Runs on the main thread. The desk lock never covers a native menu call.
    fn paint(&self, app: &AppHandle) -> tauri::Result<()> {
        let entries = self
            .desk
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entries(Instant::now())
            .map(<[Entry]>::to_vec);
        let hindi = self.hindi.load(Ordering::Relaxed);
        let title = match entries.as_deref() {
            Some([]) => super::text(hindi, "No recent agents", "हाल में सक्रिय कोई एजेंट नहीं"),
            _ => super::text(hindi, "Recent agents", "हाल में सक्रिय एजेंट"),
        };
        let mut shown = self.shown.lock().unwrap_or_else(|e| e.into_inner());
        if *shown != entries {
            self.list.set_enabled(false)?;
            for item in self.list.items()? {
                self.list.remove(&item)?;
            }
            for entry in entries.iter().flatten() {
                let item =
                    MenuItem::with_id(app, format!("{ITEM}{}", entry.key), &entry.name, true, None::<&str>)?;
                self.list.append(&item)?;
            }
            self.list.set_enabled(entries.as_ref().is_some_and(|entries| !entries.is_empty()))?;
            *shown = entries;
        }
        self.list.set_text(title)
    }
}

fn repaint(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(menu) = handle.try_state::<Recent>() {
            let _ = menu.paint(&handle);
        }
    });
}

pub fn language(app: &AppHandle, hindi: bool) {
    if let Some(menu) = app.try_state::<Recent>() {
        menu.hindi.store(hindi, Ordering::Relaxed);
        let _ = menu.paint(app);
    }
}

pub fn focused(app: &AppHandle, label: &str) {
    if let Some(menu) = app.try_state::<Recent>() {
        menu.desk.lock().unwrap_or_else(|e| e.into_inner()).focus(label);
        let _ = menu.paint(app);
    }
}

pub fn clear(app: &AppHandle, label: &str) {
    let Some(menu) = app.try_state::<Recent>() else { return };
    if let Ok(mut desk) = menu.desk.lock()
        && desk.scope(label).is_some()
    {
        desk.reset();
        drop(desk);
        repaint(app);
    }
}

pub fn expire(app: &AppHandle) {
    let Some(menu) = app.try_state::<Recent>() else { return };
    if let Ok(mut desk) = menu.desk.lock()
        && desk.reading.is_some()
        && desk.entries(Instant::now()).is_none()
    {
        desk.reading = None;
        drop(desk);
        repaint(app);
    }
}

fn desk_window(window: &WebviewWindow) -> bool {
    window.url().is_ok_and(|url| {
        crate::permissions::main_local(window.label(), window.as_ref().window().label(), &url)
    })
}

#[tauri::command]
pub fn tray_recent_scope(window: WebviewWindow) -> Option<u32> {
    if !desk_window(&window) {
        return None;
    }
    window.try_state::<Recent>()?.desk.lock().ok()?.scope(window.label())
}

#[tauri::command]
pub fn tray_recent_report(window: WebviewWindow, report: Report) {
    if !desk_window(&window) {
        return;
    }
    if let Some(menu) = window.try_state::<Recent>()
        && menu.desk.lock().is_ok_and(|mut desk| desk.report(window.label(), report, Instant::now()))
    {
        repaint(window.app_handle());
    }
}

pub fn open(app: &AppHandle, id: &str) -> bool {
    let Some(key) = id.strip_prefix(ITEM) else { return false };
    let Some(menu) = app.try_state::<Recent>() else { return true };
    let window =
        menu.desk.lock().ok().and_then(|desk| app.get_webview_window(desk.selected(key, Instant::now())?));
    if let Some(window) = window.filter(desk_window)
        && window.show().is_ok()
        && window.unminimize().is_ok()
        && window.set_focus().is_ok()
    {
        if window.label() == "main" {
            crate::badge::main_visible(app, true);
            crate::account_passkey::reopen_window(&window.as_ref().window());
        }
        let _ = window.emit_to(EventTarget::webview_window(window.label()), "tray-recent-agent", key);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(desk: &Desk, revision: u32, names: &[&str]) -> Report {
        let entries = names
            .iter()
            .enumerate()
            .map(|(i, name)| Entry { key: format!("{i:032x}"), name: (*name).into() })
            .collect();
        Report { scope: desk.scope, revision, entries: Some(entries) }
    }

    #[test]
    fn scopes_rows_to_the_last_focused_desk_and_expires_old_clicks() {
        let now = Instant::now();
        let mut desk = Desk::default();
        desk.focus("main");
        let initial = report(&desk, 1, &["Research"]);
        assert!(!desk.report("main-2", report(&desk, 1, &["Another server"]), now));
        assert!(desk.report("main", initial, now));
        let key = "0".repeat(32);
        assert_eq!(desk.selected(&key, now), Some("main"));
        assert_eq!(desk.selected(&key, now + MAX_AGE), None);
        let old = report(&desk, 2, &["Research"]);
        desk.focus("main-2");
        desk.focus("main");
        assert!(!desk.report("main", old, now));
        assert_eq!(desk.selected(&key, now), None);
    }

    #[test]
    fn compact_windows_and_previews_leave_the_last_desk_in_charge() {
        let now = Instant::now();
        let mut desk = Desk::default();
        desk.focus("main-2");
        let initial = report(&desk, 1, &["Orders"]);
        let key = initial.entries.as_ref().unwrap()[0].key.clone();
        assert!(desk.report("main-2", initial, now));
        let scope = desk.scope("main-2").unwrap();
        for label in ["compact", &format!("compact-{}", "a".repeat(64)), "preview"] {
            desk.focus(label);
            assert!(!desk.report(label, report(&desk, 2, &["Other"]), now));
            assert_eq!(desk.scope("main-2"), Some(scope));
            assert_eq!(desk.selected(&key, now), Some("main-2"));
        }
        desk.focus("main");
        assert_eq!(desk.selected(&key, now), None);
    }

    #[test]
    fn rejects_old_reports_and_bounds_and_cleans_menu_labels() {
        let now = Instant::now();
        let mut desk = Desk::default();
        desk.focus("main");
        assert!(desk.report("main", report(&desk, 2, &["नाम & Co\u{202e}\nResearch"]), now));
        assert_eq!(desk.entries(now).unwrap()[0].name, "नाम && Co Research");
        assert!(!desk.report("main", report(&desk, 1, &["Previous role"]), now));
        assert!(desk.report("main", report(&desk, 3, &["Too many"; LIMIT + 1]), now));
        assert!(desk.entries(now).is_none());
        assert!(desk.report("main", report(&desk, 4, &[]), now));
        assert!(desk.entries(now).unwrap().is_empty());
        desk.reset();
        assert!(desk.entries(now).is_none());
    }
}
