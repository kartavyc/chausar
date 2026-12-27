use crate::computer;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};
use tauri::menu::{CheckMenuItem, Menu};
use tauri::{AppHandle, Emitter, Manager, Wry};
use tauri_plugin_dialog::DialogExt;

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

fn number(n: u64) -> String {
    if n > 999 { "999+".into() } else { n.to_string() }
}

fn labels(counts: Option<Counts>, hindi: bool) -> (String, String) {
    let t = |en, hi| if hindi { hi } else { en };
    let Some(c) = counts else {
        return ("Chausar".into(), t("Activity unavailable", "गतिविधि उपलब्ध नहीं है").into());
    };
    let title = if c.window_request {
        t("Window request", "विंडो देखने का अनुरोध")
    } else if c.sharing {
        t("Window sharing on", "विंडो साझा की जा रही है")
    } else if c.busy {
        t("Computer in use", "कंप्यूटर उपयोग में है")
    } else if c.handover {
        t("You have control", "नियंत्रण आपके पास है")
    } else if c.control_unknown {
        t("Control status unknown", "नियंत्रण की स्थिति अज्ञात है")
    } else if c.approvals > 0 {
        t("Review needed", "समीक्षा करें")
    } else {
        t("This Mac", "यह Mac")
    };
    let a = number(c.running);
    let b = number(c.waiting);
    let d = number(c.approvals);
    let summary = if hindi {
        format!("{a} जारी · {b} प्रतीक्षा में · {d} मंज़ूरी बाकी")
    } else {
        format!("{a} running · {b} waiting · {d} to review")
    };
    (format!("Chausar · {title}"), summary)
}

struct Control {
    path: PathBuf,
    button: CheckMenuItem<Wry>,
    enabled: AtomicBool,
    changing: Mutex<()>,
    hindi: AtomicBool,
    capture: AtomicBool,
    reading: Mutex<Reading>,
    sharing: Mutex<sharing::Indicator>,
}
const ON: &[u8] = b"on";

fn preference(path: &Path) -> bool {
    fs::read(path).is_ok_and(|s| s == ON)
}

fn persist(path: &Path, enabled: bool) -> std::io::Result<()> {
    let tmp = path.with_extension("new");
    fs::write(&tmp, if enabled { ON } else { b"off" })?;
    fs::rename(tmp, path)
}

pub fn install(app: &AppHandle, menu: &Menu<Wry>, home: &Path) -> tauri::Result<()> {
    let path = home.join("activity-strip-v1");
    let on = preference(&path);
    let button = CheckMenuItem::with_id(app, "strip", "Show activity for this Mac", true, on, None::<&str>)?;
    menu.insert(&button, 8)?;
    app.manage(Control {
        path,
        button,
        enabled: AtomicBool::new(on),
        changing: Mutex::new(()),
        hindi: AtomicBool::new(false),
        capture: AtomicBool::new(false),
        reading: Mutex::default(),
        sharing: Mutex::default(),
    });
    Ok(())
}

pub fn publish(app: &AppHandle, data: Option<(&Value, &computer::State)>) {
    let c = app.state::<Control>();
    if let Ok(mut reading) = c.reading.lock() {
        reading.0 =
            data.and_then(|(h, computer)| Counts::read(h, computer)).map(|counts| (Instant::now(), counts));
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
    if c.enabled.load(Ordering::Relaxed) || c.sharing.lock().is_ok_and(|s| s.present()) {
        refresh(app);
    }
}

fn refresh(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let c = handle.state::<Control>();
        let enabled = c.enabled.load(Ordering::Relaxed);
        let now = Instant::now();
        let share = c.sharing.lock().ok().and_then(|mut s| s.current(now));
        // Sharing has its own Stop even when the activity strip is disabled.
        // No job counts or other activity appear in this mode.
        let visible = (enabled || share.is_some()) && !c.capture.load(Ordering::Relaxed);
        let reading = c.reading.lock().ok().and_then(|r| r.fresh(now));
        panel::render(&handle, visible, reading, c.hindi.load(Ordering::Relaxed), share);
    });
}

pub fn language(app: &AppHandle, hindi: bool) {
    if let Some(c) = app.try_state::<Control>()
        && c.hindi.swap(hindi, Ordering::Relaxed) != hindi
    {
        let _ = c.button.set_text(if hindi {
            "इस Mac की गतिविधि दिखाएँ"
        } else {
            "Show activity for this Mac"
        });
    }
}

pub fn setting(
    app: &AppHandle,
    next: Option<bool>,
    expected: Option<bool>,
    hindi: bool,
) -> Result<bool, &'static str> {
    let c = app.state::<Control>();
    let Some(next) = next else { return Ok(c.enabled.load(Ordering::Relaxed)) };
    let _change = c.changing.try_lock().map_err(|_| "changed")?;
    let now = c.enabled.load(Ordering::Relaxed);
    if Some(now) != expected {
        return Err("changed");
    }
    let result = persist(&c.path, next);
    // Failure to write an opt-in must not expose anything. A request to
    // hide takes effect even if the preference cannot be saved.
    let visible = next && result.is_ok();
    c.enabled.store(visible, Ordering::Relaxed);
    language(app, hindi);
    let _ = c.button.set_checked(visible);
    refresh(app);
    let _ = app.emit("activity-strip-changed", ());
    result.map(|_| visible).map_err(|_| "save")
}

pub fn toggle(app: &AppHandle) {
    let c = app.state::<Control>();
    let now = c.enabled.load(Ordering::Relaxed);
    set_from_mac(app, !now);
}

fn set_from_mac(app: &AppHandle, next: bool) {
    let c = app.state::<Control>();
    let hindi = c.hindi.load(Ordering::Relaxed);
    if setting(app, Some(next), Some(!next), hindi).is_err() {
        app.dialog()
            .message(if hindi {
                "गतिविधि की सेटिंग सहेजी नहीं जा सकी।"
            } else {
                "Could not save the activity strip setting. Check This device in Settings."
            })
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
        assert_eq!(
            labels(reading.fresh(now), false),
            ("Chausar · Review needed".into(), "2 running · 7 waiting · 6 to review".into())
        );
        assert_eq!(reading.fresh(now + Duration::from_secs(15)), None);
        assert!(labels(None, false).1.contains("unavailable"));
        let unknown = computer::Monitor::default().observe(None);
        assert!(labels(Counts::read(&h, &unknown), false).0.contains("unknown"));
        assert_eq!(number(1000), "999+");
        assert!(labels(Some(Counts { busy: true, ..value }), false).0.contains("Computer in use"));
        h["jobs"]["queued"] = json!(-1);
        assert!(Counts::read(&h, &state).is_none());
        assert!(Counts::read(&json!({}), &state).is_none());
    }

    #[test]
    fn only_a_saved_explicit_choice_restores_the_strip() {
        let path = std::env::temp_dir().join(format!("activity-strip-test-{}", std::process::id()));
        assert!(!preference(&path));
        persist(&path, true).unwrap();
        assert!(preference(&path));
        persist(&path, false).unwrap();
        assert!(!preference(&path));
        fs::write(&path, b"true").unwrap();
        assert!(!preference(&path));
        fs::remove_file(path).unwrap();
    }
}
