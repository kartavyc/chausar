//! The desktop application menu belongs to the focused window. A webview can
//! report availability, never supply a command, destination, label or key.
#[derive(serde::Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct Available {
    desk: bool,
    new_chat: bool,
    #[serde(default)]
    stop_agents: bool,
    back: bool,
    forward: bool,
    larger: bool,
    smaller: bool,
    reset: bool,
    hindi: bool,
    #[serde(default)]
    recording: bool,
}

#[cfg(desktop)]
impl Available {
    // On teardown the UI sends an all-false availability report. Its English
    // placeholder must never become a language choice.
    fn language(self) -> Option<bool> {
        self.desk.then_some(self.hindi)
    }
}

#[tauri::command]
pub fn desktop_menu(window: tauri::WebviewWindow, available: Available) -> Result<(), &'static str> {
    #[cfg(desktop)]
    {
        use tauri::Manager;
        if !active(&window) {
            return Err("local");
        }
        let app = window.app_handle().clone();
        app.clone()
            .run_on_main_thread(move || {
                // A different desk may have taken focus while this report was queued.
                if !active(&window) {
                    return;
                }
                if let Some(hindi) = available.language() {
                    crate::locale::remember(&app, hindi);
                }
                #[cfg(any(target_os = "macos", windows))]
                app.state::<native::Items>().set(available);
                #[cfg(any(target_os = "linux", windows))]
                crate::screen_key::desktop::menu(&window, crate::locale::hindi(&app), available.recording);
            })
            .map_err(|_| "local")
    }
    #[cfg(not(desktop))]
    {
        let _ = (window, available);
        Err("unsupported")
    }
}

#[cfg(desktop)]
fn active(window: &tauri::WebviewWindow) -> bool {
    window.url().is_ok_and(|url| {
        accepts(
            window.label(),
            window.as_ref().window().label(),
            &url,
            window.is_focused().unwrap_or(false),
            window.is_visible().unwrap_or(false),
        )
    })
}

#[cfg(desktop)]
fn accepts(label: &str, owner: &str, url: &tauri::Url, focused: bool, visible: bool) -> bool {
    focused && visible && crate::permissions::main_local(label, owner, url)
}

#[cfg(any(target_os = "macos", windows))]
pub mod native {
    use super::Available;
    use crate::locale::menu::{Builder, STOP};
    use crate::{computer, new_window, permissions, quit, screen_key, show_main, updates};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU16, Ordering};
    use std::{fs, io};
    use tauri::menu::{
        AboutMetadata, HELP_SUBMENU_ID, Menu, MenuItem, PredefinedMenuItem as Native, Submenu,
        WINDOW_SUBMENU_ID,
    };
    use tauri::webview::PageLoadEvent;
    use tauri::{AppHandle, Emitter, Manager, WebviewUrl, Wry};

    const SIZES: [u16; 9] = [80, 90, 100, 110, 120, 130, 140, 150, 175];

    fn step(current: u16, command: &str) -> Option<u16> {
        let index = SIZES.iter().position(|n| *n == current)?;
        match command {
            "mac-larger" => SIZES.get(index + 1).copied(),
            "mac-smaller" => SIZES.get(index.checked_sub(1)?).copied(),
            "mac-reset" => Some(100),
            _ => None,
        }
    }

    fn read(dir: &Path) -> u16 {
        fs::read_to_string(dir.join("zoom-v1"))
            .ok()
            .and_then(|s| s.parse().ok())
            .filter(|n| SIZES.contains(n))
            .unwrap_or(100)
    }
    fn save(dir: &Path, zoom: u16) -> io::Result<()> {
        fs::create_dir_all(dir)?;
        let temp = dir.join("zoom-v1.new");
        fs::write(&temp, zoom.to_string())?;
        fs::rename(temp, dir.join("zoom-v1"))
    }

    type Item = MenuItem<Wry>;
    pub(super) struct Items {
        dir: Option<PathBuf>,
        zoom: AtomicU16,
        view: Submenu<Wry>,
        keys_active: AtomicU8,
        recording: AtomicBool,
        size: Item,
        larger: Item,
        smaller: Item,
        reset: Item,
        new_chat: Item,
        stop_agents: Item,
        back: Item,
        forward: Item,
        home: Item,
        settings: Item,
        updates: Item,
        keys: Item,
    }

    impl Items {
        fn reflect(&self, zoom: u16) {
            let _ = self.size.set_text(format!("{zoom}%"));
            let _ = self.larger.set_enabled(step(zoom, "mac-larger").is_some());
            let _ = self.smaller.set_enabled(step(zoom, "mac-smaller").is_some());
            let _ = self.reset.set_enabled(zoom != 100);
        }

        pub(super) fn set(&self, a: Available) {
            self.recording.store(a.recording, Ordering::Relaxed);
            // Navigation shortcuts stay with the app's own configurable commands.
            // Yield each native zoom key to an existing personal binding.
            let mut active = self.keys_active.load(Ordering::Relaxed);
            for (index, item, use_key, key) in [
                (1, &self.larger, a.larger, "CmdOrCtrl+="),
                (2, &self.smaller, a.smaller, "CmdOrCtrl+-"),
                (3, &self.reset, a.reset, "CmdOrCtrl+0"),
            ] {
                let mask = 1 << index;
                if use_key != (active & mask != 0) && item.set_accelerator(use_key.then_some(key)).is_ok() {
                    // On macOS muda 0.22 stores None for a future item, but leaves
                    // the current NSMenuItem's key in place. Reinsert just that row.
                    if !use_key && self.view.remove(item).is_ok() {
                        let _ = self.view.insert(item, index);
                    }
                    active ^= mask;
                }
            }
            self.keys_active.store(active, Ordering::Relaxed);
            for (item, enabled) in [
                (&self.new_chat, a.new_chat),
                (&self.stop_agents, a.stop_agents),
                (&self.back, a.back),
                (&self.forward, a.forward),
                (&self.home, true),
                (&self.settings, true),
                (&self.updates, true),
                (&self.keys, true),
            ] {
                let _ = item.set_enabled(enabled && a.desk);
            }
        }

        fn zoom(&self, app: &AppHandle, command: &str) {
            let Some(next) = step(self.zoom.load(Ordering::Relaxed), command) else { return };
            self.zoom.store(next, Ordering::Relaxed);
            self.reflect(next);
            for view in app.webview_windows().into_values() {
                // The compact agent dock is fixed-size, not a normal app window.
                if !crate::dock::is_dock(view.label())
                    && view.url().is_ok_and(|url| permissions::local(view.label(), &url))
                {
                    let _ = view.set_zoom(f64::from(next) / 100.);
                }
            }
            if let Some(dir) = &self.dir
                && save(dir, next).is_err()
            {
                eprintln!("Chausar could not remember this zoom level.");
            }
        }
    }

    pub fn install(builder: tauri::Builder<Wry>) -> tauri::Builder<Wry> {
        #[cfg(target_os = "macos")]
        let builder = builder.menu(build);
        builder
            .on_menu_event(|app, event| {
                let id = event.id().as_ref();
                match id {
                    "mac-quit" => quit(app),
                    "mac-stop" => computer::stop(app),
                    "mac-screen" => screen_key::desktop::ask(app),
                    "mac-open" => show_main(app),
                    "mac-window" => new_window(app, WebviewUrl::default()),
                    "mac-larger" | "mac-smaller" | "mac-reset" => app.state::<Items>().zoom(app, id),
                    #[cfg(windows)]
                    "win-fullscreen" => {
                        if let Some(current) = focused(app)
                            && let Ok(fullscreen) = current.is_fullscreen()
                        {
                            let _ = current.set_fullscreen(!fullscreen);
                        }
                    }
                    #[cfg(windows)]
                    "win-undo" | "win-redo" => {
                        if let Some(current) = focused(app) {
                            let _ = app.emit_to(current.label(), "app-menu", id);
                        }
                    }
                    "mac-home" | "mac-chat" | "mac-stop-agents" | "mac-back" | "mac-forward"
                    | "mac-settings" | "mac-updates" | "mac-keys" => {
                        if let Some(current) = focused(app) {
                            let _ = app.emit_to(current.label(), "app-menu", id);
                        }
                    }
                    #[cfg(debug_assertions)]
                    "mac-inspector" => {
                        if let Some(current) = focused(app) {
                            if current.is_devtools_open() {
                                current.close_devtools();
                            } else {
                                current.open_devtools();
                            }
                        }
                    }
                    _ => {}
                }
            })
            .on_page_load(|view, page| {
                if page.event() == PageLoadEvent::Finished
                    && !crate::dock::is_dock(view.label())
                    && permissions::local(view.label(), page.url())
                {
                    let zoom = view.state::<Items>().zoom.load(Ordering::Relaxed);
                    let _ = view.set_zoom(f64::from(zoom) / 100.);
                }
            })
    }

    fn focused(app: &AppHandle) -> Option<tauri::WebviewWindow> {
        focused_desk(app.webview_windows().into_values(), super::active)
    }

    // Focus can move while walking the window list. Never pick a desk by
    // map order, or send to a desk that lost focus during the scan.
    fn focused_desk<T>(windows: impl IntoIterator<Item = T>, active: impl Fn(&T) -> bool) -> Option<T> {
        let mut desks = windows.into_iter().filter(&active);
        let desk = desks.next()?;
        (desks.next().is_none() && active(&desk)).then_some(desk)
    }

    #[cfg(target_os = "macos")]
    pub fn recording(app: &AppHandle) -> bool {
        focused(app).is_some_and(|window| window.state::<Items>().recording.load(Ordering::Relaxed))
    }

    pub(crate) fn build(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
        let dir = app.path().app_config_dir().ok();
        let zoom = dir.as_deref().map(read).unwrap_or(100);
        let labels = Builder::default();
        let item =
            |id, label| Item::with_id(app, id, label, true, None::<&str>).map(|row| labels.bind(row, label));
        let updates = if updates::enabled(app) { "Check for updates…" } else { "App updates…" };
        let sep = || Native::separator(app);
        let items = Items {
            dir,
            zoom: AtomicU16::new(zoom),
            view: labels.bind(Submenu::new(app, "View", true)?, "View"),
            keys_active: AtomicU8::new(0),
            recording: AtomicBool::new(false),
            size: Item::with_id(app, "mac-size", "", false, None::<&str>)?,
            larger: item("mac-larger", "Zoom in")?,
            smaller: item("mac-smaller", "Zoom out")?,
            reset: item("mac-reset", "Actual size")?,
            new_chat: item("mac-chat", "New conversation")?,
            stop_agents: item("mac-stop-agents", "Stop everything agents are doing…")?,
            home: item("mac-home", "Home")?,
            back: item("mac-back", "Back")?,
            forward: item("mac-forward", "Forward")?,
            settings: item("mac-settings", "Settings…")?,
            updates: item("mac-updates", updates)?,
            keys: item("mac-keys", "Keyboard shortcuts…")?,
        };
        items.view.append_items(&[
            &items.size,
            &items.larger,
            &items.smaller,
            &items.reset,
            &sep()?,
            &item("mac-screen", "Ask about screen…")?,
            #[cfg(debug_assertions)]
            &item("mac-inspector", "Toggle developer tools")?,
            &sep()?,
            #[cfg(target_os = "macos")]
            &labels.bind(Native::fullscreen(app, None)?, "Toggle full screen"),
            #[cfg(windows)]
            &item("win-fullscreen", "Toggle full screen"),
        ])?;
        items.size.set_enabled(false)?;
        items.reflect(zoom);
        items.set(Available { larger: true, smaller: true, reset: true, ..Default::default() });
        let about = AboutMetadata {
            name: Some(app.package_info().name.clone()),
            version: Some(app.package_info().version.to_string()),
            ..Default::default()
        };
        let menu = Menu::with_items(
            app,
            &[
                &Submenu::with_items(
                    app,
                    "Chausar",
                    true,
                    &[
                        &labels.bind(Native::about(app, None, Some(about))?, "About Chausar"),
                        &items.updates,
                        &sep()?,
                        &items.settings,
                        &sep()?,
                        &items.stop_agents,
                        &item("mac-stop", STOP)?,
                        &sep()?,
                        #[cfg(target_os = "macos")]
                        &labels.bind(Native::services(app, None)?, "Services"),
                        #[cfg(target_os = "macos")]
                        &sep()?,
                        #[cfg(target_os = "macos")]
                        &labels.bind(Native::hide(app, None)?, "Hide Chausar"),
                        #[cfg(target_os = "macos")]
                        &labels.bind(Native::hide_others(app, None)?, "Hide others"),
                        #[cfg(target_os = "macos")]
                        &labels.bind(Native::show_all(app, None)?, "Show all"),
                        #[cfg(target_os = "macos")]
                        &sep()?,
                        // The local key monitor handles Command-Q separately from menu selection.
                        &item("mac-quit", "Quit Chausar")?,
                    ],
                )?,
                &labels.bind(
                    Submenu::with_items(
                        app,
                        "File",
                        true,
                        &[
                            &items.new_chat,
                            &item("mac-window", "New window")?,
                            &sep()?,
                            &labels.bind(Native::close_window(app, None)?, "Close window"),
                        ],
                    )?,
                    "File",
                ),
                &labels.bind(
                    Submenu::with_items(
                        app,
                        "Edit",
                        true,
                        &[
                            #[cfg(target_os = "macos")]
                            &labels.bind(Native::undo(app, None)?, "Undo"),
                            #[cfg(windows)]
                            &item("win-undo", "Undo"),
                            #[cfg(target_os = "macos")]
                            &labels.bind(Native::redo(app, None)?, "Redo"),
                            #[cfg(windows)]
                            &item("win-redo", "Redo"),
                            &sep()?,
                            &labels.bind(Native::cut(app, None)?, "Cut"),
                            &labels.bind(Native::copy(app, None)?, "Copy"),
                            &labels.bind(Native::paste(app, None)?, "Paste"),
                            &labels.bind(Native::select_all(app, None)?, "Select all"),
                        ],
                    )?,
                    "Edit",
                ),
                &items.view,
                &labels.bind(
                    Submenu::with_items(
                        app,
                        "Go",
                        true,
                        &[&items.back, &items.forward, &sep()?, &items.home],
                    )?,
                    "Go",
                ),
                &labels.bind(
                    Submenu::with_id_and_items(
                        app,
                        WINDOW_SUBMENU_ID,
                        "Window",
                        true,
                        &[
                            &labels.bind(Native::minimize(app, None)?, "Minimize"),
                            &labels.bind(Native::maximize(app, None)?, "Zoom"),
                            &sep()?,
                            &item("mac-open", "Show Chausar")?,
                            #[cfg(target_os = "macos")]
                            &labels.bind(Native::bring_all_to_front(app, None)?, "Bring all to front"),
                        ],
                    )?,
                    "Window",
                ),
                &labels.bind(
                    Submenu::with_id_and_items(app, HELP_SUBMENU_ID, "Help", true, &[&items.keys])?,
                    "Help",
                ),
            ],
        )?;
        let labels = labels.finish();
        app.manage(labels);
        app.manage(items);
        Ok(menu)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn only_a_visible_focused_desk_can_change_the_language() {
            let local = tauri::Url::parse(if cfg!(windows) {
                "http://tauri.localhost/index.html"
            } else {
                "tauri://localhost/index.html"
            })
            .unwrap();
            let outside = tauri::Url::parse("https://example.test/").unwrap();
            let accepts = super::super::accepts;
            for label in ["main", "main-2"] {
                assert!(accepts(label, label, &local, true, true));
                assert!(!accepts(label, label, &local, false, true));
                assert!(!accepts(label, label, &local, true, false));
                assert!(!accepts(label, label, &outside, true, true));
            }
            assert!(!accepts("main", "main-2", &local, true, true));
            assert!(!accepts("compact", "compact", &local, true, true));
            let desk = Available { desk: true, hindi: true, ..Default::default() };
            assert_eq!(desk.language(), Some(true));
            assert_eq!(Available::default().language(), None);
            assert_eq!(Available { hindi: false, ..desk }.language(), Some(false));
        }

        #[test]
        fn menu_target_follows_the_only_visible_desk_and_never_falls_back() {
            let local = tauri::Url::parse(if cfg!(windows) {
                "http://tauri.localhost/index.html"
            } else {
                "tauri://localhost/index.html"
            })
            .unwrap();
            let agent = format!("compact-{}", "a".repeat(64));
            let windows = ["main", "main-2", &agent];
            let target = |focus: &str, hidden: &str| {
                focused_desk(windows, |&label| {
                    super::super::accepts(label, label, &local, focus == label, hidden != label)
                })
            };
            assert_eq!(target("main", ""), Some("main"));
            assert_eq!(target("main-2", ""), Some("main-2"));
            assert_eq!(target("main", "main"), None);
            assert_eq!(target(&agent, ""), None);
            assert_eq!(target("", ""), None);
            // The focused second desk was closed, leaving the first behind.
            assert_eq!(focused_desk(["main"], |&label| label == "main-2"), None);
            assert_eq!(focused_desk(windows, |&label| label.starts_with("main")), None);

            let first_check = std::cell::Cell::new(true);
            assert_eq!(focused_desk(["main"], |_| first_check.replace(false)), None);
        }

        #[test]
        fn zoom_is_reversible_bounded_and_independent_of_workspaces() {
            for pair in SIZES.windows(2) {
                assert_eq!(step(pair[0], "mac-larger"), Some(pair[1]));
                assert_eq!(step(pair[1], "mac-smaller"), Some(pair[0]));
                assert_eq!(step(pair[0], "mac-reset"), Some(100));
            }
            assert_eq!(step(80, "mac-smaller"), None);
            assert_eq!(step(175, "mac-larger"), None);
            assert_eq!(step(100, "mac-stop"), None);
            assert_eq!(step(100, "mac-stop-agents"), None);
            let parsed: Available = serde_json::from_str(
                r#"{"desk":true,"new_chat":true,"stop_agents":true,"back":false,"forward":false,"larger":true,"smaller":true,"reset":true,"hindi":false}"#,
            )
            .unwrap();
            assert!(parsed.stop_agents);
            let compat: Available = serde_json::from_str(
                r#"{"desk":true,"new_chat":false,"back":false,"forward":false,"larger":true,"smaller":true,"reset":true,"hindi":false}"#,
            )
            .unwrap();
            assert!(!compat.stop_agents);
            assert!(
                serde_json::from_str::<Available>(
                    r#"{"desk":true,"new_chat":false,"back":false,"forward":false,"larger":true,"smaller":true,"reset":true,"hindi":false,"extra":true}"#,
                )
                .is_err()
            );
            let dir = std::env::temp_dir().join(format!("chausar-zoom-{}", std::process::id()));
            fs::create_dir(&dir).unwrap();
            assert_eq!(read(&dir), 100);
            save(&dir, 130).unwrap();
            assert_eq!(read(&dir), 130);
            save(&dir, u16::MAX).unwrap();
            assert_eq!(read(&dir), 100);
            fs::remove_file(dir.join("zoom-v1")).unwrap();
            fs::remove_dir(dir).unwrap();
        }
    }
}
