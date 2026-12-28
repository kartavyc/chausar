//! What changed between two definitions, as a person would tell it.

use crate::def::{DataPortType, Definition, Node, ports};
use crate::shape::title_case;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "WorkflowChange")]
pub struct Change {
    pub kind: ChangeKind,
    /// The step it is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    /// The setting, such as `config.prompt`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    /// One sentence.
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<Value>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "WorkflowChangeKind")]
pub enum ChangeKind {
    Added,
    Removed,
    Changed,
    Connected,
    Disconnected,
    Settings,
}

/// Where a step sits on the canvas is not a change worth telling.
pub fn diff(old: &Definition, new: &Definition) -> Vec<Change> {
    let by_id =
        |d: &Definition| d.nodes.iter().map(|n| (n.id.clone(), n.clone())).collect::<BTreeMap<_, _>>();
    let (a, b) = (by_id(old), by_id(new));
    let plain = |kind, node: &str, text: String| Change {
        kind,
        node: Some(node.into()),
        field: None,
        text,
        before: None,
        after: None,
    };
    let mut out = vec![];
    for n in &new.nodes {
        match a.get(&n.id) {
            None => out.push(plain(
                ChangeKind::Added,
                &n.id,
                format!("Added \"{}\" ({}).", n.label(), n.kind.title().to_lowercase()),
            )),
            Some(o) => step(o, n, &mut out),
        }
    }
    for n in old.nodes.iter().filter(|n| !b.contains_key(&n.id)) {
        out.push(plain(ChangeKind::Removed, &n.id, format!("Removed \"{}\".", n.label())));
    }
    let (la, lb) = (lines(old), lines(new));
    for (e, data) in &lb {
        match la.get(e) {
            None => out.push(line(ChangeKind::Connected, e, *data, new)),
            Some(before) if before != data => {
                let target = name(new, &e.2);
                let typed_line = format!("Changed the data type of the line to \"{target}\".");
                out.push(Change {
                    kind: ChangeKind::Changed,
                    node: Some(e.0.clone()),
                    field: Some("edges.type".into()),
                    text: typed_line,
                    before: before.map(|t| json!(t)),
                    after: data.map(|t| json!(t)),
                });
            }
            _ => {}
        }
    }
    for (e, data) in &la {
        if !lb.contains_key(e) && b.contains_key(&e.0) && b.contains_key(&e.2) {
            out.push(line(ChangeKind::Disconnected, e, *data, old));
        }
    }
    if old.inputs != new.inputs {
        out.push(Change {
            kind: ChangeKind::Settings,
            node: None,
            field: Some("inputs".into()),
            text: "Changed the start form.".into(),
            before: Some(json!(old.inputs)),
            after: Some(json!(new.inputs)),
        });
    }
    let (sa, sb) = (json!(old.settings), json!(new.settings));
    for k in union(&sa, &sb) {
        if sa.get(&k) != sb.get(&k) {
            out.push(Change {
                kind: ChangeKind::Settings,
                node: None,
                field: Some(format!("settings.{k}")),
                text: format!("Changed the setting \"{}\".", title_case(&k).to_lowercase()),
                before: sa.get(&k).cloned(),
                after: sb.get(&k).cloned(),
            });
        }
    }
    out
}
type Line = (String, String, String);
fn lines(d: &Definition) -> BTreeMap<Line, Option<DataPortType>> {
    d.edges.iter().map(|e| ((e.from.clone(), e.port().to_string(), e.to.clone()), e.data_type)).collect()
}
fn name(d: &Definition, id: &str) -> String {
    d.node(id).map_or(id.to_string(), |n| n.label().to_string())
}
fn line(kind: ChangeKind, (from, port, to): &Line, data: Option<DataPortType>, d: &Definition) -> Change {
    let way = d
        .node(from)
        .map(ports)
        .unwrap_or_default()
        .into_iter()
        .find(|p| &p.id == port)
        .map(|p| p.label)
        .filter(|l| !l.is_empty());
    let way = way.map(|w| format!(" ({w})")).unwrap_or_default();
    let verb = if kind == ChangeKind::Connected { "now leads to" } else { "no longer leads to" };
    Change {
        kind,
        node: Some(from.clone()),
        field: None,
        text: format!("\"{}\"{way} {verb} \"{}\".", name(d, from), name(d, to)),
        before: data.filter(|_| kind == ChangeKind::Disconnected).map(|t| json!(t)),
        after: data.filter(|_| kind == ChangeKind::Connected).map(|t| json!(t)),
    }
}
fn union(a: &Value, b: &Value) -> BTreeSet<String> {
    [a, b].iter().filter_map(|v| v.as_object()).flat_map(|o| o.keys().cloned()).collect()
}
fn step(o: &Node, n: &Node, out: &mut Vec<Change>) {
    let mut changed = |field: &str, text: String, before: Value, after: Value| {
        let some = |v: Value| (!v.is_null()).then_some(v);
        out.push(Change {
            kind: ChangeKind::Changed,
            node: Some(n.id.clone()),
            field: Some(field.into()),
            text,
            before: some(before),
            after: some(after),
        });
    };
    if o.kind != n.kind {
        changed(
            "kind",
            format!("\"{}\" is now a different kind of step: {}.", n.label(), n.kind.title().to_lowercase()),
            json!(o.kind),
            json!(n.kind),
        );
    }
    if o.label() != n.label() {
        changed(
            "title",
            format!("Renamed \"{}\" to \"{}\".", o.label(), n.label()),
            json!(o.label()),
            json!(n.label()),
        );
    }
    if o.paused != n.paused {
        let name = n.label();
        let pause_line = if n.paused {
            format!("Paused the branch at \"{name}\".")
        } else {
            format!("Unpaused the branch at \"{name}\".")
        };
        changed("paused", pause_line, json!(o.paused), json!(n.paused));
    }
    let (ca, cb) = (json!(o.config), json!(n.config));
    for k in union(&ca, &cb) {
        let (x, y) = (ca.get(&k), cb.get(&k));
        if x == y {
            continue;
        }
        // Inputs of a tool are named one by one.
        if let (Some(Value::Object(p)), Some(Value::Object(q))) = (x, y) {
            for f in union(&json!(p), &json!(q)) {
                if p.get(&f) != q.get(&f) {
                    changed(
                        &format!("config.{k}.{f}"),
                        format!("Changed \"{}\" in \"{}\".", title_case(&f).to_lowercase(), n.label()),
                        p.get(&f).cloned().unwrap_or(Value::Null),
                        q.get(&f).cloned().unwrap_or(Value::Null),
                    );
                }
            }
            continue;
        }
        changed(
            &format!("config.{k}"),
            format!("Changed \"{}\" in \"{}\".", title_case(&k).to_lowercase(), n.label()),
            x.cloned().unwrap_or(Value::Null),
            y.cloned().unwrap_or(Value::Null),
        );
    }
    for (k, x, y) in [
        ("on_error", json!(o.on_error), json!(n.on_error)),
        ("retry", json!(o.retry), json!(n.retry)),
        ("timeout_secs", json!(o.timeout_secs), json!(n.timeout_secs)),
        ("join", json!(o.join), json!(n.join)),
        ("note", json!(o.note), json!(n.note)),
    ] {
        if x != y {
            let what = match k {
                "on_error" => "what happens when it fails",
                "retry" => "how often it tries again",
                "timeout_secs" => "how long it may take",
                "join" => "which paths it waits for",
                _ => "the note",
            };
            changed(k, format!("Changed {what} in \"{}\".", n.label()), x, y);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changes_read_like_sentences() {
        let def = |v: Value| serde_json::from_value::<Definition>(v).unwrap();
        let old = def(json!({"nodes": [
            {"id": "start", "kind": "trigger", "config": {"on": "manual"}},
            {"id": "find", "kind": "tool", "title": "Find leads", "config": {"tool": "objects.query", "input": {"type": "lead", "limit": 5}}, "position": {"x": 1, "y": 1}},
            {"id": "gone", "kind": "end", "title": "Stop"}],
            "edges": [{"from": "start", "to": "find"}, {"from": "find", "to": "gone"}]}));
        let new = def(json!({"nodes": [
            {"id": "start", "kind": "trigger", "config": {"on": "manual"}},
            {"id": "find", "kind": "tool", "title": "Find new leads", "config": {"tool": "objects.query", "input": {"type": "lead", "limit": 10}}, "position": {"x": 400, "y": 9}},
            {"id": "ok", "kind": "condition", "title": "Any found?"}],
            "edges": [{"from": "start", "port": "out", "to": "find"}, {"from": "find", "to": "ok"}], "settings": {"max_running": 1}}));
        let text: Vec<String> = diff(&old, &new).into_iter().map(|c| c.text).collect();
        assert_eq!(
            text,
            [
                "Renamed \"Find leads\" to \"Find new leads\".",
                "Changed \"limit\" in \"Find new leads\".",
                "Added \"Any found?\" (yes or no).",
                "Removed \"Stop\".",
                "\"Find new leads\" now leads to \"Any found?\".",
                "Changed the setting \"max running\".",
            ]
        );
        assert_eq!(diff(&old, &old), []);
    }
}
