//! Data types on execution paths. Values still come from expressions in the receiving step.

use crate::def::{DataPortType, Kind, Node, OUT, ports};
use crate::graph::Plan;
use crate::validate::{Problem, ProblemCode, Severity};
use std::collections::HashSet;

pub(crate) const MESSAGE: &str = "A data connection does not fit these steps.";
pub(crate) const FIX: &str = "Choose a matching data type and path, or remove the line.";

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

fn offers(node: &Node, port: &str, data: DataPortType) -> bool {
    use DataPortType::*;
    if port != OUT {
        return false;
    }
    match node.kind {
        Kind::Agent | Kind::Model => data == Text,
        Kind::Transform => {
            data == Text
                && node
                    .config
                    .get("value")
                    .and_then(|v| v.as_str())
                    .is_some_and(|s| !crate::expr::is_template(s))
        }
        _ => match tool(node) {
            Some("content.image_edit") => {
                data == Image && matches!(setting(node, "export"), Some("png" | "jpeg" | "webp"))
            }
            Some("files.read" | "files.write") => data == File,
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
            Some("files.get" | "files.read") => data == File,
            Some("files.write") => data == Text,
            _ => false,
        },
    }
}

pub(crate) fn problems(plan: &Plan) -> Vec<Problem> {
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
    let mut problems: Vec<_> = plan
        .def
        .edges
        .iter()
        .filter_map(|edge| {
            let data = edge.data_type?;
            let (from, to) = (plan.find(&edge.from), plan.find(&edge.to));
            let port = edge.port();
            if let (Some(f), Some(t)) = (from, to)
                && f != t
                && ports(plan.node(f)).iter().any(|p| p.id == port)
                && offers(plan.node(f), port, data)
                && accepts(plan.node(t), data)
                && !repeated.contains(&(&edge.from, port, &edge.to))
                && !plan.crosses_loop(f, port, t)
                && (plan.closes_round(f, t) || !plan.before(f).contains(&t))
            {
                return None;
            }
            Some(problem(from.map(|_| edge.from.clone()).or_else(|| to.map(|_| edge.to.clone()))))
        })
        .collect();
    // A data line can make another line cross a Repeat by pulling its destination into the loop.
    if problems.is_empty() {
        let crossing = plan.def.edges.iter().find_map(|line| {
            let (from, to) = (plan.find(&line.from)?, plan.find(&line.to)?);
            plan.crosses_loop(from, line.port(), to).then_some(from)
        });
        if let Some(node) = crossing.or_else(|| plan.circular.first().copied()) {
            problems.push(problem(Some(plan.node(node).id.clone())));
        }
    }
    problems
}

fn problem(node: Option<String>) -> Problem {
    Problem {
        node,
        field: Some("edges.type".into()),
        severity: Severity::Error,
        code: ProblemCode::BadEdge,
        message: MESSAGE.into(),
        fix: FIX.into(),
    }
}
