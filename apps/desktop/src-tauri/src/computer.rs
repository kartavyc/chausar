//! Host safety controls stay available even while the main window shows
//! another server. The menu has no window titles, agent text or app names.
use super::engine::Engine;
use crate::locale::{self, text};
use serde_json::{Value, json};
use std::sync::Arc;
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

#[derive(Default)]
pub struct Monitor {
    starts: Option<u64>,
    view_starts: Option<u64>,
    question: Option<(String, u64)>,
}
pub struct State {
    pub busy: bool,
    pub handover: bool,
    pub notify: bool,
    pub sharing: bool,
    pub waiting: bool,
    pub view_notice: Option<&'static str>,
    pub label: Option<&'static str>,
}

impl Monitor {
    pub fn observe(&mut self, reading: Option<Value>) -> State {
        let Some(r) = reading else {
            return State {
                busy: false,
                handover: false,
                notify: false,
                sharing: false,
                waiting: false,
                view_notice: None,
                label: Some("Computer status unavailable"),
            };
        };
        let handover = r["active"].as_array().is_some_and(|a| a.iter().any(|w| w["state"] == "person"));
        let busy = r["active"].as_array().is_some_and(|a| a.iter().any(|w| w["state"] == "agent"));
        let count = r["starts"].as_u64().unwrap_or(0);
        let notify = self.starts.replace(count).map_or(busy, |prev| count > prev);
        let view = &r["view"];
        let live_request = view["state"] == "live_waiting";
        let live = view["state"] == "live";
        let waiting = live_request || view["state"] == "waiting";
        let sharing = live || view["state"] == "ready" || view["state"] == "viewed";
        let question = waiting.then(|| {
            (view["id"].as_str().unwrap_or_default().to_owned(), view["turn"].as_u64().unwrap_or_default())
        });
        let seen = r["view_starts"].as_u64().unwrap_or(0);
        let first_picture = self.view_starts.replace(seen).is_some_and(|prev| seen > prev);
        let view_notice = if first_picture {
            Some("A paired device received a window picture")
        } else if live_request && question != self.question {
            Some("A paired device requested a 15-second live view")
        } else if waiting && question != self.question {
            Some("A paired device requested a window picture")
        } else {
            None
        };
        self.question = question;
        let label = if live {
            Some("Live view on")
        } else if live_request {
            Some("Live view request")
        } else if waiting {
            Some("Window request")
        } else if sharing {
            Some("Window sharing on")
        } else if handover {
            Some("You have control")
        } else if busy {
            Some("Computer in use")
        } else {
            None
        };
        State { busy, handover, sharing, waiting, notify, view_notice, label }
    }
}

pub fn stop(app: &AppHandle) {
    let host = app.state::<Arc<Engine>>().inner().clone();
    let app = app.clone();
    std::thread::spawn(move || {
        let connection = host.connection();
        let success = connection
            .as_ref()
            .and_then(|conn| host.call_on(conn, "computer.stop_all", json!({}), None))
            .is_some_and(|v| v["ok"] == true);
        // A lost acknowledgement cannot justify keeping the display on either.
        #[cfg(target_os = "macos")]
        if let Some(conn) = &connection {
            crate::awake::mac::stopped(&app, conn, None);
        }
        let hindi = locale::hindi(&app);
        if success {
            super::notify::deliver(
                &app,
                text(hindi, "Computer control stopped", "कंप्यूटर नियंत्रण बंद हुआ"),
                text(
                    hindi,
                    "Allow it again in Settings separately for each workspace.",
                    "सेटिंग में हर कार्यस्थल के लिए अलग से फिर अनुमति दें।",
                ),
                "/settings/computer",
            );
        } else {
            stop_unconfirmed(&app);
        }
    });
}

pub(crate) fn stop_unconfirmed(app: &AppHandle) {
    let hindi = locale::hindi(app);
    app.dialog()
        .message(text(
            hindi,
            "Could not confirm the stop. Check Computer control in Settings on this computer.",
            "रुकने की पुष्टि नहीं हुई। इस कंप्यूटर पर सेटिंग में कंप्यूटर नियंत्रण जाँचें।",
        ))
        .title(text(hindi, "Check computer control", "कंप्यूटर नियंत्रण जाँचें"))
        .buttons(locale::ok(hindi))
        .kind(MessageDialogKind::Error)
        .show(|_| {});
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_live_request_is_distinct_from_active_sharing() {
        let mut menu = Monitor::default();
        let request = menu.observe(Some(json!({"view":{"state":"live_waiting"}})));
        assert!(request.waiting && !request.sharing);
        assert!(request.view_notice.unwrap().contains("15-second"));
        let active = menu.observe(Some(json!({"view":{"state":"live"},"view_starts":1})));
        assert!(!active.waiting && active.sharing && active.view_notice.is_some());
        assert_eq!(active.label, Some("Live view on"));
    }
    #[test]
    fn asks_once_per_picture_and_reports_a_short_view_even_after_stop() {
        let mut menu = Monitor::default();
        let pending = |turn| Some(json!({"view":{"id":"one","state":"waiting","turn":turn}}));
        let first = menu.observe(pending(1));
        assert!(first.waiting && first.view_notice.is_some());
        assert!(menu.observe(pending(1)).view_notice.is_none());
        let ready = menu.observe(Some(json!({"view":{"state":"ready"}})));
        assert!(ready.sharing && !ready.notify && ready.view_notice.is_none());
        let stopped = menu.observe(Some(json!({"view_starts":1})));
        assert!(!stopped.sharing && stopped.view_notice.is_some());
        assert!(menu.observe(Some(json!({"view_starts":1}))).view_notice.is_none());
        assert!(menu.observe(pending(2)).view_notice.is_some());
    }
    #[test]
    fn a_short_session_still_notifies_once_and_a_handover_stays_visible() {
        let mut menu = Monitor::default();
        let read = |n, ws| Some(json!({"active":ws,"starts":n}));
        assert!(!menu.observe(read(7, json!([]))).notify);
        assert!(menu.observe(read(8, json!([]))).notify);
        assert!(!menu.observe(None).notify);
        assert!(!menu.observe(read(8, json!([]))).notify);
        let busy = menu.observe(read(9, json!([{"state":"agent"}])));
        assert!(busy.notify && busy.busy);
        let user = menu.observe(read(9, json!([{"state":"person"}])));
        assert!(!user.notify && user.handover);
        assert!(!menu.observe(read(0, json!([]))).notify);
    }
}
