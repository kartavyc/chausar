//! The menu bar item is the two-tile logo (docs/design/brand.md). Idle: still. Working: the second
//! tile steps round the square, at most twice a second, and not at all with reduced motion.
//! Needs you: three tiles and one open place. On the Mac it is a template image, so the
//! arrangement alone carries the state.

pub(crate) mod recent;
mod sessions;
pub mod status;
use crate::locale::text;

use crate::engine::{Conn, Engine};
use serde_json::{Value, json};
use sessions::{Action, Reading, Session};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::image::Image;
use tauri::menu::{MenuItem, Submenu};
use tauri::{AppHandle, Manager, WebviewUrl, Wry};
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
const STOP_ITEM: &str = "tray-stop-session-";
const REFRESH: &str = "tray-refresh-sessions";
pub(crate) const MAX_AGE: Duration = Duration::from_secs(10);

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
    refresh: MenuItem<Wry>,
    state: Mutex<MenuState>,
}

pub fn install(app: &AppHandle, ask: MenuItem<Wry>) -> tauri::Result<Submenu<Wry>> {
    let list = Submenu::with_id(app, "tray-computer", "Computer use sessions unavailable", true)?;
    let refresh = MenuItem::with_id(app, REFRESH, "Refresh sessions", true, None::<&str>)?;
    list.append(&refresh)?;
    ask.set_enabled(false)?;
    app.manage(ComputerMenu { list: list.clone(), ask, refresh, state: Mutex::default() });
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

    fn replace(&self, app: &AppHandle, next: Option<Snapshot>, checked: Instant) -> tauri::Result<bool> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        // A poll already in flight cannot bring back rows after a newer check cleared them.
        if state.last_checked.is_some_and(|latest| checked < latest) {
            return Ok(false);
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
            return Ok(state.snapshot.is_some());
        }
        state.snapshot = None;
        state.dirty = true;
        state.generation = state.generation.wrapping_add(1);
        self.ask.set_enabled(false)?;
        self.list.set_enabled(false)?;
        self.heading(&state);
        for item in self.list.items()? {
            self.list.remove(&item)?;
        }
        if let Some(snapshot) = &next {
            for (index, session) in snapshot.reading.sessions.iter().enumerate() {
                let id = format!("{SESSION_ITEM}{}-{index}", state.generation);
                let item = MenuItem::with_id(app, id, session.label(index, state.hindi), true, None::<&str>)?;
                self.list.append(&item)?;
                let stop = MenuItem::with_id(
                    app,
                    format!("{STOP_ITEM}{}-{index}", state.generation),
                    Session::stop_label(index, state.hindi),
                    session.revision.is_some(),
                    None::<&str>,
                )?;
                self.list.append(&stop)?;
            }
        }
        self.list.append(&self.refresh)?;
        self.list.set_enabled(true)?;
        self.ask.set_enabled(next.is_some() && crate::screen::available())?;
        state.snapshot = next;
        state.dirty = false;
        self.heading(&state);
        Ok(state.snapshot.is_some())
    }

    fn selected(&self, app: &AppHandle, id: &str) -> Option<(Arc<Conn>, u64, Session)> {
        let (generation, index) =
            id.strip_prefix(SESSION_ITEM).or_else(|| id.strip_prefix(STOP_ITEM))?.split_once('-')?;
        let state = self.state.lock().ok()?;
        let snapshot = state.snapshot.as_ref()?;
        if generation.parse::<u64>().ok()? != state.generation || !snapshot.current(app) {
            return None;
        }
        let session = snapshot.reading.sessions.get(index.parse::<usize>().ok()?)?.clone();
        Some((snapshot.connection.clone(), snapshot.reading.starts, session))
    }
}

pub fn language(app: &AppHandle, hindi: bool) {
    status::language(app, hindi);
    recent::language(app, hindi);
    let Some(menu) = app.try_state::<ComputerMenu>() else { return };
    let mut state = menu.state.lock().unwrap_or_else(|e| e.into_inner());
    if state.hindi == hindi {
        return;
    }
    state.hindi = hindi;
    let _ = menu.refresh.set_text(text(hindi, "Refresh sessions", "सत्र फिर से जाँचें"));
    menu.heading(&state);
    if let (Some(snapshot), Ok(items)) = (&state.snapshot, menu.list.items()) {
        let (pairs, _) = items.as_chunks::<2>();
        for (index, (row, pair)) in snapshot.reading.sessions.iter().zip(pairs).enumerate() {
            if let Some(item) = pair[0].as_menuitem() {
                let _ = item.set_text(row.label(index, hindi));
            }
            if let Some(item) = pair[1].as_menuitem() {
                let _ = item.set_text(Session::stop_label(index, hindi));
            }
        }
    }
}

fn snapshot(
    engine: &Engine,
    connection: Option<Arc<Conn>>,
    status: Option<&Value>,
    checked: Instant,
) -> Option<Snapshot> {
    let connection = connection?;
    engine.while_connected(&connection, || ())?;
    let reading = Reading::read(status?, || engine.call_on(&connection, "workspaces.list", json!({}), None))?;
    // Recheck after both reads. A lock or disconnect while reading wins.
    #[cfg(desktop)]
    if !crate::screen_key::unlocked() {
        return None;
    }
    engine.while_connected(&connection, || ())?;
    Some(Snapshot { connection, reading, checked })
}

// Both the supervisor and manual refresh use the same host-checked reading.
// Power checks run on their worker, outside the main thread and menu lock.
fn refresh(
    app: &AppHandle,
    connection: Option<Arc<Conn>>,
    status: Option<&Value>,
    checked: Instant,
) -> Option<Snapshot> {
    let next = snapshot(&app.state::<Arc<Engine>>(), connection, status, checked);
    #[cfg(target_os = "macos")]
    crate::awake::mac::observe(app, checked, next.as_ref().map(|s| (&s.connection, &s.reading.agents)));
    next
}

pub fn observe(app: &AppHandle, connection: Option<Arc<Conn>>, status: Option<&Value>, checked: Instant) {
    let next = refresh(app, connection, status, checked);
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
    if id == REFRESH {
        check(app, app.state::<Arc<Engine>>().connection(), Action::Refresh);
    } else if id.starts_with(SESSION_ITEM) || id.starts_with(STOP_ITEM) {
        let menu = app.state::<ComputerMenu>();
        let Some((connection, starts, session)) = menu.selected(app, id) else {
            check(app, app.state::<Arc<Engine>>().connection(), Action::Stale);
            return true;
        };
        if id.starts_with(STOP_ITEM) {
            stop_session(app, connection, starts, session);
        } else {
            check(app, Some(connection), Action::Session { id: id.into(), starts, session });
        }
    } else {
        return false;
    }
    true
}

// Re-read the host's current list and send a conditional stop only. The
// workspace revision protects the final gap between reading and writing.
fn stop_session(app: &AppHandle, connection: Arc<Conn>, starts: u64, session: Session) {
    let app = app.clone();
    std::thread::spawn(move || {
        let engine = app.state::<Arc<Engine>>();
        let checked = Instant::now();
        let stopped = session.revision.is_some_and(|revision| {
            let status = engine.call_on(&connection, "computer.sessions", json!({}), None);
            let Some(active) = snapshot(&engine, Some(connection.clone()), status.as_ref(), checked) else {
                return false;
            };
            active.current(&app)
                && active.reading.contains(starts, &session)
                && engine
                    .call_on(
                        &connection,
                        "computer.stop",
                        json!({"expected_revision":revision}),
                        Some(&session.workspace),
                    )
                    .is_some_and(|r| r["ok"] == true && r["state"] == "stopped")
        });
        #[cfg(target_os = "macos")]
        if let Some(revision) = session.revision {
            crate::awake::mac::stopped(&app, &connection, Some((&session.workspace, revision)));
        }
        if !stopped {
            crate::computer::stop_unconfirmed(&app);
        }
        let now = Instant::now();
        let status = engine.call_on(&connection, "computer.sessions", json!({}), None);
        observe(&app, Some(connection), status.as_ref(), now);
    });
}

#[cfg(desktop)]
pub fn ask(app: &AppHandle) {
    if crate::screen::available() {
        let menu = app.state::<ComputerMenu>();
        let connection = menu.state.lock().ok().and_then(|state| {
            let snapshot = state.snapshot.as_ref()?;
            snapshot.current(app).then(|| snapshot.connection.clone())
        });
        check(app, connection, Action::Ask);
    }
}

// A manual check refreshes the same menu as a poll. It never grants control,
// takes a screenshot or follows a destination from the engine.
fn check(app: &AppHandle, connection: Option<Arc<Conn>>, action: Action) {
    let app = app.clone();
    let checked = Instant::now();
    if matches!(action, Action::Refresh) {
        let _ = app.state::<ComputerMenu>().refresh.set_enabled(false);
    }
    std::thread::spawn(move || {
        let engine = app.state::<Arc<Engine>>();
        let status =
            connection.as_ref().and_then(|conn| engine.call_on(conn, "computer.sessions", json!({}), None));
        let next = refresh(&app, connection, status.as_ref(), checked);
        let a = app.clone();
        let _ = app.run_on_main_thread(move || {
            let menu = a.state::<ComputerMenu>();
            if matches!(action, Action::Refresh) {
                let _ = menu.refresh.set_enabled(true);
            }
            let next = next.filter(|s| s.current(&a));
            let destination = next.as_ref().and_then(|s| {
                let launch = action.launch(&s.reading, crate::screen::available, |id| menu.selected(&a, id).is_some())?;
                Some((s.connection.clone(), launch))
            });
            let current = menu.replace(&a, next, checked).unwrap_or(false);
            if current {
                if matches!(action, Action::Refresh) {
                    return;
                }
                if let Some((conn, launch)) = destination
                    && open(&a, &conn, launch)
                {
                    return;
                }
            }
            let hindi = menu.state.lock().unwrap_or_else(|e| e.into_inner()).hindi;
            let message = if !current {
                text(
                    hindi,
                    "Unlock this computer and check that Chausar is connected. Then refresh sessions in the tray.",
                    "इस कंप्यूटर का लॉक खोलें और जाँचें कि Chausar जुड़ा है। फिर ट्रे में सत्र फिर से जाँचें।",
                )
            } else if matches!(action, Action::Ask) {
                text(
                    hindi,
                    "Could not open a screen question. Try again from the tray.",
                    "स्क्रीन के बारे में सवाल नहीं खुल सका। ट्रे से फिर कोशिश करें।",
                )
            } else {
                text(
                    hindi,
                    "This session changed or could not be opened. Check the tray again.",
                    "यह सत्र बदल गया है या खुल नहीं सका। ट्रे फिर से जाँचें।",
                )
            };
            a.dialog()
                .message(message)
                .title(text(hindi, "Computer use", "कंप्यूटर उपयोग"))
                .buttons(crate::locale::ok(hindi))
                .kind(MessageDialogKind::Info)
                .show(|_| {});
        });
    });
}

fn open(app: &AppHandle, connection: &Arc<Conn>, launch: Value) -> bool {
    let n = crate::WINDOWS.fetch_add(1, Ordering::Relaxed);
    let builder = crate::window(app, &format!("main-{n}"), WebviewUrl::default())
        .initialization_script(crate::permissions::local_script(&format!(
            "window.__CHAUSAR_TRAY_WINDOW__=true;
             if(!new URLSearchParams(location.search).has('recover') && !sessionStorage.getItem('chausar.tray.started')) {{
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
        #[cfg(target_os = "macos")]
        crate::awake::mac::expire(&app);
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
