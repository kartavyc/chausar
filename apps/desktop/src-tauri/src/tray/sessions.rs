//! Keep only the workspace and control state needed by the native tray.
use serde_json::Value;

const LIMIT: usize = 10;

#[derive(PartialEq, Eq)]
pub(super) struct Reading {
    pub starts: u64,
    pub sessions: Vec<Session>,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Session {
    pub workspace: String,
    name: String,
    person: bool,
}

impl Reading {
    pub fn read(status: &Value, workspaces: impl FnOnce() -> Option<Value>) -> Option<Self> {
        if status["view_role"] != "host" {
            return None;
        }
        let starts = status["starts"].as_u64()?;
        let active = status["active"].as_array()?;
        let mut sessions: Vec<Session> = Vec::new();
        if !active.is_empty() {
            let spaces = workspaces()?;
            let spaces = spaces.as_array()?;
            for row in active {
                let Some(id) = row["workspace_id"].as_str().filter(|id| workspace_id(id)) else { continue };
                if sessions.iter().any(|session| session.workspace == id) {
                    continue;
                }
                let person = match row["state"].as_str() {
                    Some("person") => true,
                    Some("agent") => false,
                    _ => continue,
                };
                let Some(name) = spaces
                    .iter()
                    .find(|space| space["id"] == id && space["state"] == "active")
                    .and_then(|space| space["name"].as_str())
                else {
                    continue;
                };
                sessions.push(Session { workspace: id.into(), name: menu_name(name), person });
                if sessions.len() == LIMIT {
                    break;
                }
            }
        }
        Some(Self { starts, sessions })
    }

    pub fn contains(&self, starts: u64, session: &Session) -> bool {
        self.starts == starts && self.sessions.contains(session)
    }
}

impl Session {
    pub fn label(&self, hindi: bool) -> String {
        let state = match (self.person, hindi) {
            (true, false) => "Handed to you",
            (false, false) => "An agent is in control",
            (true, true) => "आपको सौंपा गया",
            (false, true) => "नियंत्रण एक एजेंट के पास है",
        };
        let name = match (self.name.is_empty(), hindi) {
            (true, false) => "Workspace",
            (true, true) => "कार्यस्थान",
            (false, _) => &self.name,
        };
        format!("{name} · {state}")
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
        .take(72)
        .collect();
    plain.split_whitespace().collect::<Vec<_>>().join(" ").replace('&', "&&")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
        assert_eq!(reading.sessions[0].label(false), "A && B Office · An agent is in control");
        assert_eq!(reading.sessions[1].label(true), "दुकान · आपको सौंपा गया");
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
        assert_eq!(reading.sessions[0].label(true), "Room 0 · नियंत्रण एक एजेंट के पास है");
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
