//! Keep only the workspace and control state needed by the native tray.
use serde_json::Value;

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
        let starts = status["starts"].as_u64()?;
        let active = status["active"].as_array()?;
        let mut sessions = Vec::new();
        if !active.is_empty() {
            let spaces = workspaces()?;
            let spaces = spaces.as_array()?;
            for row in active {
                let Some(id) = row["workspace_id"].as_str().filter(|id| workspace_id(id)) else { continue };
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
            &json!({"starts":7, "active":[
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
    fn expired_or_replaced_rows_are_rejected_and_a_failed_read_is_unavailable() {
        let read = |starts, state, allowed: bool| {
            Reading::read(&json!({"starts":starts, "active":[{"workspace_id":"one","state":state}]}), || {
                allowed.then(|| json!([{"id":"one","state":"active","name":"Studio"}]))
            })
        };
        let before = read(3, "agent", true).unwrap();
        let row = &before.sessions[0];
        assert!(before.contains(3, row));
        assert!(!read(4, "agent", true).unwrap().contains(3, row));
        assert!(!read(3, "person", true).unwrap().contains(3, row));
        assert!(!read(3, "stopped", true).unwrap().contains(3, row));
        assert!(read(3, "agent", false).is_none());
        assert!(
            Reading::read(&json!({"starts": 3, "active": []}), || panic!("unneeded read"))
                .unwrap()
                .sessions
                .is_empty()
        );
        assert!(Reading::read(&json!({"active": []}), || None).is_none());
    }
}
