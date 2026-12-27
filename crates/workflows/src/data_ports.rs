//! Data types on execution paths. Values still come from expressions in the receiving step.

use crate::def::{DataPortType, Edge, Field, FieldKind, HumanConfig, Kind, Node, OUT, ports};
use crate::graph::Plan;
use crate::validate::{Problem, ProblemCode, Severity};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashSet;

const MESSAGE: &str = "A data connection does not fit these steps.";
const FIX: &str = "Choose a matching data type and path, or remove the line.";

// Keep these known inputs and results in step with the desktop's data-ports.ts. A tool
// without a known contract here still works with ordinary paths and explicit expressions.
fn tool(node: &Node) -> Option<&str> {
    let name = node.config.get("tool")?.as_str()?.trim();
    (node.kind.is_tool()
        && node.kind.area().is_none_or(|area| name.split_once('.').is_some_and(|(a, _)| a == area)))
    .then_some(name)
}

fn setting<'a>(node: &'a Node, name: &str) -> Option<&'a str> {
    node.config.get("input")?.get(name)?.as_str()
}

fn text(value: Option<&Value>) -> bool {
    value.and_then(Value::as_str).is_some_and(|s| crate::expr::single(s).is_none())
}

fn has_field(fields: &[Field], data: DataPortType) -> bool {
    fields.iter().any(|field| {
        use FieldKind::*;
        match field.kind {
            File => data == DataPortType::File,
            Text | LongText | Choice => data == DataPortType::Text,
            _ => false,
        }
    })
}

// The caller has already checked that the named execution path exists.
fn offers(plan: &Plan, node: &Node, port: &str, data: DataPortType) -> bool {
    use DataPortType::*;
    match (node.kind, port) {
        (Kind::Switch, p) if p != "error" => return data == Text && text(node.config.get("value")),
        (Kind::Each, "item") => {
            return data == Text
                && node.config.get("until").is_none_or(Value::is_null)
                && node
                    .config
                    .get("items")
                    .and_then(Value::as_array)
                    .is_some_and(|items| !items.is_empty() && items.iter().all(|item| text(Some(item))));
        }
        (Kind::Human, p) if p != "timeout" && p != "error" => {
            return node.config::<HumanConfig>().is_ok_and(|c| data == Text || has_field(&c.fields, data));
        }
        (_, OUT) => {}
        _ => return false,
    }
    match node.kind {
        Kind::Trigger => match node.config.get("on").and_then(Value::as_str) {
            Some("manual") => has_field(&plan.def.inputs, data),
            Some("message") => data == Text,
            _ => false,
        },
        Kind::Agent | Kind::Model => data == Text,
        Kind::Transform => data == Text && text(node.config.get("value")),
        _ => match tool(node) {
            Some("content.image_edit") => {
                data == Image && matches!(setting(node, "export"), Some("png" | "jpeg" | "webp"))
            }
            Some("files.get" | "files.write") => data == File,
            Some("files.read") => data == File || data == Text && setting(node, "encoding") == Some("text"),
            Some("documents.text") => data == Text,
            _ => false,
        },
    }
}

fn accepts(node: &Node, data: DataPortType) -> bool {
    use DataPortType::*;
    match node.kind {
        Kind::Agent | Kind::Model | Kind::Condition | Kind::Switch | Kind::Human => data == Text,
        Kind::Code | Kind::End | Kind::Transform | Kind::Workflow => true,
        _ => match tool(node) {
            Some("content.generate") => {
                data == Text || data == Image && matches!(setting(node, "kind"), Some("image" | "video"))
            }
            Some("content.image_edit") => data == Image,
            Some("files.get" | "files.read" | "documents.text") => data == File,
            Some("files.write") => data == Text,
            _ => false,
        },
    }
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum Reason {
    MissingStep,
    NoInput,
    NoOutput,
    SourceData,
    TargetData,
    Duplicate,
    CrossesLoop,
    Circle,
}

pub(crate) struct ConnectionIssue<'a> {
    edge: &'a Edge,
    node: Option<&'a str>,
    reason: Reason,
}

impl ConnectionIssue<'_> {
    pub(crate) fn problem(&self) -> Problem {
        Problem {
            node: self.node.map(str::to_owned),
            field: Some("edges.type".into()),
            severity: Severity::Error,
            code: ProblemCode::BadEdge,
            message: MESSAGE.into(),
            fix: FIX.into(),
        }
    }

    pub(crate) fn error(&self) -> chausar_kernel::Error {
        chausar_kernel::Error::invalid(MESSAGE).recovery(FIX).data(json!({
            "kind": "workflow_data_connection",
            "node": self.node,
            "from": self.edge.from,
            "to": self.edge.to,
            "port": self.edge.port(),
            "type": self.edge.data_type,
            "reason": self.reason,
        }))
    }
}

pub(crate) fn issues<'a>(plan: &'a Plan) -> Vec<ConnectionIssue<'a>> {
    if !plan.def.edges.iter().any(|edge| edge.data_type.is_some()) {
        return vec![];
    }
    let (mut seen, mut repeated) = (HashSet::new(), HashSet::new());
    for edge in &plan.def.edges {
        let key = (&edge.from, edge.port(), &edge.to);
        if !seen.insert(key) {
            repeated.insert(key);
        }
    }
    let issue = |edge: &'a Edge, reason| ConnectionIssue {
        edge,
        node: [edge.from.as_str(), edge.to.as_str()].into_iter().find(|id| plan.find(id).is_some()),
        reason,
    };
    let mut issues: Vec<_> = plan
        .def
        .edges
        .iter()
        .filter_map(|edge| {
            let data = edge.data_type?;
            let (Some(f), Some(t)) = (plan.find(&edge.from), plan.find(&edge.to)) else {
                return Some(issue(edge, Reason::MissingStep));
            };
            let (from, to) = (plan.node(f), plan.node(t));
            let port = edge.port();
            let reason = if to.kind == Kind::Trigger {
                Reason::NoInput
            } else if !(ports(from).iter().any(|p| p.id == port) || from.kind == Kind::Human && port == OUT) {
                Reason::NoOutput
            } else if !offers(plan, from, port, data) {
                Reason::SourceData
            } else if !accepts(to, data) {
                Reason::TargetData
            } else if repeated.contains(&(&edge.from, port, &edge.to)) {
                Reason::Duplicate
            } else if plan.crosses_loop(f, port, t) {
                Reason::CrossesLoop
            } else if f == t || (!plan.closes_round(f, t) && plan.before(f).contains(&t)) {
                Reason::Circle
            } else {
                return None;
            };
            Some(issue(edge, reason))
        })
        .collect();
    // A data line can make another line cross a Repeat by pulling its destination into the loop.
    if issues.is_empty() {
        let crossing = plan.def.edges.iter().find_map(|line| {
            let (from, to) = (plan.find(&line.from)?, plan.find(&line.to)?);
            plan.crosses_loop(from, line.port(), to).then(|| issue(line, Reason::CrossesLoop))
        });
        let cycle = || {
            plan.def.edges.iter().find_map(|line| {
                let (from, to) = (plan.find(&line.from)?, plan.find(&line.to)?);
                (plan.circular.contains(&from)
                    && plan.circular.contains(&to)
                    && !plan.closes_round(from, to)
                    && plan.before(from).contains(&to))
                .then(|| issue(line, Reason::Circle))
            })
        };
        if let Some(connection) = crossing.or_else(cycle) {
            issues.push(connection);
        }
    }
    issues
}
