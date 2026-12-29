//! Keep counts and fixed keys, never a translated snapshot from the last poll.
use crate::locale::{self, menu, text};
use std::sync::Mutex;
use tauri::menu::MenuItem;
use tauri::{AppHandle, Manager, Wry};

#[derive(Clone, Copy)]
pub enum Status {
    Message(&'static str),
    Work { control: Option<&'static str>, running: u64, waiting: u64, needs: u64 },
}

pub fn number(n: u64) -> String {
    if n > 999 { "999+".into() } else { n.to_string() }
}

pub fn counts(running: u64, waiting: u64, needs: u64, hindi: bool) -> String {
    let (a, b, d) = (number(running), number(waiting), number(needs));
    if hindi {
        format!("{a} जारी · {b} कतार में · {d} मंज़ूरी बाकी")
    } else {
        format!("{a} running · {b} waiting · {d} to review")
    }
}

impl Status {
    fn label(self, hindi: bool) -> String {
        match self {
            Self::Message(key) => menu::t(hindi, key).into(),
            Self::Work { control, running, waiting, needs } => {
                let control = control.map(|key| menu::t(hindi, key));
                if (running, waiting, needs) == (0, 0, 0) {
                    return control.unwrap_or(text(hindi, "Nothing running", "कोई काम जारी नहीं है")).into();
                }
                let summary = counts(running, waiting, needs, hindi);
                match control {
                    Some(label) => format!("{label} · {summary}"),
                    None => summary,
                }
            }
        }
    }

    pub fn publish(self, app: &AppHandle) {
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            let tray = handle.state::<Tray>();
            *tray.status.lock().unwrap() = self;
            let _ = tray.row.set_text(self.label(locale::hindi(&handle)));
        });
    }
}

struct Tray {
    row: MenuItem<Wry>,
    status: Mutex<Status>,
    labels: menu::Labels,
}

pub fn install(app: &AppHandle, row: MenuItem<Wry>, labels: menu::Labels) {
    app.manage(Tray { row, status: Mutex::new(Status::Message("Starting")), labels });
}

pub fn language(app: &AppHandle, hindi: bool) {
    let tray = app.state::<Tray>();
    tray.labels.show(hindi);
    let status = *tray.status.lock().unwrap();
    let _ = tray.row.set_text(status.label(hindi));
    if let Some(dock) = app.get_webview_window("compact") {
        let _ = dock.set_title(&crate::dock::title(hindi));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_and_disconnected_status_retranslate_without_a_new_poll() {
        let live = Status::Work { control: Some("Live view on"), running: 2, waiting: 4, needs: 5 };
        assert_eq!(live.label(true), "लाइव दृश्य चालू · 2 जारी · 4 कतार में · 5 मंज़ूरी बाकी");
        assert_eq!(live.label(false), "Live view on · 2 running · 4 waiting · 5 to review");
        assert_eq!(Status::Message("Activity unavailable").label(true), "गतिविधि उपलब्ध नहीं है");
        assert!(counts(u64::MAX, u64::MAX, u64::MAX, true).chars().count() < 50);
    }
}
