//! A keyboard shortcut is a device preference. Its selection belongs to a single new local
//! window. No screenshot, file path or text is passed through an event, URL or engine operation.
use tauri::WebviewWindow;

fn local(window: &WebviewWindow) -> bool {
    window.url().is_ok_and(|u| u.scheme() == "tauri" && u.host_str() == Some("localhost"))
}

#[tauri::command]
pub fn screen_shortcut(window: WebviewWindow, enabled: Option<bool>) -> Result<bool, &'static str> {
    if !local(&window) || (enabled.is_some() && !window.is_focused().unwrap_or(false)) {
        return Err("local");
    }
    #[cfg(target_os = "macos")]
    {
        use tauri::Manager;
        let app = window.app_handle();
        if let Some(next) = enabled {
            mac::change(app, next)?;
        }
        Ok(mac::active(app))
    }
    #[cfg(not(target_os = "macos"))]
    Ok(false)
}

#[tauri::command]
pub fn take_screen_selection(window: WebviewWindow) -> Result<tauri::ipc::Response, ()> {
    if !local(&window) {
        return Err(());
    }
    #[cfg(target_os = "macos")]
    {
        use tauri::Manager;
        let app = window.app_handle();
        let bytes = app.state::<mac::Switch>().take(window.label()).ok_or(())?;
        Ok(tauri::ipc::Response::new(bytes))
    }
    #[cfg(not(target_os = "macos"))]
    Err(())
}

#[cfg(target_os = "macos")]
pub mod mac {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};
    use std::{fs, thread};
    use tauri::menu::{CheckMenuItem, Menu};
    use tauri::{AppHandle, Emitter, Manager, WebviewUrl};
    use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
    use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

    const KEYS: &str = "CmdOrCtrl+Alt+Shift+S";
    const TTL: Duration = Duration::from_secs(60);
    const PREF: &str = "screen-shortcut-v1";

    struct Selection {
        label: String,
        expires: Instant,
        pixels: Vec<u8>,
    }

    #[derive(Default)]
    struct Pending(Option<Selection>);
    impl Pending {
        fn take(&mut self, label: &str, now: Instant) -> Option<Vec<u8>> {
            if self.0.as_ref()?.label != label {
                return None;
            }
            let s = self.0.take()?;
            (now < s.expires).then_some(s.pixels)
        }
    }

    pub(super) struct Switch {
        menu: CheckMenuItem<tauri::Wry>,
        pending: Mutex<Pending>,
        // An in-progress selection cannot survive switching the shortcut off and on.
        generation: AtomicU64,
    }
    impl Switch {
        pub(super) fn take(&self, label: &str) -> Option<Vec<u8>> {
            self.pending.lock().ok()?.take(label, Instant::now())
        }
    }

    pub(super) fn active(app: &AppHandle) -> bool {
        app.global_shortcut().is_registered(KEYS)
    }
    pub fn install(app: &AppHandle, menu: &Menu<tauri::Wry>) -> tauri::Result<()> {
        // No menu accelerator here. It would consume these keys even while switched off.
        let item = CheckMenuItem::with_id(
            app,
            "screen-key",
            "Ask about screen from any app (⌥⇧⌘S)",
            true,
            false,
            None::<&str>,
        )?;
        menu.insert(&item, 6)?;
        app.manage(Switch { menu: item, pending: Mutex::default(), generation: AtomicU64::new(0) });
        if let Ok(dir) = app.path().app_config_dir()
            && fs::read(dir.join(PREF)).is_ok_and(|v| v == b"on")
        {
            apply_from_menu(app, true);
        }
        Ok(())
    }

    pub fn toggle(app: &AppHandle) {
        apply_from_menu(app, !active(app));
    }
    fn apply_from_menu(app: &AppHandle, enabled: bool) {
        if let Err(reason) = change(app, enabled) {
            let message = match reason {
                "conflict" => {
                    "The Mac shortcut ⌥⇧⌘S is unavailable. Check other apps or use ⇧⌘S in a Chausar message."
                }
                "release" => "The Mac could not release ⌥⇧⌘S. Quit Chausar to release it.",
                _ => {
                    "Your shortcut choice could not be saved on this Mac. Check access to Chausar’s settings."
                }
            };
            warn(app, message);
        }
    }

    fn warn(app: &AppHandle, message: &str) {
        app.dialog()
            .message(message.to_owned())
            .title("Ask about screen")
            .kind(MessageDialogKind::Warning)
            .show(|_| {});
    }

    // Registration, rather than the saved preference or the menu checkmark, is the source
    // of truth. A failed registration must not prompt a fresh attempt at every login.
    fn set_enabled(
        current: bool,
        next: bool,
        bind: impl FnOnce() -> bool,
        release: impl FnOnce() -> bool,
        save: impl FnOnce(bool) -> bool,
    ) -> Result<(), &'static str> {
        if current == next {
            return Ok(());
        }
        if next {
            if !bind() {
                save(false);
                return Err("conflict");
            }
            if !save(true) {
                release();
                return Err("save");
            }
        } else {
            let saved = save(false);
            if !release() {
                return Err("release");
            }
            if !saved {
                return Err("save");
            }
        }
        Ok(())
    }
    pub(super) fn change(app: &AppHandle, next: bool) -> Result<(), &'static str> {
        let state = app.state::<Switch>();
        let previous = active(app);
        let result = set_enabled(
            previous,
            next,
            || {
                app.global_shortcut()
                    .on_shortcut(KEYS, |app, _, event| {
                        if event.state == ShortcutState::Pressed {
                            start(app, true);
                        }
                    })
                    .is_ok()
            },
            || app.global_shortcut().unregister(KEYS).is_ok(),
            |enabled| {
                let Ok(dir) = app.path().app_config_dir() else { return false };
                let path = dir.join(PREF);
                if enabled {
                    fs::create_dir_all(dir).is_ok() && fs::write(path, b"on").is_ok()
                } else {
                    match fs::remove_file(path) {
                        Ok(()) => true,
                        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
                    }
                }
            },
        );
        let enabled = active(app);
        if previous != enabled {
            state.generation.fetch_add(1, Ordering::SeqCst);
            if let Ok(mut slot) = state.pending.lock() {
                slot.0 = None;
            }
            let _ = app.emit("screen-shortcut-changed", enabled);
        }
        let _ = state.menu.set_checked(enabled);
        result
    }

    pub fn close(window: &tauri::Window) {
        if let Some(state) = window.try_state::<Switch>() {
            drop(state.take(window.label()));
        }
    }
    // This one-off action uses the same private preview as the global shortcut.
    // It neither registers a key nor re-enables an earlier preference.
    pub fn ask(app: &AppHandle) {
        start(app, false);
    }

    fn start(app: &AppHandle, from_shortcut: bool) {
        let generation = app.state::<Switch>().generation.load(Ordering::SeqCst);
        let app = app.clone();
        // Pick first, while the other app is still in front. Escape never opens a window.
        tauri::async_runtime::spawn_blocking(move || {
            if from_shortcut && !active(&app) {
                return;
            }
            let selected = crate::screen::mac::select(&app);
            let state = app.state::<Switch>();
            if generation != state.generation.load(Ordering::SeqCst) || (from_shortcut && !active(&app)) {
                return;
            }
            let bytes = match selected {
                Ok(data) if data.is_empty() => return,
                Ok(data) => data,
                Err(()) => {
                    return warn(
                        &app,
                        "Could not select that area. Check Mac screen recording access or try a smaller area.",
                    );
                }
            };
            let label = format!("main-{}", crate::WINDOWS.fetch_add(1, Ordering::Relaxed));
            {
                let Ok(mut pending) = state.pending.lock() else {
                    return;
                };
                if generation != state.generation.load(Ordering::SeqCst) {
                    return;
                }
                pending.0 =
                    Some(Selection { label: label.clone(), expires: Instant::now() + TTL, pixels: bytes });
            }
            let result = crate::window(&app, &label, WebviewUrl::default())
                .initialization_script(
                    r#"
                    if(location.protocol==='tauri:' && location.hostname==='localhost' &&
                        !sessionStorage.getItem('chausar.screen.started')) {
                        sessionStorage.setItem('chausar.screen.started','1');
                        history.replaceState(null,'','/chat/new');
                        window.__CHAUSAR_SCREEN__=true;
                    }
                "#,
                )
                .inner_size(860.0, 720.0)
                .min_inner_size(380.0, 480.0)
                .build();
            match result {
                Ok(window) => {
                    let _ = window.set_focus();
                }
                Err(_) => {
                    drop(state.take(&label));
                    return warn(&app, "Could not open a new conversation. Your selection was discarded.");
                }
            }
            // The owner might never reach a usable composer, for example during first setup.
            thread::spawn(move || {
                thread::sleep(TTL);
                drop(app.state::<Switch>().take(&label));
            });
        });
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn disabled_does_not_claim_keys_and_conflicts_do_not_stick() {
            let never = || panic!("unexpected shortcut action");
            assert_eq!(set_enabled(false, false, never, never, |_| panic!()), Ok(()));
            assert_eq!(set_enabled(false, true, || false, never, |v| !v), Err("conflict"));
            assert_eq!(set_enabled(true, false, never, || true, |v| !v), Ok(()));
            assert_eq!(set_enabled(true, false, never, || false, |v| !v), Err("release"));
            let released = std::cell::Cell::new(false);
            assert_eq!(
                set_enabled(
                    false,
                    true,
                    || true,
                    || {
                        released.set(true);
                        true
                    },
                    |_| false
                ),
                Err("save")
            );
            assert!(released.get());
            assert_ne!(
                KEYS.parse::<tauri_plugin_global_shortcut::Shortcut>().unwrap().id(),
                crate::SHORTCUT.parse::<tauri_plugin_global_shortcut::Shortcut>().unwrap().id()
            );
        }
        #[test]
        fn a_selection_is_single_use_private_to_one_window_and_expires() {
            let now = Instant::now();
            let pending = || {
                Pending(Some(Selection { label: "main-7".into(), expires: now + TTL, pixels: vec![1, 2, 3] }))
            };
            let mut p = pending();
            assert!(p.take("main", now).is_none());
            assert!(p.take("main-8", now).is_none());
            assert_eq!(p.take("main-7", now), Some(vec![1, 2, 3]));
            assert!(p.take("main-7", now).is_none());
            assert!(pending().take("main-7", now + TTL).is_none());
        }
    }
}
