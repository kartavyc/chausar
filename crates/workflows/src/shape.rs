//! What a step hands on, as JSON Schema, so mistakes show up while editing instead of at 3 a.m.

use crate::def::*;
use crate::graph::Plan;
use crate::validate::Catalog;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use std::sync::Arc;

/// A place inside a schema. Keeps the root so `$ref` can be followed.
#[derive(Debug, Clone)]
pub struct Shape {
    root: Arc<Value>,
    at: Value,
    /// Nothing beyond the listed properties can appear.
    exact: bool,
}
pub enum Look {
    Known(Shape),
    Unknown,
    /// The name that is not there, and the ones that are.
    Missing(String, Vec<String>),
}

impl Shape {
    pub fn new(schema: Value, exact: bool) -> Shape {
        let root = Arc::new(schema);
        Shape { at: (*root).clone(), root, exact }
    }
    pub fn any() -> Shape {
        Shape::new(Value::Bool(true), false)
    }
    /// Follow references and drop "or nothing" alternatives.
    fn plain(&self) -> Vec<Value> {
        let mut out = vec![];
        let mut todo = vec![(self.at.clone(), 0)];
        while let Some((v, depth)) = todo.pop() {
            if depth > 12 {
                continue;
            }
            if let Some(r) = v.get("$ref").and_then(Value::as_str) {
                let target = r.strip_prefix('#').and_then(|p| self.root.pointer(p));
                todo.push((target.cloned().unwrap_or(Value::Bool(true)), depth + 1));
                continue;
            }
            let parts = ["anyOf", "oneOf", "allOf"].iter().find_map(|k| v.get(*k).and_then(Value::as_array));
            match parts {
                Some(p) => todo.extend(p.iter().rev().map(|x| (x.clone(), depth + 1))),
                None => out.push(v),
            }
        }
        out
    }
    /// The JSON types it can have, or `None` when nothing is known.
    pub fn types(&self) -> Option<BTreeSet<String>> {
        let mut out = BTreeSet::new();
        for v in self.plain() {
            match v.get("type") {
                Some(Value::String(t)) => {
                    out.insert(t.clone());
                }
                Some(Value::Array(a)) => out.extend(a.iter().filter_map(Value::as_str).map(String::from)),
                _ if v.get("properties").is_some() => {
                    out.insert("object".into());
                }
                _ => match (v.get("enum"), v.get("const")) {
                    (Some(Value::Array(a)), _) => out.extend(a.iter().map(|x| type_of(x).to_string())),
                    (_, Some(c)) => {
                        out.insert(type_of(c).into());
                    }
                    _ => return None,
                },
            }
        }
        (!out.is_empty()).then_some(out)
    }
    /// Its parts by name. Where alternatives both have one, it can be either.
    pub fn properties(&self) -> Vec<(String, Shape)> {
        let mut out: Vec<(String, Vec<Value>)> = vec![];
        for v in self.plain() {
            for (k, p) in v.get("properties").and_then(Value::as_object).into_iter().flatten() {
                match out.iter_mut().find(|(n, _)| n == k) {
                    Some((_, all)) if all.contains(p) => {}
                    Some((_, all)) => all.push(p.clone()),
                    None => out.push((k.clone(), vec![p.clone()])),
                }
            }
        }
        out.into_iter()
            .map(|(k, mut all)| {
                let at = if all.len() == 1 {
                    all.remove(0)
                } else {
                    let about = all.iter().find_map(|v| v.get("description").cloned());
                    let mut any = json!({ "anyOf": all });
                    if let Some(a) = about {
                        any["description"] = a;
                    }
                    any
                };
                (k, self.child(at))
            })
            .collect()
    }
    pub fn required(&self) -> BTreeSet<String> {
        self.plain()
            .iter()
            .flat_map(|v| v.get("required").and_then(Value::as_array).cloned().unwrap_or_default())
            .filter_map(|v| v.as_str().map(String::from))
            .collect()
    }
    /// Allowed values, when there is a fixed list.
    pub fn options(&self) -> Vec<String> {
        self.plain()
            .iter()
            .flat_map(|v| match (v.get("enum"), v.get("const")) {
                (Some(Value::Array(a)), _) => a.clone(),
                (_, Some(c)) => vec![c.clone()],
                _ => vec![],
            })
            .filter_map(|v| v.as_str().map(String::from))
            .collect()
    }
    pub fn describe(&self) -> Option<String> {
        self.at.get("description").and_then(Value::as_str).map(String::from)
    }
    pub fn items(&self) -> Option<Shape> {
        self.plain().iter().find_map(|v| v.get("items")).map(|i| self.child(i.clone()))
    }
    fn open(&self) -> bool {
        !self.exact
            || self.plain().iter().any(|v| {
                !v.is_object()
                    || v.get("additionalProperties").is_some_and(|a| *a != Value::Bool(false))
                    || (v.get("properties").is_none() && v.get("type").is_none_or(|t| t == "object"))
            })
    }
    pub(crate) fn schema(&self) -> &Value {
        &self.at
    }
    pub(crate) fn reference(&self) -> Option<Self> {
        let pointer = self.at.get("$ref")?.as_str()?.strip_prefix('#')?;
        Some(self.child(self.root.pointer(pointer)?.clone()))
    }
    pub(crate) fn child(&self, at: Value) -> Shape {
        Shape { root: self.root.clone(), at, exact: self.exact }
    }
    pub fn look(&self, path: &[&str]) -> Look {
        self.look_at(path, 0)
    }
    fn look_at(&self, path: &[&str], depth: usize) -> Look {
        let Some((first, rest)) = path.split_first() else { return Look::Known(self.clone()) };
        if depth > 24 {
            return Look::Unknown;
        }
        if let Some(reference) = self.reference() {
            return reference.look_at(path, depth + 1);
        }
        for key in ["anyOf", "oneOf"] {
            let Some(branches) = self.at.get(key).and_then(Value::as_array) else { continue };
            let mut known = Vec::new();
            let mut missing = Look::Unknown;
            for branch in branches {
                match self.child(branch.clone()).look_at(path, depth + 1) {
                    Look::Known(s) if !known.contains(&s.at) => known.push(s.at),
                    Look::Known(_) => {}
                    Look::Unknown => return Look::Unknown,
                    absent @ Look::Missing(..) => missing = absent,
                }
            }
            return match known.len() {
                0 => missing,
                1 => Look::Known(self.child(known.remove(0))),
                _ => Look::Known(self.child(json!({"anyOf": known}))),
            };
        }
        if let Some((_, s)) = self.properties().into_iter().find(|(k, _)| k == first) {
            return s.look_at(rest, depth + 1);
        }
        let Some(types) = self.types() else { return Look::Unknown };
        if types.contains("object") && self.open() {
            if self.at.get("patternProperties").is_none()
                && let Some(other) = self.at.get("additionalProperties").filter(|v| v.is_object())
            {
                return self.child(other.clone()).look_at(rest, depth + 1);
            }
            return Look::Unknown;
        }
        if types.contains("array") && first.chars().all(|c| c.is_ascii_digit()) {
            return self.items().map_or(Look::Unknown, |s| s.look_at(rest, depth + 1));
        }
        Look::Missing((*first).into(), self.properties().into_iter().map(|(k, _)| k).collect())
    }
    /// The same value in the form that is wanted, where only the form differs: 7 for a text becomes
    /// "7", and "7" for a number becomes 7. Anything else is left for the tool to refuse.
    pub fn fit(&self, v: &mut Value) {
        let Some(types) = self.types() else { return };
        let wants = |t: &str| types.contains(t);
        let fitted = match v {
            Value::Number(n) if wants("string") && !wants("number") && !wants("integer") => {
                Some(Value::String(n.to_string()))
            }
            Value::Bool(b) if wants("string") && !wants("boolean") => Some(Value::String(b.to_string())),
            Value::String(s) if !wants("string") => {
                let t = s.trim();
                match t {
                    "true" | "false" if wants("boolean") => Some(Value::Bool(t == "true")),
                    _ if wants("integer") && t.parse::<i64>().is_ok() => {
                        t.parse::<i64>().ok().map(Value::from)
                    }
                    _ if wants("number") => t.parse::<f64>().ok().filter(|f| f.is_finite()).map(Value::from),
                    _ => None,
                }
            }
            _ => None,
        };
        if let Some(f) = fitted {
            *v = f;
            return;
        }
        match v {
            Value::Object(o) => {
                for (k, p) in self.properties() {
                    if let Some(x) = o.get_mut(&k) {
                        p.fit(x);
                    }
                }
            }
            Value::Array(a) => {
                if let Some(items) = self.items() {
                    a.iter_mut().for_each(|x| items.fit(x));
                }
            }
            _ => {}
        }
    }
    /// A stand-in value of this shape, for previews.
    pub fn sample(&self) -> Value {
        self.sample_at(0)
    }
    fn sample_at(&self, depth: usize) -> Value {
        if let Some(o) = self.options().first() {
            return Value::String(o.clone());
        }
        let Some(types) = self.types() else { return Value::Null };
        let main = ["object", "array", "string", "integer", "number", "boolean"];
        match main.iter().find(|t| types.contains(**t)) {
            Some(&"object") if depth < 6 => Value::Object(
                self.properties().into_iter().map(|(k, s)| (k, s.sample_at(depth + 1))).collect(),
            ),
            Some(&"array") if depth < 6 => {
                Value::Array(self.items().map(|s| s.sample_at(depth + 1)).into_iter().collect())
            }
            Some(&"string") => json!("example"),
            Some(&"integer" | &"number") => json!(1),
            Some(&"boolean") => json!(true),
            _ => Value::Null,
        }
    }
}

pub fn type_of(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(n) if n.is_f64() => "number",
        Value::Number(_) => "integer",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}
/// A set of JSON types in plain words.
pub fn words(types: &BTreeSet<String>) -> String {
    let one = |t: &str| match t {
        "string" => "text",
        "integer" => "a whole number",
        "number" => "a number",
        "boolean" => "yes or no",
        "array" => "a list",
        "object" => "a group of values",
        _ => "nothing",
    };
    let v: Vec<&str> = types.iter().filter(|t| *t != "null").map(|t| one(t)).collect();
    if v.is_empty() { "nothing".into() } else { v.join(" or ") }
}
/// Whether a value of one of these types could be what is wanted.
pub fn fits(want: &BTreeSet<String>, have: &BTreeSet<String>) -> bool {
    have.iter().any(|h| {
        want.contains(h)
            || (h == "integer" && want.contains("number"))
            || (h == "number" && want.contains("integer"))
    })
}

/// Form fields as the JSON Schema a model must answer in.
pub fn fields_schema(fields: &[Field]) -> Value {
    let mut props = Map::new();
    for f in fields {
        let mut s = match f.kind {
            FieldKind::Text | FieldKind::LongText | FieldKind::File => json!({"type": "string"}),
            FieldKind::Date => json!({"type": "string", "description": "YYYY-MM-DD"}),
            FieldKind::DateTime => json!({"type": "string", "description": "YYYY-MM-DDTHH:MM"}),
            FieldKind::Number => json!({"type": "number"}),
            FieldKind::Integer => json!({"type": "integer"}),
            FieldKind::YesNo => json!({"type": "boolean"}),
            FieldKind::Choice if f.options.is_empty() => json!({"type": "string"}),
            FieldKind::Choice => json!({"type": "string", "enum": f.options}),
            FieldKind::Choices => json!({"type": "array", "items": {"type": "string", "enum": f.options}}),
            FieldKind::List => json!({"type": "array", "items": {"type": "string"}}),
        };
        let told: Vec<&str> = [f.label.as_str(), f.help.as_deref().unwrap_or("")]
            .into_iter()
            .chain(s["description"].as_str())
            .filter(|t| !t.is_empty())
            .collect();
        if !told.is_empty() {
            s["description"] = json!(told.join(". "));
        }
        // Optional answers may be null, so a model can say "not there" instead of inventing one.
        if !f.required {
            if let Some(t) = s.get("type").cloned() {
                s["type"] = json!([t, "null"]);
            }
            if let Some(Value::Array(e)) = s.get_mut("enum") {
                e.push(Value::Null);
            }
        }
        props.insert(f.id.clone(), s);
    }
    let all: Vec<&String> = props.keys().collect();
    json!({"type": "object", "properties": props, "required": all, "additionalProperties": false})
}

/// Check filled-in values against their fields, returning clean values or one reason per field.
pub fn check_fields(
    fields: &[Field],
    values: &Map<String, Value>,
) -> Result<Map<String, Value>, Vec<(String, String)>> {
    let (mut out, mut bad) = (Map::new(), vec![]);
    for f in fields {
        let name = if f.label.is_empty() { &f.id } else { &f.label };
        let given =
            values.get(&f.id).filter(|v| !v.is_null() && v.as_str() != Some("")).or(f.default.as_ref());
        let Some(v) = given else {
            if f.required {
                bad.push((f.id.clone(), format!("Fill in \"{name}\".")));
            } else {
                out.insert(f.id.clone(), Value::Null);
            }
            continue;
        };
        let number = || v.as_f64().or_else(|| v.as_str()?.trim().parse::<f64>().ok());
        let whole = || v.as_i64().or_else(|| v.as_str()?.trim().parse::<i64>().ok());
        let listed = |x: &Value| x.as_str().is_some_and(|s| f.options.iter().any(|o| o == s));
        let clean = match f.kind {
            FieldKind::Text | FieldKind::LongText | FieldKind::File => {
                (v.is_string() || v.is_number()).then(|| json!(crate::expr::text(v)))
            }
            FieldKind::Number => v.is_number().then(|| v.clone()).or_else(|| number().map(|n| json!(n))),
            FieldKind::Integer => whole().map(|n| json!(n)),
            FieldKind::YesNo => v.as_bool().map(|b| json!(b)),
            FieldKind::Choice => (f.options.is_empty() || listed(v)).then(|| v.clone()),
            FieldKind::Choices => v.as_array().is_some_and(|a| a.iter().all(listed)).then(|| v.clone()),
            FieldKind::List => v.is_array().then(|| v.clone()),
            FieldKind::Date | FieldKind::DateTime => {
                v.as_str().filter(|s| crate::schedule::moment(s, chrono_tz::UTC).is_ok()).map(|s| json!(s))
            }
        };
        match clean {
            Some(c) => {
                out.insert(f.id.clone(), c);
            }
            None => bad.push((
                f.id.clone(),
                match f.kind {
                    FieldKind::Number => format!("\"{name}\" needs a number."),
                    FieldKind::Integer => format!("\"{name}\" needs a whole number."),
                    FieldKind::Choice | FieldKind::Choices => {
                        format!("Choose one of the options for \"{name}\": {}.", f.options.join(", "))
                    }
                    FieldKind::Date | FieldKind::DateTime => format!("\"{name}\" needs a date."),
                    FieldKind::YesNo => format!("Answer yes or no for \"{name}\"."),
                    _ => format!("\"{name}\" is not filled in correctly."),
                },
            )),
        }
    }
    if bad.is_empty() { Ok(out) } else { Err(bad) }
}

fn text() -> Value {
    json!({"type": "string"})
}
/// An event as a trigger or a wait hands it on.
fn event(topic: &str, kind: Option<&str>) -> Value {
    let known = crate::events::kinds(topic);
    let kinds = match kind {
        Some(k) => json!({"type": "string", "enum": [k]}),
        None if known.is_empty() => text(),
        None => json!({"type": "string", "enum": known}),
    };
    json!({"type": "object", "properties": {
        "topic": {"type": "string", "enum": [topic]}, "event": kinds, "entity_id": text(),
        "data": crate::events::data(topic, kind).unwrap_or(Value::Bool(true)), "at": {"type": "integer"},
    }})
}
/// What a filter on an event may name: its data, then the event itself.
pub fn event_fields(topic: &str, kind: Option<&str>) -> Shape {
    let whole = event(topic, kind);
    let Some(data) = crate::events::data(topic, kind) else { return Shape::any() };
    Shape::new(json!({"anyOf": [data, whole]}), true)
}
/// A record as `objects.get` gives it.
pub fn record(object_type: &str, cat: &Catalog) -> Shape {
    Shape::new(
        json!({"type": "object", "properties": {"id": text(), "type": {"type": "string", "enum": [object_type]}, "title": text(), "state": {"type": ["string", "null"]}, "version": {"type": "integer"}, "created_at": {"type": "integer"}, "updated_at": {"type": "integer"}, "archived": {"type": "boolean"}, "fields": cat.fields(object_type), "workspace_id": text(), "origin": true, "merged_into": true, "links": true, "lineage": true}}),
        true,
    )
}
/// What `{{ trigger }}` holds when the workflow starts this way.
pub fn trigger(def: &Definition, t: &TriggerConfig, cat: &Catalog) -> Shape {
    match t {
        // Without a form we cannot know what a caller will pass.
        TriggerConfig::Manual {} if def.inputs.is_empty() => Shape::any(),
        TriggerConfig::Manual {} => Shape::new(fields_schema(&def.inputs), true),
        TriggerConfig::Schedule { .. } => Shape::new(
            json!({"type": "object", "properties": {"scheduled_for": text(), "started_at": text(), "scheduled_for_utc": text(), "started_at_utc": text(), "timezone": text(), "missed": {"type": "integer"}}}),
            true,
        ),
        TriggerConfig::Webhook { .. } => Shape::new(
            json!({"type": "object", "properties": {"body": true, "headers": {"type": "object", "additionalProperties": true}, "query": {"type": "object", "additionalProperties": true}, "received_at": text()}}),
            true,
        ),
        TriggerConfig::Object { object_type, change, .. } => {
            let mut kinds = if change.is_empty() { vec!["created".to_string()] } else { change.clone() };
            if kinds.iter().any(|k| k == "created" || k == "updated") {
                kinds.push("imported".into());
            }
            let object = record(object_type, cat).at;
            Shape::new(
                json!({"type": "object", "properties": {
                    "event": {"type": "string", "enum": kinds},
                    "object": object,
                    "changed": true,
                    // When records come in with a client's file: one run for the file.
                    "batch": {"type": ["object", "null"], "properties": {"import": text(), "file": {"type": ["string", "null"]}, "type": text(), "count": {"type": "integer"}, "ids": {"type": "array", "items": text()}}},
                }}),
                true,
            )
        }
        TriggerConfig::Message { .. } => Shape::new(
            json!({"type": "object", "properties": {"thread_id": text(), "message_id": text(), "channel": text(), "connection_id": {"type":["string","null"]}, "from": {"type": ["string", "null"]}, "subject": {"type": ["string", "null"]}, "text": text(), "person_id": {"type": ["string", "null"]}, "folder_ids": {"type": "array", "items": text()}, "attachments": {"type": "array"}, "event": crate::events::data("inbox", Some("received"))}}),
            true,
        ),
        TriggerConfig::Event { topic, event_kind, .. } => {
            Shape::new(event(topic, event_kind.as_deref()), true)
        }
    }
}

/// What `{{ nodes.<id>.output }}` holds.
pub fn output(plan: &Plan, i: usize, cat: &Catalog) -> Shape {
    output_at(plan, i, cat, 0)
}
fn output_at(plan: &Plan, i: usize, cat: &Catalog, depth: usize) -> Shape {
    let s = good_output(plan, i, cat, depth);
    if plan.node(i).on_error() != OnError::Branch {
        return s;
    }
    // Along its "went wrong" path it holds the error instead.
    let mut whole = json!({"anyOf": [s.at, {"type": "object", "properties": {"error": {"type": "object", "properties": {"code": text(), "message": text()}}}}]});
    if let Some(d) = s.root.get("$defs") {
        whole["$defs"] = d.clone();
    }
    Shape::new(whole, s.exact)
}
fn good_output(plan: &Plan, i: usize, cat: &Catalog, depth: usize) -> Shape {
    let n = plan.node(i);
    if depth > 8 {
        return Shape::any();
    }
    let known = |v: Value| Shape::new(v, true);
    match n.kind {
        Kind::Trigger => n.config().map_or_else(|_| Shape::any(), |t| trigger(&plan.def, &t, cat)),
        k if k.is_tool() => n
            .config::<ToolConfig>()
            .ok()
            .and_then(|c| cat.tools.get(&c.tool))
            .and_then(|t| Some(Shape::new(t.spec.output_schema.clone()?, t.exact)))
            .unwrap_or_else(Shape::any),
        Kind::Agent | Kind::Model => {
            let answer = n.config::<AgentConfig>().map(|c| c.answer).unwrap_or_default();
            let mut props = json!({"text": text(), "run_id": text()});
            if !answer.is_empty() {
                props["data"] = fields_schema(&answer);
            }
            known(json!({"type": "object", "properties": props}))
        }
        Kind::Condition => known(json!({"type": "object", "properties": {"result": {"type": "boolean"}}})),
        Kind::Switch => {
            let cases = n.config::<SwitchConfig>().map(|c| c.cases).unwrap_or_default();
            let ways: Vec<&str> = cases.iter().map(|c| c.id.as_str()).chain(["other"]).collect();
            known(
                json!({"type": "object", "properties": {"path": {"type": "string", "enum": ways}, "value": true}}),
            )
        }
        Kind::Each => {
            let leaves = plan.leaves(Some(i));
            let round = match leaves.as_slice() {
                [one] => output_at(plan, *one, cat, depth + 1),
                _ => Shape::any(),
            };
            // The round's own definitions move along with it.
            let mut whole = json!({"type": "object", "properties": {"results": {"type": "array", "items": round.at}, "last": round.at, "count": {"type": "integer"}, "failed": {"type": "integer"}}});
            if let Some(d) = round.root.get("$defs") {
                whole["$defs"] = d.clone();
            }
            Shape::new(whole, round.exact)
        }
        Kind::Human => {
            let c = n.config::<HumanConfig>().ok();
            let fields = c.map(|c| c.fields).unwrap_or_default();
            known(
                json!({"type": "object", "properties": {"choice": {"type": ["string", "null"]}, "values": fields_schema(&fields), "note": {"type": ["string", "null"]}, "by": text(), "at": text()}}),
            )
        }
        Kind::Wait => {
            let came = n.config::<WaitConfig>().ok().and_then(|c| c.event);
            let came = came.map_or(Value::Bool(true), |e| event(&e.topic, e.event_kind.as_deref()));
            known(json!({"type": "object", "properties": {"at": text(), "event": came}}))
        }
        Kind::Transform => match n.config::<TransformConfig>() {
            Ok(c) => infer(plan, i, &c.value, cat, depth),
            Err(_) => Shape::any(),
        },
        Kind::Http => known(
            json!({"type": "object", "properties": {"status": {"type": "integer"}, "body": true, "headers": {"type": "object", "additionalProperties": true}}}),
        ),
        _ => Shape::any(),
    }
}
/// The shape of a value with `{{ }}` in it, as far as it can be told without running.
fn infer(plan: &Plan, i: usize, v: &Value, cat: &Catalog, depth: usize) -> Shape {
    fn schema(plan: &Plan, i: usize, v: &Value, cat: &Catalog, depth: usize) -> Value {
        match v {
            Value::String(s) if !crate::expr::is_template(s) => text(),
            Value::String(s) => match crate::expr::plain_path(s) {
                // Types with references are kept only by name of their basic type.
                Some(p) => match at_path(plan, i, &p, cat, depth + 1) {
                    Look::Known(s) if s.at.to_string().contains("$ref") => s
                        .types()
                        .map_or(Value::Bool(true), |t| json!({"type": t, "additionalProperties": true})),
                    Look::Known(s) => s.at,
                    _ => Value::Bool(true),
                },
                None if s.trim().starts_with("{{") && s.trim().ends_with("}}") => Value::Bool(true),
                None => text(),
            },
            Value::Object(o) => {
                let p: Map<String, Value> =
                    o.iter().map(|(k, x)| (k.clone(), schema(plan, i, x, cat, depth))).collect();
                json!({"type": "object", "properties": p})
            }
            Value::Array(a) if a.len() == 1 => {
                json!({"type": "array", "items": schema(plan, i, &a[0], cat, depth)})
            }
            Value::Array(_) => json!({"type": "array"}),
            other => json!({"type": type_of(other)}),
        }
    }
    Shape::new(schema(plan, i, v, cat, depth), true)
}

/// What a path such as `nodes.find.output.rows`, `trigger.body` or `item.name` holds for step `i`.
pub fn at(plan: &Plan, i: usize, path: &str, cat: &Catalog) -> Look {
    at_path(plan, i, path, cat, 0)
}
fn at_path(plan: &Plan, i: usize, path: &str, cat: &Catalog, depth: usize) -> Look {
    if depth > 8 {
        return Look::Unknown;
    }
    let parts: Vec<&str> = path.split('.').collect();
    match parts.as_slice() {
        ["nodes", id, "output", rest @ ..] => match plan.find(id) {
            Some(n) => output_at(plan, n, cat, depth + 1).look(rest),
            None => Look::Unknown,
        },
        ["trigger", rest @ ..] => {
            // Several starts: it can be what any of those that lead here hold.
            let all: Vec<Shape> = plan
                .triggers()
                .filter(|t| *t == i || plan.after(*t).contains(&i))
                .map(|t| plan.node(t).config().map_or_else(|_| Shape::any(), |c| trigger(&plan.def, &c, cat)))
                .collect();
            match all.as_slice() {
                [] => Look::Unknown,
                [one] => one.look(rest),
                _ => {
                    let exact = all.iter().all(|s| s.exact);
                    Shape::new(json!({"anyOf": all.into_iter().map(|s| s.at).collect::<Vec<_>>()}), exact)
                        .look(rest)
                }
            }
        }
        ["settings", rest @ ..] => {
            let all = Value::Object(plan.def.settings.values.clone());
            match all.pointer(&rest.iter().map(|r| format!("/{r}")).collect::<String>()) {
                Some(v) => Look::Known(Shape::new(json!({"type": type_of(v)}), false)),
                None => {
                    let have = plan.def.settings.values.keys().cloned().collect();
                    Look::Missing(rest.join("."), have)
                }
            }
        }
        ["index"] => Look::Known(Shape::new(json!({"type": "integer"}), true)),
        ["now" | "today"]
        | ["workflow", "title"]
        | ["run", "id"]
        | ["workspace", "id" | "name" | "currency" | "timezone" | "language"] => {
            Look::Known(Shape::new(text(), true))
        }
        ["workflow", "id"] => Look::Known(Shape::new(json!({"type": ["string", "null"]}), true)),
        ["run", "dry"] => Look::Known(Shape::new(json!({"type": "boolean"}), true)),
        ["item", rest @ ..] => {
            let Some(each) = plan.scope(i) else { return Look::Unknown };
            let list = plan.node(each).config::<EachConfig>().ok().and_then(|c| c.items);
            let p = list.as_ref().and_then(Value::as_str).and_then(crate::expr::plain_path);
            match p.map(|p| at_path(plan, each, &p, cat, depth + 1)) {
                Some(Look::Known(s)) => {
                    let path: Vec<_> = std::iter::once("0").chain(rest.iter().copied()).collect();
                    match s.look(&path) {
                        // An unknown list may still be iterable at run time.
                        Look::Missing(name, _) if name == "0" => Look::Unknown,
                        other => other,
                    }
                }
                _ => Look::Unknown,
            }
        }
        _ => Look::Unknown,
    }
}

/// A value an editor can offer for a step, with its own parts below it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "WorkflowOffer")]
pub struct Offer {
    /// What goes inside `{{ }}`.
    pub path: String,
    pub label: String,
    /// In plain words: text, a number, a list.
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
    /// From the latest run, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample: Option<Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<Offer>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "WorkflowOfferGroup")]
pub struct OfferGroup {
    /// The step it comes from; empty for the start, the loop item and dates.
    pub node_id: Option<String>,
    pub title: String,
    /// It may not have run when this step does.
    pub maybe: bool,
    pub values: Vec<Offer>,
}
pub fn title_case(id: &str) -> String {
    let t = id.replace(['_', '-'], " ");
    let mut c = t.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}
fn offer(path: String, label: &str, s: &Shape, sample: Option<&Value>, depth: usize) -> Offer {
    let parts = if depth < 4 {
        s.properties()
            .into_iter()
            .map(|(k, p)| {
                offer(format!("{path}.{k}"), &title_case(&k), &p, sample.and_then(|v| v.get(&k)), depth + 1)
            })
            .collect()
    } else {
        vec![]
    };
    // With nothing known, show what the latest run really had.
    let parts = match (parts.is_empty(), sample) {
        (true, Some(Value::Object(o))) if depth < 4 => o
            .iter()
            .filter(|(k, _)| k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
            .take(40)
            .map(|(k, v)| offer(format!("{path}.{k}"), &title_case(k), &Shape::any(), Some(v), depth + 1))
            .collect(),
        _ => parts,
    };
    Offer {
        path,
        label: label.into(),
        kind: match (s.types(), sample) {
            (Some(t), _) => words(&t),
            (None, Some(v)) => words(&BTreeSet::from([type_of(v).to_string()])),
            _ => "anything".into(),
        },
        about: s.describe(),
        sample: sample.map(clip),
        parts,
    }
}
fn clip(v: &Value) -> Value {
    match v {
        Value::String(s) if s.len() > 200 => json!(s.chars().take(200).collect::<String>()),
        Value::Array(a) if a.len() > 3 => Value::Array(a[..3].iter().map(clip).collect()),
        Value::Object(o) if v.to_string().len() > 2000 => {
            Value::Object(o.iter().take(12).map(|(k, x)| (k.clone(), clip(x))).collect())
        }
        other => other.clone(),
    }
}
/// Everything step `i` may use, nearest first.
pub fn offers(plan: &Plan, i: usize, cat: &Catalog, samples: &Map<String, Value>) -> Vec<OfferGroup> {
    let mut out = vec![];
    let guards = plan.guards();
    if let Some(each) = plan.scope(i) {
        let s = match at(plan, i, "item", cat) {
            Look::Known(s) => s,
            _ => Shape::any(),
        };
        let first = plan
            .node(each)
            .config::<EachConfig>()
            .ok()
            .and_then(|c| c.items)
            .and_then(|v| crate::expr::plain_path(v.as_str()?))
            .and_then(|p| {
                let (id, rest) = p.strip_prefix("nodes.")?.split_once(".output")?;
                samples.get(id)?.pointer(&rest.replace('.', "/"))?.get(0).cloned()
            });
        out.push(OfferGroup {
            node_id: None,
            title: "This item".into(),
            maybe: false,
            values: vec![
                offer("item".into(), "The whole item", &s, first.as_ref(), 0),
                offer(
                    "index".into(),
                    "Number in the list, from 0",
                    &Shape::new(json!({"type": "integer"}), true),
                    None,
                    4,
                ),
            ],
        });
    }
    let loops = plan.around(i);
    let before = plan.before(i);
    let mut earlier: Vec<usize> = (0..plan.def.nodes.len()).filter(|n| before.contains(n)).collect();
    let rank = |n: usize| plan.before(n).len();
    earlier.sort_by_key(|n| std::cmp::Reverse(rank(*n)));
    for n in earlier {
        let node = plan.node(n);
        if loops.contains(&n) || matches!(node.kind, Kind::Trigger | Kind::End) {
            continue;
        }
        let whole = offer(
            format!("nodes.{}.output", node.id),
            "Everything",
            &output(plan, n, cat),
            samples.get(&node.id),
            0,
        );
        out.push(OfferGroup {
            node_id: Some(node.id.clone()),
            title: node.label().into(),
            maybe: Plan::certain(&guards, n, i) == Some(false),
            values: vec![whole],
        });
    }
    let start = match at(plan, i, "trigger", cat) {
        Look::Known(s) => s,
        _ => Shape::any(),
    };
    out.push(OfferGroup {
        node_id: None,
        title: "What started it".into(),
        maybe: false,
        values: vec![offer("trigger".into(), "Everything", &start, samples.get("trigger"), 0)],
    });
    let day = Shape::new(text(), true);
    out.push(OfferGroup {
        node_id: None,
        title: "Dates and names".into(),
        maybe: false,
        values: [
            ("today", "Today's date"),
            ("now", "The time now"),
            ("workspace.name", "This workspace's name"),
            ("workflow.title", "This workflow's name"),
        ]
        .map(|(p, l)| offer(p.into(), l, &day, None, 4))
        .into(),
    });
    out
}
