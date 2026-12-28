//! The menu bar item is the two-tile logo (docs/design/brand.md). Idle: still. Working: the second
//! tile steps round the square, at most twice a second, and not at all with reduced motion.
//! Needs you: three tiles and one open place. On the Mac it is a template image, so the
//! arrangement alone carries the state.

pub(crate) mod recent;
mod sessions;

use crate::engine::{Conn, Engine};
use serde_json::{Value, json};
use sessions::{Reading, Session};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::image::Image;
use tauri::menu::{MenuItem, Submenu};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, Wry};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

pub const IDLE: u8 = 0;
pub const WORKING: u8 = 1;
pub const NEEDS: u8 = 2;
pub static STATE: AtomicU8 = AtomicU8::new(IDLE);

const IDLE_PNG: &[u8] = include_bytes!("../icons/tray/idle.png");
const NEEDS_PNG: &[u8] = include_bytes!("../icons/tray/needs.png");
const STEPS: [&[u8]; 4] = [
    include_bytes!("../icons/tray/work-1.png"),
    include_bytes!("../icons/tray/work-2.png"),
    include_bytes!("../icons/tray/work-3.png"),
    include_bytes!("../icons/tray/idle.png"),
];
/// 320 ms move plus a rest: about two steps a second.
const STEP: Duration = Duration::from_millis(500);
const SESSION_ITEM: &str = "tray-session-";
const MAX_AGE: Duration = Duration::from_secs(10);

struct Snapshot {
    connection: Arc<Conn>,
    reading: Reading,
    checked: Instant,
}

impl Snapshot {
    fn current(&self, app: &AppHandle) -> bool {
        self.checked.elapsed() < MAX_AGE
            && app.state::<Arc<Engine>>().while_connected(&self.connection, || ()).is_some()
    }
}

#[derive(Default)]
struct MenuState {
    snapshot: Option<Snapshot>,
    last_checked: Option<Instant>,
    generation: u64,
    hindi: bool,
    dirty: bool,
}

struct ComputerMenu {
    list: Submenu<Wry>,
    ask: MenuItem<Wry>,
    state: Mutex<MenuState>,
}

fn text(hindi: bool, en: &'static str, hi: &'static str) -> &'static str {
    if hindi { hi } else { en }
}

pub fn install(app: &AppHandle, ask: MenuItem<Wry>) -> tauri::Result<Submenu<Wry>> {
    let list = Submenu::with_id(app, "tray-computer", "Computer use sessions unavailable", false)?;
    app.manage(ComputerMenu { list: list.clone(), ask, state: Mutex::default() });
    Ok(list)
}

impl ComputerMenu {
    fn heading(&self, state: &MenuState) {
        let title = match state.snapshot.as_ref() {
            None => text(state.hindi, "Computer use sessions unavailable", "कंप्यूटर उपयोग के सत्र उपलब्ध नहीं हैं"),
            Some(s) if s.reading.sessions.is_empty() => {
                text(state.hindi, "No active computer use sessions", "कंप्यूटर उपयोग का कोई सक्रिय सत्र नहीं है")
            }
            Some(_) => text(state.hindi, "Computer use sessions", "कंप्यूटर उपयोग के सत्र"),
        };
        let _ = self.list.set_text(title);
    }

    fn replace(&self, app: &AppHandle, next: Option<Snapshot>, checked: Instant) -> tauri::Result<()> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        // A poll already in flight cannot bring back rows after a newer check cleared them.
        if state.last_checked.is_some_and(|latest| checked < latest) {
            return Ok(());
        }
        state.last_checked = Some(checked);
        let same = match (&state.snapshot, &next) {
            (None, None) => true,
            (Some(before), Some(after)) => {
                Arc::ptr_eq(&before.connection, &after.connection) && before.reading == after.reading
            }
            _ => false,
        };
        if same && !state.dirty {
            state.snapshot = next;
            return Ok(());
        }
        state.snapshot = None;
        state.dirty = true;
        state.generation = state.generation.wrapping_add(1);
        self.list.set_enabled(false)?;
        self.heading(&state);
        for item in self.list.items()? {
            self.list.remove(&item)?;
        }
        if let Some(snapshot) = &next {
            for (index, session) in snapshot.reading.sessions.iter().enumerate() {
                let id = format!("{SESSION_ITEM}{}-{index}", state.generation);
                let item = MenuItem::with_id(app, id, session.label(state.hindi), true, None::<&str>)?;
                self.list.append(&item)?;
            }
            self.list.set_enabled(!snapshot.reading.sessions.is_empty())?;
        }
        state.snapshot = next;
        state.dirty = false;
        self.heading(&state);
        Ok(())
    }

    fn selected(&self, app: &AppHandle, id: &str) -> Option<(Arc<Conn>, u64, Session)> {
        let (generation, index) = id.strip_prefix(SESSION_ITEM)?.split_once('-')?;
        let state = self.state.lock().ok()?;
        let snapshot = state.snapshot.as_ref()?;
        if generation.parse::<u64>().ok()? != state.generation || !snapshot.current(app) {
            return None;
        }
        let session = snapshot.reading.sessions.get(index.parse::<usize>().ok()?)?.clone();
        Some((snapshot.connection.clone(), snapshot.reading.starts, session))
    }
}

pub fn language(window: &WebviewWindow, hindi: bool) {
    let source = window.clone();
    let _ = window.run_on_main_thread(move || {
        if source.is_focused().unwrap_or(false) {
            set_language(source.app_handle(), hindi);
        }
    });
}

fn set_language(app: &AppHandle, hindi: bool) {
    recent::language(app, hindi);
    let Some(menu) = app.try_state::<ComputerMenu>() else { return };
    let mut state = menu.state.lock().unwrap_or_else(|e| e.into_inner());
    if state.hindi == hindi {
        return;
    }
    state.hindi = hindi;
    let _ = menu.ask.set_text(text(hindi, "Ask about screen…", "स्क्रीन के बारे में पूछें…"));
    menu.heading(&state);
    if let (Some(snapshot), Ok(items)) = (&state.snapshot, menu.list.items()) {
        for (row, item) in snapshot.reading.sessions.iter().zip(items) {
            if let Some(item) = item.as_menuitem() {
                let _ = item.set_text(row.label(hindi));
            }
        }
    }
}

fn reading(engine: &Engine, connection: &Arc<Conn>, status: &Value) -> Option<Reading> {
    engine.while_connected(connection, || ())?;
    let reading = Reading::read(status, || engine.call("workspaces.list", json!({})))?;
    engine.while_connected(connection, || reading)
}

pub fn observe(app: &AppHandle, connection: Option<Arc<Conn>>, status: Option<&Value>, checked: Instant) {
    let next = connection.zip(status).and_then(|(connection, status)| {
        let rows = reading(&app.state::<Arc<Engine>>(), &connection, status)?;
        Some(Snapshot { connection, reading: rows, checked })
    });
    let a = app.clone();
    let _ = app.run_on_main_thread(move || {
        let next = next.filter(|s| s.current(&a));
        let _ = a.state::<ComputerMenu>().replace(&a, next, checked);
    });
}

fn expired(app: &AppHandle, menu: &ComputerMenu) -> bool {
    menu.state.lock().ok().is_some_and(|s| s.snapshot.as_ref().is_some_and(|s| !s.current(app)))
}

fn expire(app: &AppHandle) {
    if expired(app, &app.state::<ComputerMenu>()) {
        let a = app.clone();
        let _ = app.run_on_main_thread(move || {
            let menu = a.state::<ComputerMenu>();
            if expired(&a, &menu) {
                let _ = menu.replace(&a, None, Instant::now());
            }
        });
    }
}

pub fn open_session(app: &AppHandle, id: &str) -> bool {
    if !id.starts_with(SESSION_ITEM) {
        return false;
    }
    let Some((connection, starts, session)) = app.state::<ComputerMenu>().selected(app, id) else {
        return true;
    };
    let id = id.to_owned();
    let app = app.clone();
    std::thread::spawn(move || {
        let checked = Instant::now();
        let engine = app.state::<Arc<Engine>>();
        let valid = engine.while_connected(&connection, || ()).is_some()
            && engine
                .call("computer.sessions", json!({}))
                .and_then(|status| reading(&engine, &connection, &status))
                .is_some_and(|current| current.contains(starts, &session));
        let finished = Instant::now();
        let a = app.clone();
        let _ = app.run_on_main_thread(move || {
            let menu = a.state::<ComputerMenu>();
            if menu.selected(&a, &id).is_none() {
                return;
            }
            if valid
                && checked.elapsed() < MAX_AGE
                && open(&a, &connection, json!({"workspace": session.workspace}))
            {
                return;
            }
            let _ = menu.replace(&a, None, finished);
            let hindi = menu.state.lock().unwrap_or_else(|e| e.into_inner()).hindi;
            a.dialog()
                .message(text(
                    hindi,
                    "Could not open this session. Open the tray again to check current sessions.",
                    "यह सत्र नहीं खुल सका। मौजूदा सत्र देखने के लिए ट्रे फिर से खोलें।",
                ))
                .title(text(hindi, "Computer use", "कंप्यूटर उपयोग"))
                .kind(MessageDialogKind::Info)
                .show(|_| {});
        });
    });
    true
}

#[cfg(desktop)]
pub fn ask(app: &AppHandle) {
    if !crate::screen::available() {
        return;
    }
    if app.state::<Arc<Engine>>().connection().is_some_and(|conn| open(app, &conn, json!({"screen": true}))) {
        return;
    }
    let hindi = app.state::<ComputerMenu>().state.lock().unwrap_or_else(|e| e.into_inner()).hindi;
    app.dialog()
        .message(text(
            hindi,
            "Open Chausar and wait for this computer to connect. Then try again.",
            "Chausar खोलें और इस कंप्यूटर के जुड़ने का इंतज़ार करें। फिर कोशिश करें।",
        ))
        .title(text(hindi, "Ask about screen", "स्क्रीन के बारे में पूछें"))
        .kind(MessageDialogKind::Info)
        .show(|_| {});
}

fn open(app: &AppHandle, connection: &Arc<Conn>, launch: Value) -> bool {
    let n = crate::WINDOWS.fetch_add(1, Ordering::Relaxed);
    let builder = crate::window(app, &format!("main-{n}"), WebviewUrl::default())
        .initialization_script(crate::permissions::local_script(&format!(
            "window.__CHAUSAR_TRAY_WINDOW__=true;
             if(!sessionStorage.getItem('chausar.tray.started')) {{
                 sessionStorage.setItem('chausar.tray.started','1');
                 window.__CHAUSAR_TRAY__={launch};
             }}"
        )))
        .inner_size(1100.0, 760.0)
        .min_inner_size(380.0, 480.0);
    if app.state::<Arc<Engine>>().while_connected(connection, || ()).is_none() {
        return false;
    }
    builder.build().is_ok_and(|window| {
        let _ = window.set_focus();
        true
    })
}

pub fn idle_icon() -> Image<'static> {
    Image::from_bytes(IDLE_PNG).expect("tray icon")
}

fn reduced_motion() -> bool {
    if std::env::var_os("CHAUSAR_REDUCED_MOTION").is_some() {
        return true;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("defaults")
            .args(["read", "com.apple.universalaccess", "reduceMotion"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim() == "1")
            .unwrap_or(false)
    }
    #[cfg(not(target_os = "macos"))]
    false
}

pub fn run(app: AppHandle) {
    let mut shown: Option<(u8, usize)> = None;
    #[cfg(target_os = "macos")]
    let mut tick = 0;
    let mut step = 0usize;
    let mut reduced = reduced_motion();
    let mut checked = std::time::Instant::now();
    loop {
        expire(&app);
        recent::expire(&app);
        if checked.elapsed() > Duration::from_secs(10) {
            reduced = reduced_motion();
            checked = std::time::Instant::now();
        }
        #[cfg(target_os = "macos")]
        {
            // Also expire stale readings if the engine is delayed or offline.
            if tick == 0 {
                crate::activity::mac::tick(&app);
            }
            tick = (tick + 1) % 6;
        }
        let state = STATE.load(Ordering::Relaxed);
        let (bytes, key) = match state {
            NEEDS => (NEEDS_PNG, (NEEDS, 0)),
            WORKING if reduced => (STEPS[1], (WORKING, 99)), // still, and still reads as the logo
            WORKING => {
                step = (step + 1) % STEPS.len();
                (STEPS[step], (WORKING, step))
            }
            _ => (IDLE_PNG, (IDLE, 0)),
        };
        if shown != Some(key)
            && let Some(tray) = app.tray_by_id("chausar")
            && let Ok(img) = Image::from_bytes(bytes)
        {
            let _ = tray.set_icon_templated(Some(img));
            shown = Some(key);
        }
        std::thread::sleep(STEP);
    }
}
