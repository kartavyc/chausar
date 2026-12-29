use super::{Filter, Preference, Request, Size, Totals};
use crate::computer;
use filters::{Display, State, labels};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};
use tauri::menu::{CheckMenuItem, Menu};
use tauri::{AppHandle, Emitter, Manager, Wry};
use tauri_plugin_dialog::DialogExt;

#[path = "filters.rs"]
mod filters;
#[path = "panel.rs"]
mod panel;
#[path = "sharing.rs"]
mod sharing;

#[derive(Default, Clone, Copy, Debug, PartialEq)]
struct Counts {
    running: u64,
    waiting: u64,
    approvals: u64,
    busy: bool,
    handover: bool,
    sharing: bool,
    window_request: bool,
    control_unknown: bool,
}

impl Counts {
    fn read(health: &Value, computer: &computer::State) -> Option<Self> {
        if health["database"] != "ok" {
            return None;
        }
        let jobs = health["jobs"].as_object()?;
        let count = |key| jobs.get(key).map_or(Some(0), Value::as_u64);
        Some(Self {
            running: count("running")?,
            waiting: count("queued")?.checked_add(count("waiting")?)?,
            approvals: health["pending_approvals"].as_u64()?,
            busy: computer.busy,
            handover: computer.handover,
            sharing: computer.sharing,
            window_request: computer.waiting,
            control_unknown: !computer.busy && !computer.handover && computer.label.is_some(),
        })
    }
}

/// Never leave an old count looking live if the supervisor stops answering.
#[derive(Default)]
struct Reading(Option<(Instant, Counts)>);
impl Reading {
    fn fresh(&self, now: Instant) -> Option<Counts> {
        self.0.filter(|(at, _)| now.saturating_duration_since(*at) < Duration::from_secs(15)).map(|(_, v)| v)
    }
}

struct Control {
    path: PathBuf,
    button: CheckMenuItem<Wry>,
    state: Mutex<State>,
    hindi: AtomicBool,
    capture: AtomicBool,
    reading: Mutex<Reading>,
    sharing: Mutex<sharing::Indicator>,
}

impl Control {
    fn preference(&self) -> Preference {
        self.state.lock().unwrap_or_else(|p| p.into_inner()).preference
    }
}

fn preference(path: &Path) -> Preference {
    let Ok(bytes) = fs::read(path) else { return Preference::default() };
    if bytes == b"on" {
        return Preference { enabled: true, ..Preference::default() };
    }
    serde_json::from_slice(&bytes).unwrap_or_default()
}

fn persist(path: &Path, preference: Preference) -> std::io::Result<()> {
    let tmp = path.with_extension("new");
    fs::write(&tmp, serde_json::to_vec(&preference)?)?;
    fs::rename(tmp, path)
}

fn save(path: &Path, current: &mut Preference, request: Request) -> Result<(), &'static str> {
    let next = match request {
        Request::Read => return Ok(()),
        Request::SetEnabled { enabled, expected } if expected == current.enabled => {
            Preference { enabled, ..*current }
        }
        Request::SetHaptics { haptics, expected } if expected == current.haptics => {
            Preference { haptics, ..*current }
        }
        Request::SetSize { size, expected } if expected == current.size => Preference { size, ..*current },
        Request::SetFilter { filter, expected } if expected == current.filter => {
            Preference { filter, ..*current }
        }
        _ => return Err("changed"),
    };
    if persist(path, next).is_ok() {
        *current = next;
        Ok(())
    } else {
        // Hide even if the device cannot write the off preference.
        if matches!(request, Request::SetEnabled { enabled: false, .. }) {
            current.enabled = false;
        }
        Err("save")
    }
}

pub fn install(app: &AppHandle, menu: &Menu<Wry>, home: &Path) -> tauri::Result<()> {
    let path = home.join("activity-strip-v1");
    let preference = preference(&path);
    let button =
        CheckMenuItem::with_id(app, "strip", "Show activity strip", true, preference.enabled, None::<&str>)?;
    menu.insert(&button, 8)?;
    app.manage(Control {
        path,
        button,
        state: Mutex::new(State::new(preference)),
        hindi: AtomicBool::new(false),
        capture: AtomicBool::new(false),
        reading: Mutex::default(),
        sharing: Mutex::default(),
    });
    Ok(())
}

pub fn publish(app: &AppHandle, data: Option<(&Value, &computer::State)>) {
    let c = app.state::<Control>();
    let counts = data.and_then(|(h, computer)| Counts::read(h, computer));
    if counts.is_none()
        && let Ok(mut state) = c.state.lock()
    {
        state.disconnect();
    }
    if let Ok(mut reading) = c.reading.lock() {
        reading.0 = counts.map(|counts| (Instant::now(), counts));
    }
}

pub fn sharing(app: &AppHandle, sessions: &Value) {
    let c = app.state::<Control>();
    let mut indicator = c.sharing.lock().unwrap_or_else(|p| p.into_inner());
    let was_sharing = indicator.present();
    indicator.observe(sessions, Instant::now());
    if was_sharing || indicator.present() {
        drop(indicator);
        refresh(app);
    }
}

pub fn capturing(app: &AppHandle) -> bool {
    app.state::<Control>().capture.load(Ordering::Relaxed)
}

pub fn tick(app: &AppHandle) {
    crate::picture::mac::expire(app);
    let c = app.state::<Control>();
    if c.preference().enabled || c.sharing.lock().is_ok_and(|s| s.present()) {
        refresh(app);
    }
}

fn refresh(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let c = handle.state::<Control>();
        let state = c.state.lock().unwrap_or_else(|p| p.into_inner());
        let Preference { enabled, size, .. } = state.preference;
        let now = Instant::now();
        let share = c.sharing.lock().ok().and_then(|mut s| s.current(now));
        // Sharing has its own Stop even when the activity strip is disabled.
        // No job counts or other activity appear in this mode.
        let visible = (enabled || share.is_some()) && !c.capture.load(Ordering::Relaxed);
        let reading =
            if visible && share.is_none() { c.reading.lock().ok().and_then(|r| r.fresh(now)) } else { None };
        let display = state.display(reading, now);
        drop(state);
        panel::render(&handle, visible, display, c.hindi.load(Ordering::Relaxed), size, share);
    });
}

pub fn language(app: &AppHandle, hindi: bool) {
    if let Some(c) = app.try_state::<Control>()
        && c.hindi.swap(hindi, Ordering::Relaxed) != hindi
    {
        let _ = c.button.set_text(if hindi {
            "गतिविधि पट्टी दिखाएँ"
        } else {
            "Show activity strip"
        });
    }
}

pub fn setting(app: &AppHandle, request: Request, hindi: bool) -> Result<(Preference, u64), &'static str> {
    let c = app.state::<Control>();
    let mut state = c.state.lock().map_err(|_| "save")?;
    if matches!(request, Request::Read) {
        return Ok((state.preference, state.revision));
    }
    if let Request::Report { revision, started, totals } = request {
        state.report(revision, started, totals, Instant::now())?;
        let reply = (state.preference, state.revision);
        drop(state);
        refresh(app);
        return Ok(reply);
    }
    let previous = state.preference;
    let result = save(&c.path, &mut state.preference, request);
    let preference = state.preference;
    if preference.enabled != previous.enabled || preference.filter != previous.filter {
        state.invalidate();
    }
    let revision = state.revision;
    drop(state);
    if result == Err("changed") {
        return Err("changed");
    }
    language(app, hindi);
    if matches!(request, Request::SetEnabled { .. }) {
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            let c = handle.state::<Control>();
            let _ = c.button.set_checked(c.preference().enabled);
        });
    }
    refresh(app);
    let _ = app.emit("activity-strip-changed", ());
    result.map(|_| (preference, revision))
}

pub fn toggle(app: &AppHandle) {
    let c = app.state::<Control>();
    let now = c.preference().enabled;
    set_from_mac(app, !now);
}

fn set_from_mac(app: &AppHandle, next: bool) {
    let c = app.state::<Control>();
    let hindi = c.hindi.load(Ordering::Relaxed);
    if setting(app, Request::SetEnabled { enabled: next, expected: !next }, hindi).is_err() {
        app.dialog()
            .message(if hindi {
                "गतिविधि की सेटिंग सहेजी नहीं जा सकी।"
            } else {
                "Could not save the activity strip setting. Check This device in Settings."
            })
            .buttons(crate::locale::ok(hindi))
            .show(|_| {});
    }
}

/// Called on the capture worker. Wait for the main thread to order the strip
/// out before showing the picker. A delayed callback never re-enables it.
pub fn without_strip<T>(app: &AppHandle, select: impl FnOnce() -> Result<T, ()>) -> Result<T, ()> {
    let c = app.state::<Control>();
    c.capture.store(true, Ordering::Relaxed);
    let (send, recv) = mpsc::sync_channel(1);
    let paused = app
        .run_on_main_thread(move || {
            crate::picture::mac::end();
            panel::hide();
            let _ = send.send(());
        })
        .is_ok()
        && recv.recv_timeout(Duration::from_secs(3)).is_ok();
    let result = if paused { select() } else { Err(()) };
    c.capture.store(false, Ordering::Relaxed);
    refresh(app);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn activity_is_aggregate_only_and_expires_instead_of_claiming_idle() {
        let state = computer::Monitor::default().observe(Some(json!({"active": [], "starts":0})));
        let mut h = json!({"database":"ok", "jobs":{"running":2,"waiting":3,"queued":4,"failed":10},"pending_approvals":6,"workspace":"private","title":"secret"});
        let value = Counts::read(&h, &state).unwrap();
        let now = Instant::now();
        let reading = Reading(Some((now, value)));
        let labels = |counts, hindi| labels(State::default().display(counts, now), hindi);
        assert_eq!(
            labels(reading.fresh(now), false),
            ("Chausar · Review needed".into(), "2 running · 7 waiting · 6 to review".into())
        );
        assert_eq!(reading.fresh(now + Duration::from_secs(15)), None);
        assert!(labels(None, false).1.contains("unavailable"));
        let unknown = computer::Monitor::default().observe(None);
        assert!(labels(Counts::read(&h, &unknown), false).0.contains("unknown"));
        assert_eq!(crate::tray::status::number(1000), "999+");
        assert!(labels(Some(Counts { busy: true, ..value }), false).0.contains("Computer in use"));
        h["jobs"]["queued"] = json!(-1);
        assert!(Counts::read(&h, &state).is_none());
        assert!(Counts::read(&json!({}), &state).is_none());
    }

    #[test]
    fn preferences_restore_size_with_explicit_opt_in_and_preserve_off() {
        let dir = std::env::temp_dir().join(format!(
            "activity-strip-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::UNIX_EPOCH.elapsed().unwrap().as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("activity-strip-v1");
        let default = Preference::default();
        assert_eq!(preference(&path), default);
        fs::write(&path, b"off").unwrap();
        assert_eq!(preference(&path), default);
        fs::write(&path, br#"{"enabled":true,"size":"standard"}"#).unwrap();
        assert_eq!(preference(&path), Preference { enabled: true, ..default });
        fs::write(&path, b"on").unwrap();
        assert_eq!(preference(&path), Preference { enabled: true, ..default });

        let mut current = preference(&path);
        save(&path, &mut current, Request::SetSize { size: Size::Large, expected: Size::Standard }).unwrap();
        assert_eq!(preference(&path), Preference { enabled: true, size: Size::Large, ..default });
        assert_eq!(
            save(&path, &mut current, Request::SetSize { size: Size::Compact, expected: Size::Standard }),
            Err("changed")
        );
        save(&path, &mut current, Request::SetEnabled { enabled: false, expected: true }).unwrap();
        assert_eq!(preference(&path), Preference { enabled: false, size: Size::Large, ..default });
        save(&path, &mut current, Request::SetSize { size: Size::Compact, expected: Size::Large }).unwrap();
        assert_eq!(preference(&path), Preference { enabled: false, size: Size::Compact, ..default });

        let unavailable = dir.join("missing/activity-strip-v1");
        assert_eq!(
            save(&unavailable, &mut current, Request::SetEnabled { enabled: true, expected: false }),
            Err("save")
        );
        assert!(!current.enabled);
        save(&path, &mut current, Request::SetEnabled { enabled: true, expected: false }).unwrap();
        assert_eq!(
            save(&unavailable, &mut current, Request::SetSize { size: Size::Large, expected: Size::Compact }),
            Err("save")
        );
        assert_eq!(current, Preference { enabled: true, size: Size::Compact, ..default });
        assert_eq!(
            save(&unavailable, &mut current, Request::SetEnabled { enabled: false, expected: true }),
            Err("save")
        );
        assert_eq!(current, Preference { enabled: false, size: Size::Compact, ..default });
        save(&path, &mut current, Request::SetHaptics { haptics: true, expected: false }).unwrap();
        assert_eq!(preference(&path), Preference { haptics: true, ..current });
        assert!(!current.enabled);
        assert_eq!(
            save(&path, &mut current, Request::SetHaptics { haptics: false, expected: false }),
            Err("changed")
        );
        assert!(preference(&path).haptics);
        let filter = Filter::Computer([5; 32]);
        save(&path, &mut current, Request::SetFilter { filter, expected: Filter::Local }).unwrap();
        assert_eq!(preference(&path), Preference { filter, ..current });
        assert!(!preference(&path).enabled);
        assert_eq!(
            save(&path, &mut current, Request::SetFilter { filter: Filter::All, expected: Filter::Local }),
            Err("changed")
        );
        fs::write(&path, br#"{"enabled":true,"size":"oversized"}"#).unwrap();
        assert_eq!(preference(&path), default);
        fs::remove_dir_all(dir).unwrap();
    }
}
