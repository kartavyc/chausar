//! Keep the Mac awake by owner preference. Only verified computer work can hold the display.
//! The helper is tied to this app's PID even if the app exits unexpectedly.
use tauri::WebviewWindow;

#[tauri::command]
pub async fn keep_awake(
    window: WebviewWindow,
    mode: Option<String>,
    expected: Option<String>,
) -> Result<serde_json::Value, &'static str> {
    #[cfg(target_os = "macos")]
    {
        use tauri::Manager;
        if !window.url().is_ok_and(|url| url.scheme() == "tauri" && url.host_str() == Some("localhost"))
            || (mode.is_some() && !window.is_focused().unwrap_or(false))
        {
            return Err("local");
        }
        let app = window.app_handle().clone();
        tauri::async_runtime::spawn_blocking(move || mac::change(&app, mode, expected))
            .await
            .map_err(|_| "busy")?
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (window, mode, expected);
        Err("unsupported")
    }
}

#[cfg(target_os = "macos")]
pub mod mac {
    use crate::engine::{Conn, Engine};
    use serde::Serialize;
    use std::{
        collections::BTreeMap,
        fs,
        io::Write,
        path::{Path, PathBuf},
        process::{Child, Command, Stdio},
        sync::{Arc, Mutex, Weak},
        time::{Duration, Instant},
    };
    use tauri::{AppHandle, Emitter, Manager};

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
    #[serde(rename_all = "snake_case")]
    enum Mode {
        #[default]
        Off,
        Plugged,
        Always,
    }
    impl Mode {
        fn parse(s: &str) -> Option<Self> {
            match s {
                "off" => Some(Self::Off),
                "plugged" => Some(Self::Plugged),
                "always" => Some(Self::Always),
                _ => None,
            }
        }
    }

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
    #[serde(rename_all = "snake_case")]
    enum Supply {
        #[default]
        Unknown,
        Plugged,
        Battery,
    }
    fn supply(raw: &str) -> Supply {
        match raw.lines().next().unwrap_or("").trim() {
            "Now drawing from 'AC Power'" => Supply::Plugged,
            "Now drawing from 'Battery Power'" | "Now drawing from 'UPS Power'" => Supply::Battery,
            _ => Supply::Unknown,
        }
    }

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
    struct Status {
        mode: Mode,
        supply: Supply,
        active: bool,
        display: Display,
        unsaved: bool,
    }

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
    #[serde(rename_all = "snake_case")]
    enum Display {
        #[default]
        Idle,
        Active,
        Unavailable,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Hold {
        System,
        Display,
    }

    trait Helper {
        fn now(&self) -> Instant {
            Instant::now()
        }
        fn power(&mut self) -> Supply;
        fn current(&self, connection: &Arc<Conn>) -> bool;
        fn hold(&mut self, kind: Hold) -> bool;
        fn release(&mut self, kind: Hold);
    }

    struct Mac {
        engine: Arc<Engine>,
        system: Assertion,
        display: Assertion,
    }
    impl Mac {
        fn assertion(&mut self, kind: Hold) -> &mut Assertion {
            match kind {
                Hold::System => &mut self.system,
                Hold::Display => &mut self.display,
            }
        }
    }
    impl Helper for Mac {
        fn power(&mut self) -> Supply {
            let Ok(mut child) = Command::new("/usr/bin/pmset")
                .env_clear()
                .env("LC_ALL", "C")
                .args(["-g", "batt"])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
            else {
                return Supply::Unknown;
            };
            // A missing or stalled power reader should never strand an awake request.
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(1) {
                match child.try_wait() {
                    Ok(Some(status)) if status.success() => {
                        return child
                            .wait_with_output()
                            .ok()
                            .map_or(Supply::Unknown, |out| supply(&String::from_utf8_lossy(&out.stdout)));
                    }
                    Ok(None) => std::thread::sleep(Duration::from_millis(10)),
                    _ => break,
                }
            }
            let _ = child.kill();
            let _ = child.wait();
            Supply::Unknown
        }
        fn current(&self, connection: &Arc<Conn>) -> bool {
            crate::screen_key::unlocked() && self.engine.while_connected(connection, || ()).is_some()
        }
        fn hold(&mut self, kind: Hold) -> bool {
            let flag = match kind {
                Hold::System => "-i",
                Hold::Display => "-d",
            };
            self.assertion(kind).hold(flag)
        }
        fn release(&mut self, kind: Hold) {
            self.assertion(kind).release();
        }
    }

    // Separate PID-bound assertions leave the owner's idle policy untouched on takeover.
    #[derive(Default)]
    struct Assertion(Option<Child>);
    impl Assertion {
        fn hold(&mut self, flag: &str) -> bool {
            if let Some(child) = self.0.as_mut() {
                if matches!(child.try_wait(), Ok(None)) {
                    return true;
                }
                self.release();
                return false;
            }
            let Ok(child) = Command::new("/usr/bin/caffeinate")
                .env_clear()
                .args([flag, "-w", &std::process::id().to_string()])
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .stdout(Stdio::null())
                .spawn()
            else {
                return false;
            };
            self.0 = Some(child);
            // Detect a binary that starts but rejects the arguments.
            std::thread::sleep(Duration::from_millis(40));
            self.hold(flag)
        }
        fn release(&mut self) {
            if let Some(mut child) = self.0.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
    impl Drop for Assertion {
        fn drop(&mut self) {
            self.release();
        }
    }

    // Never retain the owner's connection credentials just to keep a display on.
    struct Work {
        connection: Weak<Conn>,
        checked: Instant,
        agents: BTreeMap<String, i64>,
    }

    struct Watch<H> {
        work: Option<Work>,
        latest: Option<Instant>,
        status: Status,
        helper: H,
        pref: PathBuf,
        last: Option<Instant>,
        closed: bool,
    }

    fn save(path: &Path, mode: &str) -> std::io::Result<()> {
        let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
        let mut f = fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        let result = f.write_all(mode.as_bytes()).and_then(|_| fs::rename(&tmp, path));
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        result
    }

    impl<H: Helper> Watch<H> {
        fn open(home: &Path, helper: H) -> Self {
            let pref = home.join("keep-awake-v1");
            let mode = fs::symlink_metadata(&pref)
                .ok()
                .filter(|m| m.is_file() && m.len() <= 16)
                .and_then(|_| fs::read_to_string(&pref).ok())
                .and_then(|s| Mode::parse(&s))
                .unwrap_or_default();
            Self {
                status: Status { mode, ..Default::default() },
                helper,
                pref,
                last: None,
                closed: false,
                work: None,
                latest: None,
            }
        }
        fn set(&mut self, value: &str, expected: Option<&str>) -> Result<(), &'static str> {
            let mode = Mode::parse(value).ok_or("invalid")?;
            if self.closed || expected.and_then(Mode::parse) != Some(self.status.mode) {
                return Err("changed");
            }
            let unsaved = save(&self.pref, value).is_err();
            // Even if the preference cannot be saved, stop using battery or stop altogether.
            if unsaved && mode != Mode::Off && !(mode == Mode::Plugged && self.status.mode == Mode::Always) {
                return Err("save");
            }
            self.latest = Some(self.helper.now());
            self.status.mode = mode;
            self.status.unsaved = unsaved;
            self.refresh();
            Ok(())
        }
        fn clear_display(&mut self) {
            self.work = None;
            self.helper.release(Hold::Display);
            self.status.display = Display::Idle;
        }

        fn observe(&mut self, checked: Instant, reading: Option<(&Arc<Conn>, &BTreeMap<String, i64>)>) {
            // Order by request start, even when the newer read was empty or failed.
            if self.closed || self.latest.is_some_and(|last| checked <= last) {
                return;
            }
            self.latest = Some(checked);
            let Some((connection, agents)) = reading.filter(|(_, agents)| !agents.is_empty()) else {
                self.clear_display();
                return;
            };
            if self.status.mode == Mode::Off
                || self.helper.now().saturating_duration_since(checked) >= crate::tray::MAX_AGE
            {
                self.clear_display();
                return;
            }
            self.work =
                Some(Work { connection: Arc::downgrade(connection), checked, agents: agents.clone() });
            self.refresh();
        }

        fn stopped(&mut self, connection: &Arc<Conn>, target: Option<(&str, i64)>, now: Instant) {
            // Fence off reads begun before the stop returned, even if its reply was lost.
            // Removing one workspace must not extend another's last verified lifetime.
            if let Some(work) = &mut self.work {
                if !work.connection.ptr_eq(&Arc::downgrade(connection)) {
                    return;
                }
                if let Some((workspace, revision)) = target {
                    if work.agents.get(workspace) == Some(&revision) {
                        work.agents.remove(workspace);
                    }
                } else {
                    work.agents.clear();
                }
            }
            self.latest = Some(now);
            self.expire(now);
        }

        fn expire(&mut self, now: Instant) {
            if let Some(work) = &self.work
                && (work.agents.is_empty()
                    || now.saturating_duration_since(work.checked) >= crate::tray::MAX_AGE
                    || !work.connection.upgrade().is_some_and(|c| self.helper.current(&c)))
            {
                self.latest = Some(now);
                self.clear_display();
            }
        }

        fn refresh(&mut self) {
            self.last = Some(self.helper.now());
            let enabled = !self.closed && self.status.mode != Mode::Off;
            self.status.supply = if enabled { self.helper.power() } else { Supply::Unknown };
            let powered = match self.status.supply {
                Supply::Unknown => false,
                Supply::Plugged => true,
                Supply::Battery => self.status.mode == Mode::Always,
            };
            if !powered {
                self.clear_display();
                self.helper.release(Hold::System);
                self.status.active = false;
                return;
            }
            self.status.active = self.helper.hold(Hold::System);
            // The connection, login or lease may have changed while checking power.
            self.expire(self.helper.now());
            if !self.status.active {
                self.clear_display();
            } else if self.work.is_some() {
                self.status.display = if self.helper.hold(Hold::Display) {
                    Display::Active
                } else {
                    self.helper.release(Hold::Display);
                    Display::Unavailable
                };
            }
        }

        fn close(&mut self) {
            self.closed = true;
            self.refresh();
        }
    }

    pub struct Control(Mutex<Watch<Mac>>);
    impl Control {
        pub fn new(engine: &Arc<Engine>) -> Self {
            let mac =
                Mac { engine: engine.clone(), system: Assertion::default(), display: Assertion::default() };
            Self(Mutex::new(Watch::open(&engine.home, mac)))
        }
    }

    fn update(app: &AppHandle, change: impl FnOnce(&mut Watch<Mac>)) {
        let ctrl = app.state::<Control>();
        let watch = ctrl.0.lock().unwrap_or_else(|e| e.into_inner());
        publish(app, watch, change);
    }

    fn publish(
        app: &AppHandle,
        mut watch: std::sync::MutexGuard<'_, Watch<Mac>>,
        change: impl FnOnce(&mut Watch<Mac>),
    ) {
        let before = watch.status;
        change(&mut watch);
        let after = watch.status;
        drop(watch);
        if after != before {
            let _ = app.emit("keep-awake-changed", after);
        }
    }

    pub fn observe(app: &AppHandle, checked: Instant, reading: Option<(&Arc<Conn>, &BTreeMap<String, i64>)>) {
        update(app, |watch| watch.observe(checked, reading));
    }

    pub fn stopped(app: &AppHandle, connection: &Arc<Conn>, target: Option<(&str, i64)>) {
        update(app, |watch| watch.stopped(connection, target, Instant::now()));
    }

    // Independent of engine I/O. Do not delay tray updates while power is being read.
    pub fn expire(app: &AppHandle) {
        let ctrl = app.state::<Control>();
        let Ok(watch) = ctrl.0.try_lock() else { return };
        publish(app, watch, |watch| watch.expire(Instant::now()));
    }

    pub fn poll(app: &AppHandle) {
        update(app, |watch| {
            if watch.status.mode != Mode::Off
                && !watch.closed
                && watch.last.is_none_or(|t| t.elapsed() >= Duration::from_secs(12))
            {
                watch.refresh();
            }
        });
    }
    pub fn close(app: &AppHandle) {
        app.state::<Control>().0.lock().unwrap_or_else(|e| e.into_inner()).close();
    }
    pub(super) fn change(
        app: &AppHandle,
        mode: Option<String>,
        expected: Option<String>,
    ) -> Result<serde_json::Value, &'static str> {
        let ctrl = app.state::<Control>();
        let mut watch = ctrl.0.lock().map_err(|_| "busy")?;
        if let Some(value) = mode {
            watch.set(&value, expected.as_deref())?;
            let _ = app.emit("keep-awake-changed", watch.status);
        }
        Ok(serde_json::json!(watch.status))
    }

    #[cfg(test)]
    mod tests;
}
