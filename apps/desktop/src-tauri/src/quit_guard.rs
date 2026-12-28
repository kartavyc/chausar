//! Bridge between the app-local Mac shortcut and the existing quit dialog.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Manager};

static APP: OnceLock<AppHandle> = OnceLock::new();
static HINDI: AtomicBool = AtomicBool::new(false);

unsafe extern "C" {
    fn chausar_quit_guard_install(
        prompt_open: extern "C" fn() -> bool,
        hindi: extern "C" fn() -> bool,
        confirm: extern "C" fn(),
    );
    fn chausar_quit_guard_clear();
    fn chausar_quit_guard_close();
}

extern "C" fn prompt_open() -> bool {
    APP.get().is_some_and(|app| app.state::<crate::QuitPrompt>().0.load(Ordering::Acquire))
}

extern "C" fn hindi() -> bool {
    HINDI.load(Ordering::Relaxed)
}

extern "C" fn confirm() {
    if let Some(app) = APP.get() {
        crate::quit(app);
    }
}

pub fn language(hindi: bool) {
    HINDI.store(hindi, Ordering::Relaxed);
}

pub fn install(app: &AppHandle) {
    if objc2::MainThreadMarker::new().is_some() && APP.set(app.clone()).is_ok() {
        // SAFETY: AppKit stays on the main thread and the callbacks have process lifetime.
        unsafe { chausar_quit_guard_install(prompt_open, hindi, confirm) };
    }
}

pub fn clear() {
    if objc2::MainThreadMarker::new().is_some() {
        // SAFETY: The hint and timer are only accessed on the main thread.
        unsafe { chausar_quit_guard_clear() };
    }
}

pub fn close() {
    if objc2::MainThreadMarker::new().is_some() {
        // SAFETY: The AppKit monitor and observers are removed on the main thread.
        unsafe { chausar_quit_guard_close() };
    }
}
