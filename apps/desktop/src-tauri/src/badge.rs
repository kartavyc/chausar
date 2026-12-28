//! The Dock is shared by the whole app. Its readings come from the signed-in
//! server windows and carry only counts and opaque scope keys.

mod counts;

use counts::{Counts, Reading};
use serde::Deserialize;
use std::sync::Mutex;
use std::time::Instant;
use tauri::{AppHandle, Manager, WebviewWindow};

#[derive(Default)]
pub struct Badge(Mutex<Counts>);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    unread: u32,
    local_owner: bool,
}

fn publish(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let Some(count) = handle.state::<Badge>().0.lock().ok().map(|book| book.value(Instant::now())) else {
            return;
        };
        #[cfg(target_os = "macos")]
        if let Some(main) = objc2::MainThreadMarker::new() {
            // A last-window close still needs to clear the app's tile.
            let label = count.map(|n| objc2_foundation::NSString::from_str(&n.to_string()));
            objc2_app_kit::NSApp(main).dockTile().setBadgeLabel(label.as_deref());
        }
        #[cfg(not(target_os = "macos"))]
        for window in handle.webview_windows().values() {
            let _ = window.set_badge_count(count);
        }
    });
}

pub fn needs(app: &AppHandle, pending: i64) {
    if let Ok(mut book) = app.state::<Badge>().0.lock() {
        book.needs = pending.clamp(0, i64::from(u32::MAX)) as u32;
    }
    // Also expires readings from windows that stopped responding.
    publish(app);
}

pub fn clear(app: &AppHandle, label: &str) {
    if label != "main" && !label.starts_with("main-") {
        return;
    }
    if let Ok(mut book) = app.state::<Badge>().0.lock() {
        book.end(label, None);
    }
    publish(app);
}

pub fn main_visible(app: &AppHandle, visible: bool) {
    if let Ok(mut book) = app.state::<Badge>().0.lock() {
        book.main_visible(visible);
    }
    if !visible {
        publish(app);
    }
}

fn server_window(window: &WebviewWindow) -> bool {
    !crate::dock::is_dock(window.label())
        && window.url().is_ok_and(|url| crate::permissions::local(window.label(), &url))
}

fn fingerprint(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

#[tauri::command]
pub fn begin_badge(window: WebviewWindow, server: String, reader: String, started: u64) -> Option<u32> {
    if !server_window(&window) || !fingerprint(&server) || !fingerprint(&reader) {
        return None;
    }
    let number = window.state::<Badge>().0.lock().ok()?.begin(window.label(), server, reader, started);
    publish(window.app_handle());
    number
}

#[tauri::command]
pub fn report_badge(window: WebviewWindow, number: u32, started: u64, snapshot: Option<Snapshot>) -> bool {
    if !server_window(&window) {
        return false;
    }
    let reading = snapshot.map(|s| Reading { unread: s.unread, local_owner: s.local_owner });
    let accepted = window
        .state::<Badge>()
        .0
        .lock()
        .is_ok_and(|mut book| book.report(window.label(), number, started, reading, Instant::now()));
    if accepted {
        publish(window.app_handle());
    }
    accepted
}

#[tauri::command]
pub fn end_badge(window: WebviewWindow, number: u32, invalidated_at: Option<u64>) {
    if server_window(&window) {
        if let Ok(mut book) = window.state::<Badge>().0.lock() {
            if let Some(started) = invalidated_at {
                book.report(window.label(), number, started, None, Instant::now());
            }
            book.end(window.label(), Some(number));
        }
        publish(window.app_handle());
    }
}
