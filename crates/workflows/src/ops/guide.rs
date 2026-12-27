//! How to write a workflow, for agents and for the model that drafts one.

use crate::def::*;
use crate::shape::Shape;
use crate::validate::{Catalog, keyed};
use chausar_kernel::base::rank_tools;
use chausar_kernel::schema_ts::{ts_definitions, ts_type};
use chausar_kernel::{Effect, ToolSpec};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const RULES: &str = r#"A workflow is JSON: {"nodes":[...],"edges":[...],"inputs":[...],"settings":{}}.
- A node is {"id","kind","title","config"}. Ids are short, lowercase, with underscores. Titles say what the step does in two to five plain words, such as "Find overdue invoices".
- An edge is {"from","to"} or {"from","port","to"}. Ports: a condition goes out by "yes" and "no"; a switch by each case id and "other"; a human step by each choice id, and "timeout" when it has a deadline; a wait for an event by "timeout" when nothing came; each goes "item" into the first step of its loop and "done" to what follows. Every other step goes on without a port. A step with "on_error":"branch" also has the port "error".
- An edge can also declare "type":"text", "image" or "file" when both steps support that kind of data. A typed edge still needs an expression in the receiving step to choose the value. Leave "type" out for ordering alone.
- The steps of a loop end by themselves. Never draw an edge back, and never from inside a loop to a step outside it.
- There is at least one trigger and every other node can be reached from one. Two edges out of one step run side by side; a step with several edges in waits for all that are coming.
- Values from earlier steps are written {{ nodes.<id>.output.<field> }}, from the start {{ trigger.<field> }}, inside a loop {{ item }} and {{ index }}. A text that is only one {{ }} keeps its type, so lists stay lists. Inside {{ }} you may use comparisons, arithmetic and the filters default, length, join, first, last, upper, lower, round, replace, map(attribute="x"), selectattr, sort, unique, sum(attribute="x"), money, date("%-d %b %Y"), plus("3d"), tojson.
- After a manual trigger the values are the ids of "inputs", which is the form people fill in.
- Output by kind: agent and model give {text, data} where data holds the fields of "answer"; human gives {choice, values}; each gives {results, last, count, failed}; http gives {status, body}; transform gives its value; condition gives {result}.
- Write out the tool's name, the agent_id, the workflow_id and any connection (connection_id, connector) exactly; never {{ }} there, except a fixed value from "settings.values". To pick between them, use a switch with one path for each, each naming its own.
- Let code do what code can: conditions, switch and transform for rules, sums and wording that never varies. Use model only to judge, sort or write, with "answer" fields for anything a later step needs. Use agent only when the step must find its own way with tools.
- Before anything is sent to a person, published or paid, put a human step that shows exactly what will go out, unless the owner asked for it to go without asking.
- Use only the tools, record types, agents and workflows listed. If something needed is not there, leave that step out and say so."#;

/// The settings of every kind as types, with their notes.
pub fn settings() -> String {
    let mut defs: BTreeMap<String, Value> = BTreeMap::new();
    let mut out = String::new();
    for k in super::palette::kinds() {
        for (n, d) in k.schema.get("$defs").and_then(Value::as_object).into_iter().flatten() {
            defs.entry(n.clone()).or_insert_with(|| d.clone());
        }
        out += &format!(
            "// {}: {}\ntype {}Config = {}\n",
            k.title,
            k.about,
            k.kind.as_str(),
            ts_type(&k.schema, "")
        );
    }
    out + &ts_definitions(&defs)
}

/// One line per tool: its name, what goes in and what comes out.
pub fn signature(t: &ToolSpec) -> String {
    let s = Shape::new(t.input_schema.clone(), true);
    let needed = s.required();
    let hidden = keyed(t);
    let fields: Vec<String> = s
        .properties()
        .into_iter()
        .filter(|(n, _)| !(hidden && n == "key"))
        .map(|(n, p)| format!("{n}{}: {}", if needed.contains(&n) { "" } else { "?" }, short(&p, 0)))
        .collect();
    let out =
        t.output_schema.clone().map_or(String::new(), |o| format!(" -> {}", short(&Shape::new(o, true), 0)));
    let warn = if t.effect > Effect::Fetch {
        format!(" [{}]", format!("{:?}", t.effect).to_lowercase())
    } else {
        String::new()
    };
    format!("{}({}){out}{warn}: {}", t.name, fields.join(", "), t.title)
}
fn short(s: &Shape, depth: usize) -> String {
    let options = s.options();
    if !options.is_empty() && options.len() <= 12 {
        return options.join("|");
    }
    let Some(types) = s.types() else { return "any".into() };
    if types.contains("array") {
        return s.items().map_or_else(|| "any[]".into(), |i| format!("{}[]", short(&i, depth + 1)));
    }
    let p = s.properties();
    if types.contains("object") && !p.is_empty() {
        if depth > 1 {
            return "object".into();
        }
        let all: Vec<String> = p
            .iter()
            .take(14)
            .map(|(n, x)| if depth == 0 { format!("{n}: {}", short(x, depth + 1)) } else { n.clone() })
            .collect();
        return format!("{{{}{}}}", all.join(", "), if p.len() > 14 { ", ..." } else { "" });
    }
    types.iter().filter(|t| *t != "null").cloned().collect::<Vec<_>>().join("|")
}

/// What there is to build with. The tools that fit the request come with their inputs, the rest by
/// name.
pub fn surroundings(cat: &Catalog, wish: &str, used: &[String]) -> String {
    // Looking after Chausar itself is not what a workflow is for.
    let house = [
        "system",
        "permissions",
        "approvals",
        "jobs",
        "settings",
        "workspaces",
        "tools",
        "devices",
        "providers",
        "receipts",
        "runs",
        "activity",
    ];
    let specs: Vec<ToolSpec> = cat
        .tools
        .values()
        .filter(|t| t.spec.agent && !house.contains(&t.spec.name.split('.').next().unwrap_or_default()))
        .map(|t| t.spec.clone())
        .collect();
    let mut close = rank_tools(specs.clone(), wish, 45);
    close.extend(specs.iter().filter(|s| used.contains(&s.name) || s.name.starts_with("objects.")).cloned());
    close.sort_by(|a, b| a.name.cmp(&b.name));
    close.dedup_by(|a, b| a.name == b.name);
    let mut areas: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for s in specs.iter().filter(|s| !close.iter().any(|c| c.name == s.name)) {
        let (area, verb) = s.name.split_once('.').unwrap_or(("other", &s.name));
        areas.entry(area.into()).or_default().push(verb.into());
    }
    let mut out = String::from("Tools that may fit:\n");
    for s in &close {
        out += &format!("- {}\n", signature(s));
    }
    out += "\nOther tools, by area:\n";
    for (a, mut v) in areas {
        v.sort();
        out += &format!("- {a}: {}\n", v.join(", "));
    }
    out += "\nApps:\n";
    for (id, (title, on)) in &cat.connectors {
        if *on || wish.to_lowercase().contains(&title.to_lowercase()) {
            out += &format!("- {id}: {title}, {}\n", if *on { "connected" } else { "not connected yet" });
        }
    }
    out += "\nRecord types and their fields:\n";
    for (name, schema) in &cat.types {
        let s = Shape::new(schema.clone(), true);
        let fields: Vec<String> =
            s.properties().iter().map(|(n, p)| format!("{n}: {}", short(p, 1))).collect();
        out += &format!("- {name}: {}\n", fields.join(", "));
    }
    if let Some(a) = cat.agents.as_ref().filter(|a| !a.is_empty()) {
        out += &format!("\nAgents: {}\n", a.iter().cloned().collect::<Vec<_>>().join(", "));
    }
    if !cat.workflows.is_empty() {
        out += "\nOther workflows (id: name):\n";
        for (id, t) in &cat.workflows {
            out += &format!("- {id}: {t}\n");
        }
    }
    out += &format!("\nTime zone: {}\n", cat.timezone);
    out
}
pub fn example() -> Value {
    json!({
        "nodes": [
            {"id": "start", "kind": "trigger", "title": "Every weekday at 9", "config": {"on": "schedule", "schedule": {"cron": "0 9 * * 1-5"}}},
            {"id": "find", "kind": "tool", "title": "Find open tasks", "config": {"tool": "objects.query", "input": {"type": "task"}}},
            {"id": "any", "kind": "condition", "title": "Anything open?", "config": {"rules": [{"value": "{{ nodes.find.output.rows | length }}", "op": "gt", "to": 0}]}},
            {"id": "write", "kind": "model", "title": "Write a summary", "config": {"prompt": "Summarise these tasks in three lines: {{ nodes.find.output.rows }}", "answer": [{"id": "summary", "label": "Summary", "kind": "text", "required": true}]}},
            {"id": "show", "kind": "human", "title": "Show it to me", "config": {"question": "Is this right?", "details": "{{ nodes.write.output.data.summary }}", "choices": [{"id": "ok", "label": "Yes"}, {"id": "no", "label": "No"}]}},
            {"id": "nothing", "kind": "end", "title": "Nothing to do", "config": {}}
        ],
        "edges": [{"from": "start", "to": "find"}, {"from": "find", "to": "any"}, {"from": "any", "port": "yes", "to": "write"}, {"from": "any", "port": "no", "to": "nothing"}, {"from": "write", "to": "show"}]
    })
}
/// The tools a definition names.
pub fn tools_of(def: &Definition) -> Vec<String> {
    def.nodes
        .iter()
        .filter(|n| n.kind.is_tool())
        .filter_map(|n| n.config::<ToolConfig>().ok())
        .map(|c| c.tool)
        .collect()
}
