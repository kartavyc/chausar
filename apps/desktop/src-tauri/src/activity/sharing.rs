//! The source is the shell's own engine, even while the webview shows
//! another server. Only the opaque IDs for Stop reach the native panel.
//! This is a second stop path. Polling cannot certify continuous attendance.
use crate::engine::Engine;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Ready,
    Viewed,
    Live,
}

#[derive(Clone, PartialEq)]
pub(super) struct Sharing {
    workspace: String,
    id: String,
    kind: Kind,
}

impl Sharing {
    fn read(sessions: &Value, now: Instant) -> Option<(Instant, Self)> {
        if sessions["view_role"] != "host" {
            return None;
        }
        let view = &sessions["view"];
        let kind = match view["state"].as_str()? {
            "ready" => Kind::Ready,
            "viewed" => Kind::Viewed,
            "live" => Kind::Live,
            _ => return None,
        };
        let ms = view["remaining_ms"].as_u64()?;
        let id = view["id"].as_str()?;
        let workspace = view["workspace_id"].as_str()?;
        if ms == 0
            || ms > 60_000
            || (kind == Kind::Live && ms > 15_000)
            || id.is_empty()
            || workspace.is_empty()
        {
            return None;
        }
        Some((
            now + Duration::from_millis(ms),
            Self { id: id.to_owned(), workspace: workspace.to_owned(), kind },
        ))
    }

    pub(super) fn labels(&self, hindi: bool) -> (String, String) {
        let t = |en, hi| if hindi { hi } else { en };
        let (heading, detail) = match self.kind {
            Kind::Live => {
                (t("Live view on", "लाइव दृश्य चालू है"), t("Sharing one window", "एक विंडो साझा हो रही है"))
            }
            Kind::Ready => (
                t("Window sharing on", "विंडो साझा की जा रही है"),
                t("One picture approved", "एक तस्वीर की मंज़ूरी दी गई है"),
            ),
            Kind::Viewed => (
                t("Picture received", "तस्वीर मिल गई"),
                t("Another picture needs approval", "अगली तस्वीर के लिए मंज़ूरी चाहिए"),
            ),
        };
        (format!("Chausar · {heading}"), detail.into())
    }

    fn end(&self, call: impl FnOnce(&str, Value, &str) -> Option<Value>) -> bool {
        call("computer.view_end", json!({"id": self.id}), &self.workspace).is_some_and(|v| v["ok"] == true)
    }

    pub(super) fn stop(&self, app: &AppHandle, hindi: bool, report: bool) {
        let host = app.state::<Arc<Engine>>().inner().clone();
        let app = app.clone();
        let shown = self.clone();
        std::thread::spawn(move || {
            // Never look up the newest request to stop. A delayed click
            // belongs only to the session that was shown when clicked.
            if shown.end(|op, input, ws| host.call_in(op, input, Some(ws))) {
                let c = app.state::<super::Control>();
                let mut indicator = c.sharing.lock().unwrap_or_else(|p| p.into_inner());
                if indicator
                    .0
                    .as_ref()
                    .is_some_and(|(_, s)| s.id == shown.id && s.workspace == shown.workspace)
                {
                    indicator.0 = None;
                    drop(indicator);
                    super::refresh(&app);
                }
            } else if report {
                app.dialog()
                    .message(if hindi {
                        "साझा करना बंद होने की पुष्टि नहीं हुई। सेटिंग में कंप्यूटर नियंत्रण जाँचें।"
                    } else {
                        "Could not confirm that sharing stopped. Check Computer control in Settings."
                    })
                    .buttons(crate::locale::ok(hindi))
                    .kind(MessageDialogKind::Error)
                    .show(|_| {});
            }
        });
    }
}

#[derive(Default)]
pub(super) struct Indicator(Option<(Instant, Sharing)>);

impl Indicator {
    pub(super) fn observe(&mut self, sessions: &Value, now: Instant) {
        self.0 = Sharing::read(sessions, now);
    }

    pub(super) fn current(&mut self, now: Instant) -> Option<Sharing> {
        if self.0.as_ref().is_some_and(|(until, _)| now >= *until) {
            self.0 = None;
        }
        self.0.as_ref().map(|(_, s)| s.clone())
    }

    pub(super) fn present(&self) -> bool {
        self.0.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_is_for_the_exact_local_share_and_does_not_follow_a_new_request() {
        let now = Instant::now();
        let mut indicator = Indicator::default();
        let mut sessions = json!({"view_role":"host", "view":{
            "workspace_id":"ws_a", "id":"view_1", "state":"live_waiting",
            "remaining_ms":15000, "device_name":"private", "reviewed_window":"private"
        }});
        indicator.observe(&sessions, now);
        assert!(indicator.current(now).is_none());
        sessions["view"]["state"] = json!("live");
        indicator.observe(&sessions, now);
        let shown = indicator.current(now).unwrap();
        assert_eq!(shown.labels(false).0, "Chausar · Live view on");
        assert!(!shown.labels(true).1.contains("private"));
        assert!(indicator.current(now + Duration::from_secs(15)).is_none());
        sessions["view"]["id"] = json!("view_2");
        sessions["view"]["workspace_id"] = json!("ws_b");
        sessions["view"]["state"] = json!("ready");
        indicator.observe(&sessions, now);
        assert_eq!(indicator.current(now).unwrap().id, "view_2");
        assert!(shown.end(|op, input, ws| {
            assert_eq!(op, "computer.view_end");
            assert_eq!(input, json!({"id":"view_1"}));
            assert_eq!(ws, "ws_a");
            Some(json!({"ok":true}))
        }));
        assert!(!shown.end(|_, _, _| None));
        sessions["view_role"] = json!("viewer");
        indicator.observe(&sessions, now);
        assert!(indicator.current(now).is_none());
        sessions["view_role"] = json!("host");
        sessions["view"]["workspace_id"] = Value::Null;
        indicator.observe(&sessions, now);
        assert!(indicator.current(now).is_none());
    }
}
