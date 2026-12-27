//! A device setting. Keep only the computer awake, never the display.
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
    use serde::Serialize;
    use std::{
        fs,
        io::Write,
        path::{Path, PathBuf},
        process::{Child, Command, Stdio},
        sync::Mutex,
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
        unsaved: bool,
    }

    trait Helper {
        fn power(&mut self) -> Supply;
        fn hold(&mut self) -> bool;
        fn release(&mut self);
    }

    #[derive(Default)]
    struct Mac(Option<Child>);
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
        fn hold(&mut self) -> bool {
            if let Some(child) = self.0.as_mut() {
                if matches!(child.try_wait(), Ok(None)) {
                    return true;
                }
                self.release();
                return false;
            }
            let Ok(child) = Command::new("/usr/bin/caffeinate")
                .env_clear()
                .args(["-i", "-w", &std::process::id().to_string()])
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
            self.hold()
        }
        fn release(&mut self) {
            if let Some(mut child) = self.0.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
    impl Drop for Mac {
        fn drop(&mut self) {
            self.release();
        }
    }

    struct Watch<H> {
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
            Self { status: Status { mode, ..Default::default() }, helper, pref, last: None, closed: false }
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
            self.status.mode = mode;
            self.status.unsaved = unsaved;
            self.refresh();
            Ok(())
        }
        fn refresh(&mut self) {
            self.last = Some(Instant::now());
            let enabled = !self.closed && self.status.mode != Mode::Off;
            self.status.supply = if enabled { self.helper.power() } else { Supply::Unknown };
            let hold = match self.status.supply {
                Supply::Unknown => false,
                Supply::Plugged => true,
                Supply::Battery => self.status.mode == Mode::Always,
            };
            self.status.active = if hold {
                self.helper.hold()
            } else {
                self.helper.release();
                false
            };
        }
        fn close(&mut self) {
            self.closed = true;
            self.refresh();
        }
    }

    pub struct Control(Mutex<Watch<Mac>>);
    impl Control {
        pub fn new(home: &Path) -> Self {
            Self(Mutex::new(Watch::open(home, Mac::default())))
        }
    }
    pub fn poll(app: &AppHandle) {
        let ctrl = app.state::<Control>();
        let Ok(mut watch) = ctrl.0.try_lock() else { return };
        if watch.status.mode == Mode::Off
            || watch.closed
            || watch.last.is_some_and(|t| t.elapsed() < Duration::from_secs(12))
        {
            return;
        }
        let before = watch.status;
        watch.refresh();
        if watch.status != before {
            let _ = app.emit("keep-awake-changed", watch.status);
        }
    }
    pub fn close(app: &AppHandle) {
        if let Ok(mut watch) = app.state::<Control>().0.lock() {
            watch.close();
        }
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
    mod tests {
        use super::*;
        #[derive(Default)]
        struct Fake {
            supply: Supply,
            active: bool,
            missing: bool,
        }
        impl Helper for Fake {
            fn power(&mut self) -> Supply {
                self.supply
            }
            fn hold(&mut self) -> bool {
                self.active = !self.missing;
                self.active
            }
            fn release(&mut self) {
                self.active = false;
            }
        }
        #[test]
        fn respects_battery_changes_and_releases_on_quit() {
            let home = std::env::temp_dir().join(format!("test-power-{}", std::process::id()));
            fs::create_dir(&home).unwrap();
            let mut w = Watch::open(&home, Fake::default());
            assert_eq!(w.status.mode, Mode::Off);
            w.helper.supply = supply("Now drawing from 'AC Power'\n -InternalBattery...");
            w.set("plugged", Some("off")).unwrap();
            assert!(w.helper.active);
            w.helper.supply = supply("Now drawing from 'Battery Power'");
            w.refresh();
            assert!(!w.helper.active);
            assert_eq!(w.set("always", Some("off")), Err("changed"));
            w.set("always", Some("plugged")).unwrap();
            assert!(w.helper.active);
            w.close();
            assert!(!w.helper.active);
            assert!(w.set("always", Some("always")).is_err());
            let mut again = Watch::open(&home, Fake::default());
            assert_eq!(again.status.mode, Mode::Always);
            again.set("off", Some("always")).unwrap();
            fs::remove_file(&again.pref).unwrap();
            fs::remove_dir(home).unwrap();
        }
        #[test]
        fn never_reports_an_unavailable_helper_as_active() {
            let home = std::env::temp_dir().join(format!("no-power-{}", std::process::id()));
            let mut w = Watch::open(&home, Fake::default());
            assert_eq!(w.set("always", Some("off")), Err("save"));
            w.status.mode = Mode::Always;
            w.helper.supply = Supply::Plugged;
            w.helper.missing = true;
            w.refresh();
            assert!(!w.status.active);
            w.helper.missing = false;
            w.refresh();
            assert!(w.status.active);
            w.helper.supply = supply("unavailable");
            w.refresh();
            assert!(!w.status.active);
            assert!(!w.helper.active);
            w.set("off", Some("always")).unwrap();
            assert!(w.status.unsaved);
        }
    }
}
