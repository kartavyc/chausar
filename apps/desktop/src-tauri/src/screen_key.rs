//! A keyboard shortcut is a device preference. Its selection belongs to a single new local
//! window. No screenshot, file path or text is passed through an event, URL or engine operation.
use tauri::WebviewWindow;

fn local(window: &WebviewWindow) -> bool {
    window.url().is_ok_and(|u| crate::permissions::local(window.label(), &u))
}

#[cfg(desktop)]
mod binding;

#[derive(Clone, serde::Serialize)]
pub struct ShortcutStatus {
    combo: String,
    enabled: bool,
}

#[tauri::command]
pub async fn screen_shortcut(
    window: WebviewWindow,
    enabled: Option<bool>,
    combo: Option<String>,
) -> Result<ShortcutStatus, &'static str> {
    #[cfg(desktop)]
    {
        use tauri::{Manager, async_runtime};
        let (send, mut receive) = async_runtime::channel(1);
        let source = window.clone();
        window
            .run_on_main_thread(move || {
                let result = if !local(&source)
                    || (enabled.is_some() || combo.is_some())
                        && (crate::dock::is_dock(source.label())
                            || !source.is_focused().unwrap_or(false)
                            || !source.is_visible().unwrap_or(false)
                            || source.is_minimized().unwrap_or(true))
                {
                    Err("local")
                } else {
                    desktop::configure(source.app_handle(), enabled, combo)
                };
                let _ = send.try_send(result);
            })
            .map_err(|_| "local")?;
        receive.recv().await.ok_or("local")?
    }
    #[cfg(not(desktop))]
    {
        let _ = (window, enabled, combo);
        Err("unsupported")
    }
}

// Probe on a worker, never the menu thread. This checks the login session
// only, without registering a shortcut or asking for screen recording access.
#[cfg(any(target_os = "linux", windows))]
pub(crate) use crate::screen::unlocked;

#[cfg(target_os = "macos")]
mod console;
#[cfg(target_os = "macos")]
pub(crate) use console::unlocked;

#[tauri::command]
pub async fn take_screen_selection(window: WebviewWindow) -> Result<tauri::ipc::Response, ()> {
    if !local(&window) {
        return Err(());
    }
    #[cfg(desktop)]
    {
        use tauri::Manager;
        let app = window.app_handle();
        if !crate::screen::active_local(&window)
            || !tauri::async_runtime::spawn_blocking(unlocked).await.unwrap_or(false)
            || !crate::screen::active_local(&window)
        {
            drop(app.state::<desktop::Switch>().take(window.label()));
            return Err(());
        }
        // Check expiry and revocation after the session probe, which can take time.
        let bytes = app.state::<desktop::Switch>().take(window.label()).ok_or(())?;
        Ok(tauri::ipc::Response::new(bytes))
    }
    #[cfg(not(desktop))]
    Err(())
}

#[cfg(desktop)]
pub mod desktop {
    use super::ShortcutStatus;
    use super::binding::{Binding, Combination};
    #[cfg(target_os = "macos")]
    use std::ffi::c_void;
    use std::path::PathBuf;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::thread;
    use std::time::{Duration, Instant};
    use tauri::menu::{CheckMenuItem, Menu};
    use tauri::{AppHandle, Emitter, Manager, WebviewUrl};
    use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
    use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

    const TTL: Duration = Duration::from_secs(60);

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
        dir: Option<PathBuf>,
        binding: Mutex<Binding>,
        hindi: AtomicBool,
        #[cfg(any(target_os = "linux", windows))]
        recording: Mutex<Option<String>>,
        pending: Mutex<Pending>,
        // Invalidate selections started with a binding that has been disabled or replaced.
        generation: AtomicU64,
    }
    impl Switch {
        pub(super) fn take(&self, label: &str) -> Option<Vec<u8>> {
            self.pending.lock().ok()?.take(label, Instant::now())
        }
        fn binding(&self) -> Binding {
            self.binding.lock().unwrap().clone()
        }

        fn t(&self, en: &'static str, hi: &'static str) -> &'static str {
            if self.hindi.load(Ordering::Relaxed) { hi } else { en }
        }

        fn reflect(&self, binding: &Binding) {
            let title = self.t("Ask about screen from any app", "किसी भी ऐप से स्क्रीन के बारे में पूछें");
            #[cfg(any(target_os = "linux", windows))]
            let keys =
                binding.combo.replace("mod+", "Ctrl+").replace("shift+", "Shift+").replace("alt+", "Alt+");
            #[cfg(target_os = "macos")]
            let keys: String = binding
                .combo
                .split('+')
                .map(|part| match part {
                    "mod" => "⌘".into(),
                    "ctrl" => "⌃".into(),
                    "alt" => "⌥".into(),
                    "shift" => "⇧".into(),
                    "space" => "Space".into(),
                    key => key.to_ascii_uppercase(),
                })
                .collect();
            let _ = self.menu.set_text(format!("{title} ({keys})"));
            let _ = self.menu.set_checked(binding.enabled);
        }

        fn save(&self, binding: &Binding) -> bool {
            self.dir.as_ref().is_some_and(|dir| binding.save(dir).is_ok())
        }
    }

    impl From<Binding> for ShortcutStatus {
        fn from(binding: Binding) -> Self {
            Self { combo: binding.combo, enabled: binding.enabled }
        }
    }

    pub fn install(app: &AppHandle, menu: &Menu<tauri::Wry>) -> tauri::Result<()> {
        // A menu accelerator would consume these keys even while switched off.
        let item = CheckMenuItem::with_id(
            app,
            "screen-key",
            "Ask about screen from any app",
            crate::screen::available(),
            false,
            None::<&str>,
        )?;
        menu.insert(&item, 6)?;
        let dir = app.path().app_config_dir().ok();
        let mut binding = dir.as_deref().map(Binding::load).unwrap_or_default();
        app.manage(Switch {
            menu: item,
            dir,
            binding: Mutex::new(Binding { enabled: false, ..binding.clone() }),
            hindi: AtomicBool::new(crate::locale::hindi(app)),
            #[cfg(any(target_os = "linux", windows))]
            recording: Mutex::default(),
            pending: Mutex::default(),
            generation: AtomicU64::new(0),
        });
        let state = app.state::<Switch>();
        if !crate::screen::available() {
            binding.enabled = false;
        }
        if let Err(reason) = binding.restore(|key| register(app, key), |saved| state.save(saved)) {
            warn_setting(app, reason);
        }
        state.reflect(&binding);
        *state.binding.lock().unwrap() = binding;
        Ok(())
    }

    pub fn language(app: &AppHandle, hindi: bool) {
        if let Some(state) = app.try_state::<Switch>()
            && state.hindi.swap(hindi, Ordering::Relaxed) != hindi
        {
            state.reflect(&state.binding());
        }
    }

    #[cfg(any(target_os = "linux", windows))]
    pub fn menu(window: &tauri::WebviewWindow, hindi: bool, recording: bool) {
        language(window.app_handle(), hindi);
        *window.state::<Switch>().recording.lock().unwrap() = recording.then(|| window.label().to_owned());
    }

    #[cfg(any(target_os = "linux", windows))]
    fn recording(app: &AppHandle) -> bool {
        let label = app.state::<Switch>().recording.lock().unwrap().clone();
        label.and_then(|id| app.get_webview_window(&id)).is_some_and(|w| w.is_focused().unwrap_or(false))
    }

    pub fn toggle(app: &AppHandle) {
        let state = app.state::<Switch>();
        let next = !state.binding().enabled;
        if let Err(reason) = configure(app, Some(next), None) {
            // The tray checks the menu item on click, before the shortcut is registered.
            let _ = state.menu.set_checked(state.binding().enabled);
            warn_setting(app, reason);
        }
    }

    fn warn_setting(app: &AppHandle, reason: &str) {
        let state = app.state::<Switch>();
        let message = match reason {
            "conflict" => state.t(
                "This shortcut is unavailable. Choose another in Settings under Shortcuts.",
                "यह शॉर्टकट उपलब्ध नहीं है। सेटिंग्स में शॉर्टकट खोलें और दूसरा चुनें।",
            ),
            "release" => {
                state.t("Quit Chausar to release the shortcut.", "शॉर्टकट को खाली करने के लिए Chausar बंद करें।")
            }
            _ => state.t(
                "The shortcut setting could not be saved on this computer.",
                "इस कंप्यूटर पर शॉर्टकट की सेटिंग सहेजी नहीं जा सकी।",
            ),
        };
        warn(app, message);
    }

    fn warn(app: &AppHandle, message: &str) {
        let title = app.state::<Switch>().t("Ask about screen", "स्क्रीन के बारे में पूछें");
        app.dialog()
            .message(message.to_owned())
            .title(title)
            .buttons(crate::locale::ok(crate::locale::hindi(app)))
            .kind(MessageDialogKind::Warning)
            .show(|_| {});
    }

    // The plugin's normal Carbon registration can share a binding with another process.
    // Probe with Carbon's exclusive option first, then let the plugin own the callback.
    #[cfg(target_os = "macos")]
    #[repr(C)]
    struct HotKeyId {
        signature: u32,
        id: u32,
    }

    #[cfg(target_os = "macos")]
    unsafe extern "C" {
        #[link_name = "GetApplicationEventTarget"]
        fn application_event_target() -> *mut c_void;
        #[link_name = "RegisterEventHotKey"]
        fn register_event_hot_key(
            key_code: u32,
            modifiers: u32,
            id: HotKeyId,
            target: *mut c_void,
            options: u32,
            reference: *mut *mut c_void,
        ) -> i32;
        #[link_name = "UnregisterEventHotKey"]
        fn unregister_event_hot_key(reference: *mut c_void) -> i32;
    }

    #[cfg(target_os = "macos")]
    fn available(key: &Combination) -> bool {
        const EXCLUSIVE: u32 = 1;
        let mut reference = std::ptr::null_mut();
        // SAFETY: called only on the app's main thread. The probe has no action.
        unsafe {
            register_event_hot_key(
                key.key_code,
                key.modifiers,
                HotKeyId { signature: u32::from_be_bytes(*b"ChSp"), id: 0 },
                application_event_target(),
                EXCLUSIVE,
                &mut reference,
            ) == 0
                && !reference.is_null()
                && unregister_event_hot_key(reference) == 0
        }
    }

    fn register(app: &AppHandle, combo: &str) -> bool {
        let Some(key) = Combination::parse(combo) else { return false };
        let Ok(shortcut) = key.accelerator.parse::<Shortcut>() else { return false };
        let manager = app.global_shortcut();
        if manager.is_registered(shortcut) {
            return false;
        }
        #[cfg(target_os = "macos")]
        if !available(&key) {
            return false;
        }
        let combo = combo.to_owned();
        manager
            .on_shortcut(shortcut, move |app, _, event| {
                if event.state != ShortcutState::Pressed {
                    return;
                }
                #[cfg(target_os = "macos")]
                use crate::app_menu::native::recording;
                if app.state::<Switch>().binding().accepts(&combo) && !recording(app) {
                    start(app, true);
                }
            })
            .is_ok()
    }

    // All mutations run on the main thread, including the menu and settings commands.
    pub(super) fn configure(
        app: &AppHandle,
        enabled: Option<bool>,
        combo: Option<String>,
    ) -> Result<ShortcutStatus, &'static str> {
        let state = app.state::<Switch>();
        if !crate::screen::available() && enabled != Some(false) {
            return Err("unsupported");
        }
        let previous = state.binding();
        if enabled.is_none() && combo.is_none() {
            return Ok(previous.into());
        }
        let enabled = enabled.unwrap_or(previous.enabled);
        let combo = combo.unwrap_or_else(|| previous.combo.clone());
        if Combination::parse(&combo).is_none() {
            return Err("invalid");
        }
        let mut binding = previous.clone();
        let result = binding.change(
            Binding { enabled, combo },
            |key| register(app, key),
            |key| {
                Combination::parse(key)
                    .is_some_and(|key| app.global_shortcut().unregister(key.accelerator.as_str()).is_ok())
            },
            |next| state.save(next),
        );
        if binding != previous {
            *state.binding.lock().unwrap() = binding.clone();
            if binding.enabled || previous.enabled {
                state.generation.fetch_add(1, Ordering::SeqCst);
                if let Ok(mut slot) = state.pending.lock() {
                    slot.0 = None;
                }
            }
            state.reflect(&binding);
            let _ = app.emit("screen-shortcut-changed", ShortcutStatus::from(binding.clone()));
        }
        result.map(|()| binding.into())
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
            let state = app.state::<Switch>();
            if from_shortcut
                && (generation != state.generation.load(Ordering::SeqCst) || !state.binding().enabled)
            {
                return;
            }
            let selected = crate::screen::select(&app, None);
            if generation != state.generation.load(Ordering::SeqCst)
                || (from_shortcut && !state.binding().enabled)
            {
                return;
            }
            let bytes = match selected {
                Ok(data) if data.is_empty() => return,
                Ok(data) => data,
                Err(()) => {
                    #[cfg(target_os = "macos")]
                    let message = state.t(
                        "Check Screen & System Audio Recording in Privacy & Security on this Mac, then select a smaller area.",
                        "इस Mac पर गोपनीयता और सुरक्षा में स्क्रीन और सिस्टम ऑडियो रिकॉर्डिंग की अनुमति जाँचें, फिर छोटा हिस्सा चुनें।",
                    );
                    #[cfg(windows)]
                    let message = state.t(
                        "Unlock this computer and check that Windows PowerShell is available. Press Tab to switch screens before dragging over a smaller area.",
                        "कंप्यूटर का लॉक खोलें और जाँचें कि Windows PowerShell उपलब्ध है। स्क्रीन बदलने के लिए Tab दबाएँ, फिर खींचकर छोटा हिस्सा चुनें।",
                    );
                    #[cfg(target_os = "linux")]
                    let message = state.t(
                        "Use an unlocked local X11 session with loginctl, slop and maim. Select a smaller area on one screen. Wayland is not supported.",
                        "स्थानीय X11 सत्र का लॉक खोलें और जाँचें कि loginctl, slop और maim उपलब्ध हैं। एक ही स्क्रीन पर छोटा हिस्सा चुनें। Wayland पर यह सुविधा उपलब्ध नहीं है।",
                    );
                    return warn(&app, message);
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
                .initialization_script(crate::permissions::local_script(
                    r#"
                    if(!new URLSearchParams(location.search).has('recover') && !sessionStorage.getItem('chausar.screen.started')) {
                        sessionStorage.setItem('chausar.screen.started','1');
                        history.replaceState(null,'','/chat/new');
                        window.__CHAUSAR_SCREEN__=true;
                    }
                "#,
                ))
                .inner_size(860.0, 720.0)
                .min_inner_size(380.0, 480.0)
                .build();
            match result {
                Ok(window) => {
                    let _ = window.set_focus();
                }
                Err(_) => {
                    drop(state.take(&label));
                    return warn(
                        &app,
                        state.t(
                            "Could not open a new conversation. Your selection was discarded.",
                            "नई बातचीत नहीं खुल सकी। चुना हुआ हिस्सा हटा दिया गया।",
                        ),
                    );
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
