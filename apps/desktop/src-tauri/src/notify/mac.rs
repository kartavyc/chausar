//! Bridge the process-lifetime notification delegate to the trusted main
//! webview. On cold launch neither the webview nor an engine need exist yet.
use super::{
    current, now,
    receipts::{self, Target},
};
use std::{
    ffi::{CStr, CString, c_char},
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, Manager};

static DELIVERY: Mutex<()> = Mutex::new(());
static APP: OnceLock<AppHandle> = OnceLock::new();
static INBOX: Mutex<Inbox> = Mutex::new(Inbox { pending: None, seen: Vec::new() });

struct Inbox {
    pending: Option<(String, Instant, bool)>,
    seen: Vec<String>,
}

impl Inbox {
    fn activate(&mut self, key: &str, unlocked: bool) -> bool {
        if key.len() != 32
            || !key.bytes().all(|b| b.is_ascii_hexdigit())
            || self.seen.iter().any(|s| s == key)
        {
            return false;
        }
        if self.seen.len() == 128 {
            self.seen.remove(0);
        }
        self.seen.push(key.to_owned());
        self.pending = Some((key.to_owned(), Instant::now(), unlocked));
        true
    }
}

unsafe extern "C" {
    fn chausar_notices_install(callback: extern "C" fn(*const c_char));
    fn chausar_preview_epoch() -> u64;
    fn chausar_notice_show(
        key: *const c_char,
        title: *const c_char,
        body: *const c_char,
        test: bool,
        preview: bool,
        epoch: u64,
    );
    fn chausar_notices_permitted() -> bool;
    fn chausar_notices_enable();
    fn chausar_notices_remove();
    fn chausar_notice_retire(key: *const c_char);
}

pub fn install() {
    // SAFETY: AppKit launches on this thread. The callback has process lifetime.
    unsafe { chausar_notices_install(activate) };
}

pub fn permitted() -> bool {
    // SAFETY: an atomic read, refreshed at launch and when the app becomes active.
    unsafe { chausar_notices_permitted() }
}

pub fn enable() {
    // SAFETY: called only from an explicit change by a focused local window.
    unsafe { chausar_notices_enable() }
}

pub fn ready(app: &AppHandle) {
    let _ = APP.set(app.clone());
}

extern "C" fn activate(key: *const c_char) {
    if key.is_null() {
        return;
    }
    // SAFETY: the delegate owns this NSString through the call.
    let Ok(key) = unsafe { CStr::from_ptr(key) }.to_str() else { return };
    let unlocked = crate::screen_key::unlocked();
    if !INBOX.lock().is_ok_and(|mut inbox| inbox.activate(key, unlocked)) || !unlocked {
        return;
    }
    if let Some(app) = APP.get() {
        let _ = app.run_on_main_thread(move || {
            if crate::screen_key::unlocked() {
                crate::show_main(app);
                let _ = app.emit_to("main", "notice-clicked", ());
            }
        });
    }
}

fn index(app: &AppHandle) -> Option<PathBuf> {
    Some(app.path().app_config_dir().ok()?.join("notice-receipts-v1.json"))
}

fn owner(app: &AppHandle) -> Option<String> {
    let engine = app.state::<Arc<crate::Engine>>();
    let home = engine.home.canonicalize().ok()?;
    let connection = engine.conn()?;
    Some(receipts::digest(&serde_json::json!([
        "notice-owner",
        home.as_os_str().as_encoded_bytes(),
        connection.token
    ])))
}

pub fn retire(app: &AppHandle, gone: impl Fn(&Target) -> bool) {
    let (Some(path), Some(owner)) = (index(app), owner(app)) else { return };
    for key in receipts::retire(&path, &owner, gone) {
        if let Ok(key) = CString::new(key) {
            // SAFETY: only the random key is copied during this call.
            unsafe { chausar_notice_retire(key.as_ptr()) };
        }
    }
}

pub fn refresh(app: &AppHandle, space: &serde_json::Value, list: &serde_json::Value) {
    let (Some(workspace), Some(lines)) = (receipts::workspace(space), list.as_array()) else { return };
    let current: std::collections::HashSet<_> = lines
        .iter()
        .filter_map(|line| match Target::from_notice(space, line)? {
            Target::Local { id, .. } => Some(id),
            _ => None,
        })
        .collect();
    retire(app, |target| {
        matches!(target, Target::Local { workspace: w, id, briefing: false }
            if w == &workspace && !current.contains(id))
    });
}

pub fn clear(app: &AppHandle) {
    let Ok(_guard) = DELIVERY.lock() else { return };
    if let Some(path) = index(app) {
        receipts::clear(&path);
    }
    // SAFETY: the native center accepts calls from any thread.
    unsafe { chausar_notices_remove() };
}

pub fn take(app: &AppHandle) -> Option<Target> {
    let (key, at, unlocked) = INBOX.lock().ok()?.pending.take()?;
    let allowed = unlocked && at.elapsed() < Duration::from_secs(300) && super::allowed(app);
    Some(match (index(app), owner(app)) {
        (Some(path), Some(owner)) => receipts::consume(&path, &owner, &key, now(), allowed),
        _ => Target::Unavailable,
    })
}

pub fn show(app: &AppHandle, title: &str, body: &str, target: Option<Target>, test: bool) {
    let Ok(_guard) = DELIVERY.lock() else { return };
    if !test && !current(app).allows(now()) {
        return;
    }
    let (Some(path), Some(owner)) = (index(app), owner(app)) else { return };
    let Some(key) = receipts::issue(&path, owner, target.unwrap_or(Target::Unavailable), now()) else {
        return;
    };
    // SAFETY: only reads an atomic counter. Take the snapshot before the
    // final screen-lock and preference checks, never after them.
    let epoch = unsafe { chausar_preview_epoch() };
    let preferences = current(app);
    if !test && !preferences.allows(now()) {
        return;
    }
    let (title, body) = if test { (title, body) } else { preferences.text(title, body) };
    let (Ok(key), Ok(title), Ok(body)) = (CString::new(key), CString::new(title), CString::new(body)) else {
        return;
    };
    // SAFETY: the native side copies all strings before this function returns.
    unsafe {
        chausar_notice_show(
            key.as_ptr(),
            title.as_ptr(),
            body.as_ptr(),
            test,
            !test && preferences.previews,
            epoch,
        )
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn duplicate_callbacks_cannot_replace_a_newer_click() {
        let mut inbox = Inbox { pending: None, seen: Vec::new() };
        assert!(!inbox.activate("not a receipt", true));
        assert!(inbox.activate(&"a".repeat(32), true));
        assert!(inbox.activate(&"b".repeat(32), false));
        assert!(!inbox.activate(&"a".repeat(32), true));
        assert!(!inbox.pending.unwrap().2);
    }
}
