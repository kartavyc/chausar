//! What a step may reach is written in the workflow itself.
//!
//! The tool a step uses, the agent it asks, the connection it sends from and the workflow it starts
//! must be readable before it runs, by the owner and by the rules. A template there would let
//! whatever fills it, a record, a message or an agent's input, choose another one. Fixed values from
//! `settings.values` count as written: they are part of the version. Saving and checking report it,
//! and a step of an older version that has one is refused when it runs.

use crate::def::*;
use crate::expr;
use chausar_kernel::{Code, Error, Result};
use serde_json::{Map, Value};

/// Input keys that name the connection something is sent from.
pub const CONNECTION_KEYS: &[&str] = &["connection_id", "connection", "connector", "connector_id"];

/// One place where the choice is left to be filled in while it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chosen {
    /// Where, as the checker names fields: `tool`, `agent_id`, `workflow_id`, `input.from.connection_id`.
    pub field: String,
    pub what: What,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    Tool,
    Agent,
    Connection,
    Workflow,
}
impl Chosen {
    pub fn message(&self) -> String {
        let what = match self.what {
            What::Tool => "Which tool this step uses",
            What::Agent => "Which agent this step asks",
            What::Connection => "Which connection this step uses",
            What::Workflow => "Which workflow this step starts",
        };
        format!("{what} is filled in while it runs, so it cannot be known before it runs.")
    }
    pub fn fix(&self) -> &'static str {
        match self.what {
            What::Tool => {
                "Write the tool's name here. To pick between tools, add a \"Choose a path\" step with one path for each tool, and name the tool in each."
            }
            What::Agent => {
                "Choose the agent here. To pick between agents, add a \"Choose a path\" step with one path for each agent."
            }
            What::Connection => {
                "Choose the connection here. To pick between connections, add a \"Choose a path\" step with one path for each, and name the connection in each."
            }
            What::Workflow => {
                "Choose the workflow here. To pick between workflows, add a \"Choose a path\" step with one path for each."
            }
        }
    }
    /// What a run says when an older version has one.
    pub fn refusal(&self) -> Error {
        Error::new(Code::Denied, self.message()).recovery(self.fix())
    }
}

/// The text a value stands for when it is written in the workflow: plain text, or one fixed value
/// from `settings.values`. `None` when something else fills it in.
pub fn written(text: &str, values: &Map<String, Value>) -> Option<String> {
    if !expr::is_template(text) {
        return Some(text.trim().to_string());
    }
    let path = expr::plain_path(text)?;
    let mut parts = path.split('.');
    if parts.next() != Some("settings") {
        return None;
    }
    let mut at = values.get(parts.next()?)?;
    for p in parts {
        at = at.get(p)?;
    }
    at.as_str().filter(|s| !expr::is_template(s)).map(|s| s.trim().to_string())
}

/// Whether a whole value is written in the workflow: no part of it is filled in while it runs.
fn written_value(v: &Value, values: &Map<String, Value>) -> bool {
    match v {
        Value::String(s) => written(s, values).is_some(),
        Value::Array(a) => a.iter().all(|x| written_value(x, values)),
        Value::Object(o) => o.values().all(|x| written_value(x, values)),
        _ => true,
    }
}

/// The first place in this step where its tool, agent, connection or workflow is chosen while it runs.
pub fn chosen_later(n: &Node, values: &Map<String, Value>) -> Option<Chosen> {
    let at = |field: String, what| Some(Chosen { field, what });
    match n.kind {
        k if k.is_tool() => {
            let c: ToolConfig = n.config().ok()?;
            let Some(mut tool) = written(&c.tool, values) else { return at("tool".into(), What::Tool) };
            let mut input = Value::Object(c.input);
            let mut field = "input".to_string();
            if let Some(f) = connection(&input, values, &field) {
                return at(f, What::Connection);
            }
            // Behind the generic door the name is a tool's name too.
            while tool == "tools.call" {
                let Some(name) = input["name"].as_str().and_then(|s| written(s, values)) else {
                    return at(format!("{field}.name"), What::Tool);
                };
                tool = name;
                input = input["input"].take();
                field.push_str(".input");
            }
            None
        }
        Kind::Agent | Kind::Model => {
            let c: AgentConfig = n.config().ok()?;
            c.agent_id
                .filter(|a| written(a, values).is_none())
                .and_then(|_| at("agent_id".into(), What::Agent))
        }
        Kind::Workflow => {
            let c: SubworkflowConfig = n.config().ok()?;
            written(&c.workflow_id, values)
                .is_none()
                .then(|| Chosen { field: "workflow_id".into(), what: What::Workflow })
        }
        _ => None,
    }
}

/// A connection named anywhere in a tool's input that is not written in the workflow.
fn connection(v: &Value, values: &Map<String, Value>, at: &str) -> Option<String> {
    match v {
        Value::Object(o) => o.iter().find_map(|(k, x)| {
            let here = format!("{at}.{k}");
            if CONNECTION_KEYS.contains(&k.as_str()) && !written_value(x, values) {
                Some(here)
            } else {
                connection(x, values, &here)
            }
        }),
        Value::Array(a) => {
            a.iter().enumerate().find_map(|(i, x)| connection(x, values, &format!("{at}.{i}")))
        }
        _ => None,
    }
}

/// Refuse a step of a version saved before this rule. Running it is the last place to stop it.
pub fn check(n: &Node, values: &Map<String, Value>) -> Result<()> {
    chosen_later(n, values).map_or(Ok(()), |c| Err(c.refusal()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn node(kind: &str, config: Value) -> Node {
        serde_json::from_value(json!({"id": "a", "kind": kind, "config": config})).unwrap()
    }
    fn chosen(kind: &str, config: Value, values: Value) -> Option<String> {
        chosen_later(&node(kind, config), values.as_object().unwrap()).map(|c| c.field)
    }

    #[test]
    fn written_names_pass_and_filled_ones_do_not() {
        let none = json!({});
        assert_eq!(chosen("tool", json!({"tool": "inbox.send", "input": {}}), none.clone()), None);
        assert_eq!(
            chosen("tool", json!({"tool": "{{ trigger.tool }}", "input": {}}), none.clone()),
            Some("tool".into())
        );
        assert_eq!(
            chosen(
                "tool",
                json!({"tool": "tools.call", "input": {"name": "{{ nodes.a.output.x }}"}}),
                none.clone()
            ),
            Some("input.name".into())
        );
        assert_eq!(
            chosen(
                "tool",
                json!({"tool": "outreach.start", "input": {"from": {"connection_id": "{{ item.fields.mailbox }}"}}}),
                none.clone()
            ),
            Some("input.from.connection_id".into())
        );
        assert_eq!(
            chosen("agent", json!({"prompt": "x", "agent_id": "{{ trigger.agent }}"}), none.clone()),
            Some("agent_id".into())
        );
        assert_eq!(
            chosen("workflow", json!({"workflow_id": "{{ trigger.w }}"}), none.clone()),
            Some("workflow_id".into())
        );
        // Other inputs may come from data as before.
        assert_eq!(
            chosen("tool", json!({"tool": "inbox.send", "input": {"text": "{{ trigger.x }}"}}), none),
            None
        );
    }

    #[test]
    fn fixed_values_of_the_version_count_as_written() {
        let values = json!({"params": {"desk_mailbox": "conn_1", "tool": "{{ trigger.x }}"}});
        let conn = json!({"tool": "outreach.start", "input": {"from": {"connection_id": "{{ settings.params.desk_mailbox }}"}}});
        assert_eq!(chosen("tool", conn, values.clone()), None);
        // A fixed value that is itself a template is not.
        assert_eq!(
            chosen("tool", json!({"tool": "{{ settings.params.tool }}"}), values.clone()),
            Some("tool".into())
        );
        assert_eq!(
            chosen("tool", json!({"tool": "{{ settings.params.missing }}"}), values),
            Some("tool".into())
        );
    }
}
