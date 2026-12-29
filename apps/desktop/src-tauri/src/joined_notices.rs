//! The installed main window reads the selected host with its existing login. This bridge only
//! accepts fingerprints of authorized notices and uses fixed text for the system notification.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};
#[cfg(not(target_os = "macos"))]
use tauri::Emitter;
use tauri::{AppHandle, Manager, WebviewWindow};
use tauri_plugin_notification::NotificationExt;

const LEASE: Duration = Duration::from_secs(45);
#[cfg(not(target_os = "macos"))]
const MARKER: &str = "chausar_joined_notice";

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Takeover,
    RoutineFailed,
    AgentDone,
    AgentHelp,
    Assigned,
    NeedsYou,
    Enquiries,
    Watch,
}

impl Kind {
    fn title(self, hindi: bool) -> &'static str {
        match (self, hindi) {
            (Self::Takeover, false) => "An agent needs you to take over a tab.",
            (Self::Takeover, true) => "एक एजेंट को टैब का नियंत्रण लेने के लिए आपकी ज़रूरत है।",
            (Self::RoutineFailed, false) => "A routine could not finish",
            (Self::RoutineFailed, true) => "नियमित काम पूरा नहीं हुआ",
            (Self::AgentDone, false) => "Work finished",
            (Self::AgentDone, true) => "काम पूरा हुआ",
            (Self::AgentHelp, false) => "Work needs your help",
            (Self::AgentHelp, true) => "काम में आपकी मदद चाहिए",
            (Self::Assigned, false) => "Work assigned to you",
            (Self::Assigned, true) => "आपको काम सौंपा गया है",
            (Self::NeedsYou, false) => "This needs you",
            (Self::NeedsYou, true) => "यह आपकी हाँ का इंतज़ार कर रहा है",
            (Self::Enquiries, false) => "Enquiry update",
            (Self::Enquiries, true) => "पूछताछ की जानकारी",
            (Self::Watch, false) => "Something you watch changed",
            (Self::Watch, true) => "जिस पर आप नज़र रख रहे हैं उसमें बदलाव हुआ",
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    id: String,
    things: Vec<String>,
    kind: Kind,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    origin: String,
    workspace: String,
    scope: String,
    quiet: bool,
    hindi: bool,
    entries: Vec<Entry>,
}

fn fingerprint(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

impl Snapshot {
    fn valid(&self) -> bool {
        fingerprint(&self.origin)
            && fingerprint(&self.workspace)
            && fingerprint(&self.scope)
            && self.entries.len() <= 64
            && self.entries.iter().all(|entry| {
                fingerprint(&entry.id)
                    && (1..=100).contains(&entry.things.len())
                    && entry.things.iter().all(|thing| fingerprint(thing))
            })
    }
}

#[derive(Serialize)]
pub struct Click {
    scope: String,
    id: String,
}

struct Session {
    number: u32,
    scope: Option<String>,
    checked: Option<Instant>,
    shown: HashMap<i32, String>,
    pending: Option<(Instant, Click)>,
}

impl Session {
    fn clear(&mut self) -> Vec<i32> {
        self.checked = None;
        self.pending = None;
        self.shown.drain().map(|(id, _)| id).collect()
    }

    fn live(&self, now: Instant) -> bool {
        self.checked.is_some_and(|checked| now.duration_since(checked) < LEASE)
    }
}

#[derive(Default)]
struct Book {
    next_session: u32,
    next_notice: i32,
    active: Option<Session>,
    // A reload replaces the webview session, but this process still remembers what it told.
    seen: HashMap<String, HashSet<String>>,
}

#[derive(Default)]
struct Changes {
    withdraw: Vec<i32>,
    deliver: Vec<(i32, Kind, bool)>,
}

impl Book {
    fn begin(&mut self) -> Result<(u32, Vec<i32>), &'static str> {
        let gone = self.end(None);
        self.next_session = self.next_session.checked_add(1).ok_or("session")?;
        self.active = Some(Session {
            number: self.next_session,
            scope: None,
            checked: None,
            shown: HashMap::new(),
            pending: None,
        });
        Ok((self.next_session, gone))
    }

    fn end(&mut self, number: Option<u32>) -> Vec<i32> {
        if self.active.as_ref().is_some_and(|s| number.is_none_or(|n| s.number == n)) {
            return self.active.take().map(|mut s| s.clear()).unwrap_or_default();
        }
        Vec::new()
    }

    fn update(
        &mut self,
        number: u32,
        snapshot: Option<Snapshot>,
        now: Instant,
        enabled: bool,
        allows: bool,
    ) -> Result<Changes, &'static str> {
        let Some(active) = self.active.as_mut().filter(|s| s.number == number) else {
            return Err("session");
        };
        let Some(snapshot) = snapshot else {
            return Ok(Changes { withdraw: active.clear(), ..Changes::default() });
        };
        if !snapshot.valid() || active.scope.as_ref().is_some_and(|scope| scope != &snapshot.scope) {
            return Err("scope");
        }
        let mut changes = Changes::default();
        if enabled {
            active.checked = Some(now);
            let current: HashSet<_> = snapshot.entries.iter().map(|entry| &entry.id).collect();
            active.shown.retain(|id, entry| {
                let keep = current.contains(entry);
                if !keep {
                    changes.withdraw.push(*id);
                }
                keep
            });
            if active.pending.as_ref().is_some_and(|(_, click)| !current.contains(&click.id)) {
                active.pending = None;
            }
        } else {
            changes.withdraw = active.clear();
        }
        active.scope = Some(snapshot.scope.clone());
        let first = !self.seen.contains_key(&snapshot.scope);
        let seen = self.seen.entry(snapshot.scope).or_default();
        for entry in snapshot.entries {
            if first || !enabled {
                seen.extend(entry.things);
            } else if allows && !snapshot.quiet && entry.things.iter().any(|thing| !seen.contains(thing)) {
                self.next_notice = self.next_notice.checked_add(1).ok_or("notice")?;
                seen.extend(entry.things);
                active.shown.insert(self.next_notice, entry.id);
                changes.deliver.push((self.next_notice, entry.kind, snapshot.hindi));
            }
        }
        Ok(changes)
    }

    #[cfg(any(not(target_os = "macos"), test))]
    fn click(&mut self, notification: i32, now: Instant) -> Option<()> {
        let active = self.active.as_mut().filter(|s| s.live(now))?;
        let click = Click { scope: active.scope.clone()?, id: active.shown.remove(&notification)? };
        active.pending = Some((now, click));
        Some(())
    }

    fn take(&mut self, number: u32, now: Instant) -> Option<Click> {
        let active = self.active.as_mut().filter(|s| s.number == number && s.live(now))?;
        let (at, click) = active.pending.take()?;
        (now.duration_since(at) < LEASE).then_some(click)
    }
}

#[derive(Default)]
pub struct Notices(Mutex<Book>);

fn main_window(window: &WebviewWindow) -> Result<(), &'static str> {
    if window.label() == "main" && window.url().is_ok_and(|url| crate::permissions::local("main", &url)) {
        Ok(())
    } else {
        Err("local")
    }
}

fn withdraw(app: &AppHandle, ids: Vec<i32>) {
    if !ids.is_empty() {
        let app = app.clone();
        drop(tauri::async_runtime::spawn_blocking(move || {
            let _ = app.notification().remove_active(ids);
        }));
    }
}

pub fn clear(app: &AppHandle) {
    if let Ok(mut book) = app.state::<Notices>().0.lock() {
        withdraw(app, book.end(None));
    }
}

pub fn disabled(app: &AppHandle) {
    if let Ok(mut book) = app.state::<Notices>().0.lock()
        && let Some(active) = &mut book.active
    {
        withdraw(app, active.clear());
    }
}

#[tauri::command]
pub fn begin_joined_notices(window: WebviewWindow) -> Result<u32, &'static str> {
    main_window(&window)?;
    let (number, old) = window.state::<Notices>().0.lock().map_err(|_| "session")?.begin()?;
    withdraw(window.app_handle(), old);
    Ok(number)
}

#[tauri::command]
pub fn end_joined_notices(window: WebviewWindow, number: u32) -> Result<(), &'static str> {
    main_window(&window)?;
    let old = window.state::<Notices>().0.lock().map_err(|_| "session")?.end(Some(number));
    withdraw(window.app_handle(), old);
    Ok(())
}

#[tauri::command]
pub fn update_joined_notices(
    window: WebviewWindow,
    number: u32,
    snapshot: Option<Snapshot>,
) -> Result<(), &'static str> {
    main_window(&window)?;
    let app = window.app_handle();
    let preferences = crate::notify::current(app);
    let state = window.state::<Notices>();
    let mut book = state.0.lock().map_err(|_| "session")?;
    #[cfg(target_os = "macos")]
    let route = snapshot.as_ref().map(|s| {
        (
            s.origin.clone(),
            s.workspace.clone(),
            s.scope.clone(),
            s.entries.iter().map(|e| e.id.clone()).collect::<HashSet<_>>(),
        )
    });
    let changes = book.update(
        number,
        snapshot,
        Instant::now(),
        preferences.enabled,
        preferences.allows(crate::notify::now()),
    )?;
    #[cfg(target_os = "macos")]
    if let Some((origin, workspace, scope, current)) = &route {
        crate::notify::mac::retire(app, |target| {
            matches!(target, crate::notify::Click::Joined { origin: o, workspace: w, scope: s, id }
                if o == origin && w == workspace && s == scope && !current.contains(id))
        });
    }
    withdraw(app, changes.withdraw);
    for (id, kind, hindi) in changes.deliver {
        let body = if hindi {
            "अपडेट देखने के लिए Chausar खोलें।"
        } else {
            "Open Chausar to see the update."
        };
        let title = kind.title(hindi);
        #[cfg(not(target_os = "macos"))]
        let (title, body) = preferences.text(title, body);
        #[cfg(target_os = "macos")]
        if let Some((origin, workspace, scope, _)) = &route
            && let Some(key) = book.active.as_ref().and_then(|s| s.shown.get(&id))
        {
            crate::notify::mac::show(
                app,
                title,
                body,
                Some(crate::notify::Click::Joined {
                    origin: origin.clone(),
                    workspace: workspace.clone(),
                    scope: scope.clone(),
                    id: key.clone(),
                }),
                matches!(kind, Kind::AgentDone),
            );
        }
        #[cfg(not(target_os = "macos"))]
        {
            let builder = app.notification().builder().id(id).extra(MARKER, true).title(title).body(body);
            let builder = if preferences.sound_for(matches!(kind, Kind::AgentDone), crate::notify::now()) {
                builder.sound("default")
            } else {
                builder
            };
            let _ = builder.show();
        }
    }
    Ok(())
}

#[tauri::command]
pub fn take_joined_notice(window: WebviewWindow, number: u32) -> Option<Click> {
    main_window(&window).ok()?;
    if !crate::notify::current(window.app_handle()).enabled {
        return None;
    }
    window.state::<Notices>().0.lock().ok()?.take(number, Instant::now())
}

#[cfg(not(target_os = "macos"))]
pub fn listen(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.notification().on_action(move |action| {
        let Some(notification) = action.notification().filter(|n| {
            action.action_id() == "tap"
                && n.extra().get(MARKER).and_then(serde_json::Value::as_bool) == Some(true)
        }) else {
            return;
        };
        let app = handle.clone();
        let id = notification.id();
        let _ = handle.run_on_main_thread(move || {
            if !crate::notify::current(&app).enabled {
                return;
            }
            let accepted =
                app.state::<Notices>().0.lock().ok().and_then(|mut book| book.click(id, Instant::now()));
            if accepted.is_some() {
                crate::show_main(&app);
                let _ = app.emit_to("main", "joined-notice-clicked", ());
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(scope: char, things: &[char]) -> Option<Snapshot> {
        Some(Snapshot {
            origin: "a".repeat(64),
            workspace: "b".repeat(64),
            scope: scope.to_string().repeat(64),
            quiet: false,
            hindi: false,
            entries: things
                .iter()
                .map(|t| Entry {
                    id: t.to_string().repeat(64),
                    things: vec![t.to_string().repeat(64)],
                    kind: Kind::AgentDone,
                })
                .collect(),
        })
    }

    #[test]
    fn new_revisions_are_told_once_per_scope_even_across_reload() {
        let mut book = Book::default();
        let now = Instant::now();
        let (first, _) = book.begin().unwrap();
        assert!(book.update(first, snapshot('a', &['1']), now, true, true).unwrap().deliver.is_empty());
        let new = book.update(first, snapshot('a', &['1', '2']), now, true, true).unwrap().deliver;
        assert_eq!(new.len(), 1);
        let (reload, withdrawn) = book.begin().unwrap();
        assert_eq!(withdrawn, vec![new[0].0]);
        assert!(book.end(Some(first)).is_empty());
        assert!(book.update(first, snapshot('a', &['3']), now, true, true).is_err());
        assert!(book.update(reload, snapshot('b', &['1']), now, true, true).unwrap().deliver.is_empty());
        assert!(book.update(reload, snapshot('a', &['3']), now, true, true).is_err());
        assert_eq!(
            book.update(reload, snapshot('b', &['1', '2']), now, true, true).unwrap().deliver.len(),
            1
        );
        let (back, _) = book.begin().unwrap();
        assert!(book.update(back, snapshot('a', &['1', '2']), now, true, true).unwrap().deliver.is_empty());
    }

    #[test]
    fn quiet_or_muted_waits_but_disabled_does_not_backfill() {
        let mut book = Book::default();
        let now = Instant::now();
        let (session, _) = book.begin().unwrap();
        book.update(session, snapshot('a', &[]), now, true, true).unwrap();
        let mut quiet = snapshot('a', &['1']).unwrap();
        quiet.quiet = true;
        assert!(book.update(session, Some(quiet), now, true, true).unwrap().deliver.is_empty());
        assert!(book.update(session, snapshot('a', &['1']), now, true, false).unwrap().deliver.is_empty());
        assert_eq!(book.update(session, snapshot('a', &['1']), now, true, true).unwrap().deliver.len(), 1);
        let disabled = book.update(session, snapshot('a', &['1', '2']), now, false, false).unwrap();
        assert_eq!(disabled.withdraw.len(), 1);
        assert!(disabled.deliver.is_empty());
        assert!(
            book.update(session, snapshot('a', &['1', '2']), now, true, true).unwrap().deliver.is_empty()
        );
    }

    #[test]
    fn only_a_fresh_live_click_can_be_taken_once() {
        let mut book = Book::default();
        let now = Instant::now();
        let (session, _) = book.begin().unwrap();
        book.update(session, snapshot('a', &[]), now, true, true).unwrap();
        let deliver = book.update(session, snapshot('a', &['1', '2', '3']), now, true, true).unwrap().deliver;
        assert_eq!(deliver.len(), 3);
        assert!(book.click(deliver[0].0, now).is_some());
        assert!(book.take(session + 1, now).is_none());
        assert_eq!(book.take(session, now).unwrap().id, "1".repeat(64));
        assert!(book.take(session, now).is_none());
        assert!(book.click(deliver[0].0, now).is_none());
        assert!(book.click(deliver[1].0, now).is_some());
        assert!(book.click(deliver[2].0, now + LEASE).is_none());
        let revoked = book.update(session, None, now, true, true).unwrap();
        assert_eq!(revoked.withdraw, vec![deliver[2].0]);
        assert!(book.take(session, now).is_none());
        assert!(book.click(deliver[2].0, now).is_none());
    }

    #[test]
    fn bridge_payload_rejects_freeform_text_and_routes() {
        let good = serde_json::json!({
            "origin": "a".repeat(64), "workspace": "b".repeat(64),
            "scope": "1".repeat(64), "quiet": false, "hindi": true,
            "entries": [{"id": "2".repeat(64), "things": ["3".repeat(64)], "kind": "agent_done"}]
        });
        let mut bad = good.clone();
        bad["entries"][0]["path"] = serde_json::json!("/chat/private");
        assert!(serde_json::from_value::<Snapshot>(bad).is_err());
        let mut bad = good.clone();
        bad["scope"] = serde_json::json!("https://host.invalid");
        assert!(!serde_json::from_value::<Snapshot>(bad).unwrap().valid());
        assert!(serde_json::from_value::<Snapshot>(good).unwrap().valid());
    }
}
