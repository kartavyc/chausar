//! Keep only the workspace and control state needed by the native tray.
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

const LIMIT: usize = 10;

#[derive(PartialEq, Eq)]
pub(super) struct Reading {
    pub starts: u64,
    pub sessions: Vec<Session>,
    pub agents: BTreeMap<String, i64>,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Session {
    pub workspace: String,
    person: bool,
    name: Option<String>,
    pub revision: Option<i64>,
}

pub(super) enum Action {
    Refresh,
    Stale,
    Ask,
    Session { id: String, starts: u64, session: Session },
}

impl Action {
    // An old menu index must never address a replacement session.
    pub fn launch(
        &self,
        current: &Reading,
        can_pick: impl FnOnce() -> bool,
        selected: impl FnOnce(&str) -> bool,
    ) -> Option<Value> {
        match self {
            Self::Ask if can_pick() => Some(json!({"screen": true})),
            Self::Session { id, starts, session } if selected(id) && current.contains(*starts, session) => {
                Some(json!({"workspace": session.workspace}))
            }
            _ => None,
        }
    }
}

impl Reading {
    pub fn read(status: &Value, workspaces: impl FnOnce() -> Option<Value>) -> Option<Self> {
        if status["view_role"] != "host" {
            return None;
        }
        let starts = status["starts"].as_u64()?;
        let active = status["active"].as_array()?;
        let mut sessions = Vec::new();
        let mut agents = BTreeMap::new();
        if !active.is_empty() {
            let spaces = workspaces()?;
            let mut allowed: HashSet<_> = spaces
                .as_array()?
                .iter()
                .filter(|space| space["state"] == "active")
                .filter_map(|space| space["id"].as_str())
                .collect();
            // The engine gives a human handover priority across the whole host.
            let handed_over = active.iter().any(|row| row["state"] == "person");
            for row in active {
                let Some(id) = row["workspace_id"].as_str().filter(|id| workspace_id(id)) else { continue };
                let person = match row["state"].as_str() {
                    Some("person") => true,
                    Some("agent") => false,
                    _ => continue,
                };
                if !allowed.remove(id) {
                    continue;
                }
                let revision = row["revision"].as_i64().filter(|n| *n >= 0);
                // The menu cap is visual. A later workspace can still be using the display.
                if !handed_over && let Some(revision) = revision {
                    agents.insert(id.to_owned(), revision);
                }
                if sessions.len() < LIMIT {
                    let name = if status["tray_names"] == true && !person && revision.is_some() {
                        row["tray_agent"].as_str().map(menu_name).filter(|n| !n.is_empty())
                    } else {
                        None
                    };
                    sessions.push(Session { workspace: id.into(), person, revision, name });
                }
            }
        }
        Some(Self { starts, sessions, agents })
    }

    pub fn contains(&self, starts: u64, session: &Session) -> bool {
        self.starts == starts && self.sessions.contains(session)
    }
}

impl Session {
    pub fn stop_label(index: usize, hindi: bool) -> String {
        let number = index + 1;
        if hindi {
            format!("सत्र {number} रोकें")
        } else {
            format!("Stop session {number}")
        }
    }

    pub fn label(&self, index: usize, hindi: bool) -> String {
        let state = match (self.person, hindi) {
            (true, false) => "Handed to you",
            (false, false) => "An agent is in control",
            (true, true) => "आपको सौंपा गया",
            (false, true) => "नियंत्रण एक एजेंट के पास है",
        };
        // Even a verified workspace name can identify a client on a shared display.
        let title = if hindi { "सत्र" } else { "Session" };
        let identity = self.name.as_ref().map(|n| format!(" · {n}")).unwrap_or_default();
        format!("{title} {}{identity} · {state}", index + 1)
    }
}

fn workspace_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub(super) fn menu_name(name: &str) -> String {
    let plain: String = name
        .chars()
        .filter_map(|c| {
            if c.is_whitespace() {
                Some(' ')
            } else if c.is_control() || matches!(c, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{206f}') {
                None
            } else {
                Some(c)
            }
        })
        .take(73)
        .collect();
    shorten(&plain).split_whitespace().collect::<Vec<_>>().join(" ").replace('&', "&&")
}

#[cfg(target_os = "macos")]
fn shorten(name: &str) -> String {
    // AppKit uses UTF-16 ranges. Leave room for the ellipsis without bisecting
    // a Hindi vowel sign, a conjunct or a multi-code-point emoji.
    let native = objc2_foundation::NSString::from_str(name);
    if native.length() <= 72 {
        return name.into();
    }
    let end = native.rangeOfComposedCharacterSequenceAtIndex(71).location;
    format!("{}…", native.substringToIndex(end))
}

#[cfg(not(target_os = "macos"))]
fn shorten(name: &str) -> String {
    name.chars().take(72).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn long_menu_names_end_before_a_composed_character() {
        let prefix = "a".repeat(70);
        for tail in ["कि गीत", "💡 light", "e\u{301}cole"] {
            assert_eq!(menu_name(&format!("{prefix}{tail}")), format!("{prefix}…"));
        }
        assert_eq!(menu_name(&format!("{prefix}कि")), format!("{prefix}कि"));
    }

    #[test]
    fn shows_only_active_workspaces_and_control_states_with_safe_labels() {
        let reading = Reading::read(
            &json!({"view_role":"host", "starts":7, "active":[
                {"workspace_id":"one", "workspace":"Unverified", "state":"agent", "app":"Private app"},
                {"workspace_id":"two", "state":"person"},
                {"workspace_id":"old", "state":"person"},
                {"workspace_id":"idle", "state":"idle"},
                {"workspace_id":"missing", "state":"agent"},
                {"workspace_id":"../other", "state":"agent"}
            ], "view":{"title":"Private window"}}),
            || {
                Some(json!([
                    {"id":"one","state":"active","name":"A & B\u{202e}\nOffice"},
                    {"id":"two","state":"active","name":"दुकान"},
                    {"id":"old","state":"archived","name":"Old"},
                    {"id":"idle","state":"active","name":"Idle"},
                    {"id":"../other","state":"active","name":"Wrong"}
                ]))
            },
        )
        .unwrap();
        assert_eq!(reading.sessions.len(), 2);
        assert_eq!(reading.sessions[0].label(0, false), "Session 1 · An agent is in control");
        assert_eq!(reading.sessions[1].label(1, true), "सत्र 2 · आपको सौंपा गया");
    }

    #[test]
    fn agent_names_are_opt_in_and_only_shown_during_verified_control() {
        let mut status = json!({"view_role":"host","starts":1,"active":[{"workspace_id":"shop","state":"agent","revision":2,"tray_agent":"A&B\nAccounts"}]});
        let label = |s: &Value| {
            Reading::read(s, || Some(json!([{"id":"shop","state":"active"}]))).unwrap().sessions[0]
                .label(0, false)
        };
        assert!(!label(&status).contains("Accounts"));
        status["tray_names"] = json!(true);
        assert!(label(&status).contains("A&&B Accounts"));
        status["active"][0]["state"] = json!("person");
        assert!(!label(&status).contains("Accounts"));
    }

    #[test]
    fn display_requires_a_revision_and_active_workspace_even_for_a_busy_host() {
        let status = json!({"view_role":"host","starts":7,"view":{"state":"live"},"active":[
            {"workspace_id":"active","state":"agent","revision":3},
            {"workspace_id":"other","state":"agent","revision":5},
            {"workspace_id":"stopped","state":"stopped","revision":6},
            {"workspace_id":"legacy","state":"agent"},
            {"workspace_id":"invalid","state":"agent","revision":-1},
            {"workspace_id":"archived","state":"agent","revision":7},
            {"workspace_id":"missing","state":"agent","revision":8}
        ]});
        let spaces = || {
            Some(json!([
                {"id":"active","state":"active"}, {"id":"other","state":"active"},
                {"id":"stopped","state":"active"}, {"id":"legacy","state":"active"},
                {"id":"invalid","state":"active"}, {"id":"archived","state":"archived"}
            ]))
        };
        let reading = Reading::read(&status, spaces).unwrap();
        assert_eq!(reading.agents, BTreeMap::from([("active".into(), 3), ("other".into(), 5)]));
        let mut handed_over = status;
        handed_over["active"][0]["state"] = json!("person");
        assert!(Reading::read(&handed_over, spaces).unwrap().agents.is_empty());
        let idle = json!({"view_role":"host","starts":8,"jobs":{"running":5},"active":[]});
        assert!(Reading::read(&idle, || panic!("idle")).unwrap().agents.is_empty());
    }

    #[test]
    fn display_tracks_work_beyond_the_menu_limit() {
        let mut active = vec![];
        let mut spaces = vec![];
        for n in 0..=LIMIT {
            let id = format!("workspace_{n}");
            active.push(json!({"workspace_id":id,"state":"agent","revision":n}));
            spaces.push(json!({"id":id,"state":"active"}));
        }
        let reading =
            Reading::read(&json!({"view_role":"host","starts":20,"active":active}), || Some(json!(spaces)))
                .unwrap();
        assert_eq!(reading.sessions.len(), LIMIT);
        assert_eq!(reading.agents.len(), LIMIT + 1);
        assert_eq!(reading.agents["workspace_10"], 10);
    }

    #[test]
    fn caps_unique_permitted_sessions_in_engine_order() {
        let mut active = vec![
            json!({"workspace_id":"removed","state":"agent"}),
            json!({"workspace_id":"space_0","state":"agent"}),
        ];
        let mut spaces = Vec::new();
        for n in 0..13 {
            let id = format!("space_{n}");
            active.push(json!({"workspace_id":id,"state":"person"}));
            spaces.push(json!({"id":id,"state":"active","name":format!("Room {n}")}));
        }
        spaces.reverse();
        let reading =
            Reading::read(&json!({"view_role":"host","starts":15,"active":active}), || Some(json!(spaces)))
                .unwrap();
        let ids: Vec<_> = reading.sessions.iter().map(|session| session.workspace.as_str()).collect();
        assert_eq!(
            ids,
            [
                "space_0", "space_1", "space_2", "space_3", "space_4", "space_5", "space_6", "space_7",
                "space_8", "space_9"
            ]
        );
        assert_eq!(reading.sessions[0].label(0, true), "सत्र 1 · नियंत्रण एक एजेंट के पास है");
    }

    #[test]
    fn discards_rows_without_a_current_host_owner_read() {
        let mut status = json!({"starts":7,"active":[{"workspace_id":"one","state":"agent"}]});
        assert!(Reading::read(&status, || panic!("unneeded read")).is_none());
        for role in ["viewer", "unavailable"] {
            status["view_role"] = json!(role);
            assert!(Reading::read(&status, || panic!("unneeded read")).is_none());
        }
        status["view_role"] = json!("host");
        assert!(Reading::read(&status, || None).is_none());
        assert!(Reading::read(&status, || Some(json!([]))).unwrap().sessions.is_empty());
    }

    #[test]
    fn refresh_and_stale_clicks_never_launch_and_only_fixed_destinations_can_open() {
        let current = Reading::read(
            &json!({"view_role":"host","starts":2,"active":[
                {"workspace_id":"shop","state":"person","app":"private","path":"https://example.test"}
            ]}),
            || Some(json!([{"id":"shop","state":"active","name":"Private client"}])),
        )
        .unwrap();
        for action in [Action::Refresh, Action::Stale] {
            assert!(action.launch(&current, || true, |_| true).is_none());
        }
        assert!(Action::Ask.launch(&current, || false, |_| true).is_none());
        assert_eq!(Action::Ask.launch(&current, || true, |_| false), Some(json!({"screen": true})));
        let click = Action::Session {
            id: "tray-session-1-0".into(),
            starts: 2,
            session: current.sessions[0].clone(),
        };
        assert!(click.launch(&current, || true, |_| false).is_none());
        assert_eq!(
            click.launch(&current, || false, |id| id == "tray-session-1-0"),
            Some(json!({"workspace":"shop"}))
        );
        let replacement = Reading { starts: 3, ..current };
        assert!(click.launch(&replacement, || true, |_| true).is_none());
    }

    #[test]
    fn stop_is_bound_to_the_visible_revision_including_after_a_handover() {
        let read = |rev: Value| {
            Reading::read(
                &json!({"view_role":"host","starts":3,"active":[{"workspace_id":"one","state":"agent","revision":rev}]}),
                || Some(json!([{"id":"one","state":"active"}])),
            )
            .unwrap()
        };
        let initial = read(json!(7));
        let original = &initial.sessions[0];
        assert_eq!(original.revision, Some(7));
        assert!(!read(json!(9)).contains(3, original));
        for invalid in [json!(null), json!(-1), json!("7")] {
            assert_eq!(read(invalid).sessions[0].revision, None);
        }
        assert_eq!(Session::stop_label(0, false), "Stop session 1");
        assert_eq!(Session::stop_label(1, true), "सत्र 2 रोकें");
    }

    #[test]
    fn revalidation_rejects_ended_replaced_or_inaccessible_sessions() {
        let read = |starts, state, spaces| {
            Reading::read(
                &json!({"view_role":"host","starts":starts,"active":[{"workspace_id":"one","state":state}]}),
                || Some(spaces),
            )
            .unwrap()
        };
        let allowed = || json!([{"id":"one","state":"active","name":"Studio"}]);
        let before = read(3, "agent", allowed());
        let row = &before.sessions[0];
        assert!(before.contains(3, row));
        assert!(!read(4, "agent", allowed()).contains(3, row));
        assert!(!read(3, "person", allowed()).contains(3, row));
        assert!(!read(3, "stopped", allowed()).contains(3, row));
        assert!(!read(3, "agent", json!([])).contains(3, row));
        assert!(
            Reading::read(&json!({"view_role":"host","starts":3,"active":[]}), || panic!("unneeded read"))
                .unwrap()
                .sessions
                .is_empty()
        );
        assert!(Reading::read(&json!({"view_role":"host","active":[]}), || None).is_none());
    }
}
