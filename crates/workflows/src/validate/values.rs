//! Whether the values a step uses are there when it runs.

use super::{Check, ProblemCode, Severity, input_expr};
use crate::compare;
use crate::def::*;
use crate::expr;
use crate::graph::Plan;
use crate::shape::{self, Look, Shape};
use serde_json::Value;
use std::collections::HashSet;

/// Every text in a step's settings with the place it is in. Expressions without braces are
/// returned with them.
pub fn texts(n: &Node) -> Vec<(String, String)> {
    fn walk(at: &str, v: &Value, out: &mut Vec<(String, String)>) {
        match v {
            Value::String(s) if at == "until.expression" => out.push((at.into(), format!("{{{{ {s} }}}}"))),
            Value::String(s) => out.push((at.into(), s.clone())),
            Value::Array(a) => {
                for (index, x) in a.iter().enumerate() {
                    walk(&format!("{at}.{index}"), x, out);
                }
            }
            Value::Object(o) => {
                for (k, x) in o {
                    walk(&if at.is_empty() { k.clone() } else { format!("{at}.{k}") }, x, out);
                }
            }
            _ => {}
        }
    }
    let mut out = vec![];
    for (k, v) in &n.config {
        // Code is not a template, and a trigger's settings are read before anything has run.
        if n.kind == Kind::Code && k == "code" || n.kind == Kind::Trigger {
            continue;
        }
        if let Some(s) = v.as_str().filter(|_| k == "expression" && n.kind == Kind::Condition) {
            out.push((k.clone(), format!("{{{{ {s} }}}}")));
        } else {
            walk(k, v, &mut out);
        }
    }
    out
}

const ALWAYS: [&str; 8] = ["trigger", "item", "index", "loops", "workflow", "workspace", "run", "now"];
pub(super) fn references(
    c: &mut Check,
    i: usize,
    before: &HashSet<usize>,
    guards: &[Option<Vec<crate::graph::Guard>>],
) {
    use ProblemCode::*;
    let n = c.plan.node(i).clone();
    for (field, text) in texts(&n) {
        let found = match expr::paths(&text) {
            Ok(p) => p,
            Err(why) => {
                c.error(
                    BadExpression,
                    i,
                    &field,
                    "The part inside {{ }} is not written correctly.",
                    format!("{}.", shape::title_case(&why)),
                );
                continue;
            }
        };
        let spare = input_expr::has_fallback(&text) || text.contains("is defined");
        for p in found {
            let parts: Vec<&str> = p.split('.').collect();
            match parts.as_slice() {
                ["nodes", id, rest @ ..] => {
                    let Some(r) = c.plan.find(id) else {
                        c.error(
                            NotRunYet,
                            i,
                            &field,
                            format!("It uses the result of \"{id}\", which is not in this workflow."),
                            "Choose a value from a step that is there.",
                        );
                        continue;
                    };
                    let name = c.plan.node(r).label().to_string();
                    // The check that ends a Repeat runs after each round, so it may look inside.
                    let ending = field.starts_with("until.") && c.plan.scope(r) == Some(i);
                    if r == i {
                        c.error(
                            NotRunYet,
                            i,
                            &field,
                            "It uses its own result.",
                            "Choose a value from an earlier step.",
                        );
                    } else if c.plan.around(i).contains(&r) {
                        c.error(
                            NotRunYet,
                            i,
                            &field,
                            format!(
                                "It uses the result of \"{name}\", which is not finished while its steps run."
                            ),
                            "Use \"This item\" instead.",
                        );
                    } else if c.plan.scope(r).is_some_and(|l| l != i && !c.plan.around(i).contains(&l)) {
                        let l =
                            c.plan.scope(r).map(|l| c.plan.node(l).label().to_string()).unwrap_or_default();
                        c.error(NotRunYet, i, &field, format!("\"{name}\" runs once per item inside \"{l}\", so it has no single result here."), format!("Use the results of \"{l}\" instead."));
                    } else if !before.contains(&r) && !ending {
                        c.error(
                            NotRunYet,
                            i,
                            &field,
                            format!("It uses the result of \"{name}\", which has not run by then."),
                            "Choose a value from an earlier step, or draw a line so that step comes first.",
                        );
                    } else {
                        if rest.first().is_none_or(|x| *x != "output") {
                            if !rest.is_empty() {
                                c.error(
                                    UnknownValue,
                                    i,
                                    &field,
                                    format!("\"{p}\" does not say which value it means."),
                                    format!("Write nodes.{id}.output, then the value's name."),
                                );
                            }
                            continue;
                        }
                        if !spare && !ending && Plan::certain(guards, r, i) == Some(false) {
                            c.warn(MayBeEmpty, i, &field, format!("\"{name}\" does not run on every path that leads here, so this may be empty."), "Add a fallback value, or move this step onto that path.");
                        }
                        look(c, i, &field, &p, spare);
                    }
                }
                ["item" | "index", ..] if c.plan.scope(i).is_none() && n.kind != Kind::Each => {
                    c.error(
                        UnknownValue,
                        i,
                        &field,
                        "\"This item\" only means something inside a Repeat.",
                        "Choose a value from an earlier step.",
                    );
                }
                ["trigger" | "item" | "settings", ..] => look(c, i, &field, &p, spare),
                ["today", ..] => {}
                [first, ..] if ALWAYS.contains(first) => {}
                _ => c.error(
                    UnknownValue,
                    i,
                    &field,
                    format!("There is nothing called \"{p}\"."),
                    "Choose a value from an earlier step.",
                ),
            }
        }
    }
}
fn look(c: &mut Check, i: usize, field: &str, p: &str, spare: bool) {
    if let Look::Missing(name, have) = shape::at(c.plan, i, p, c.cat)
        && !spare
    {
        c.error(
            ProblemCode::UnknownValue,
            i,
            field,
            format!("{} has no value called \"{name}\".", c.friendly(p.rsplit_once('.').map_or(p, |x| x.0))),
            has(&have),
        );
    }
}

/// A comparison as it stands in a step: what to look at, how, and with what.
pub(super) struct Compared<'a> {
    pub field: &'a str,
    pub op: Compare,
    pub to: &'a Value,
    /// What it is for, to start the sentence "... can never happen."
    pub what: String,
    pub severity: Severity,
}
/// A comparison with something the value can never be, such as a path for "cancelled" when the event
/// only ever says "paid" or "late". Says what it can be.
pub(super) fn never(c: &mut Check, i: usize, value: &Value, x: &Compared) {
    let Some(p) = value.as_str().and_then(expr::plain_path) else { return };
    if let Look::Known(s) = shape::at(c.plan, i, &p, c.cat) {
        let name = c.friendly(&p);
        impossible(c, i, &s, &name, x);
    }
}
fn impossible(c: &mut Check, i: usize, s: &Shape, name: &str, x: &Compared) {
    let options = s.options();
    if options.is_empty() || x.to.as_str().is_some_and(expr::is_template) {
        return;
    }
    let mut can: Vec<Value> = options.iter().cloned().map(Value::String).collect();
    if s.types().is_some_and(|t| t.contains("null")) {
        can.push(Value::Null);
    }
    if can.iter().any(|v| compare::holds(v, x.op, x.to, 0).unwrap_or(true)) {
        return;
    }
    let only = options.iter().take(8).cloned().collect::<Vec<_>>().join(", ");
    c.add(
        x.severity,
        ProblemCode::NeverHappens,
        Some(i),
        Some(x.field),
        format!("{} can never happen.", x.what),
        if options.len() == 1 {
            format!("{name} is always \"{only}\" here.")
        } else {
            format!("{name} is one of: {only}.")
        },
    );
}
/// The "only when" part of a start or of a wait for an event.
pub(super) fn filter(c: &mut Check, i: usize, rules: &[Match], s: &Shape) {
    for r in rules {
        let path: Vec<&str> = r.field.trim().split('.').collect();
        match s.look(&path) {
            Look::Missing(name, have) => c.error(
                ProblemCode::UnknownValue,
                i,
                "where",
                format!("There is no \"{name}\" to look at."),
                has(&have),
            ),
            Look::Known(x) => impossible(
                c,
                i,
                &x,
                &r.field,
                &Compared {
                    field: "where",
                    op: r.op,
                    to: &r.value,
                    what: format!("\"{}\" being that", r.field.trim()),
                    severity: Severity::Error,
                },
            ),
            Look::Unknown => {}
        }
    }
}
fn has(have: &[String]) -> String {
    let some = have.iter().take(8).cloned().collect::<Vec<_>>().join(", ");
    if have.is_empty() { "Choose another value.".into() } else { format!("It has: {some}.") }
}

#[cfg(test)]
mod tests {
    use super::super::{Catalog, Problem, blocks, validate};
    use super::*;
    use serde_json::json;

    fn check(start: Value, step: Value, edges: Value) -> Vec<Problem> {
        let def: Definition = serde_json::from_value(json!({
            "nodes": [
                {"id": "start", "kind": "trigger", "config": start},
                step,
                {"id": "a", "kind": "end", "config": {}}, {"id": "b", "kind": "end", "config": {}}
            ],
            "edges": edges
        }))
        .unwrap();
        let invoice =
            json!({"type": "object", "properties": {"stage": {"type": "string", "enum": ["draft", "sent"]}}});
        validate(&def, &Catalog { types: [("invoice".to_string(), invoice)].into(), ..Default::default() })
    }
    fn switch(value: &str, to: &[&str]) -> (Value, Value) {
        let ids = ["x", "y"];
        let cases: Vec<Value> =
            to.iter().zip(ids).map(|(t, id)| json!({"id": id, "label": t, "op": "eq", "to": t})).collect();
        (
            json!({"id": "kind", "kind": "switch", "config": {"value": value, "cases": cases}}),
            json!([{"from": "start", "to": "kind"}, {"from": "kind", "port": "x", "to": "a"}, {"from": "kind", "port": "y", "to": "b"}]),
        )
    }
    fn replied() -> Value {
        json!({"on": "event", "topic": "outreach", "event": "replied"})
    }

    #[test]
    fn a_case_the_event_never_brings_is_refused() {
        let (step, edges) = switch("{{ trigger.data.ended_by }}", &["reply", "stop"]);
        let p = check(replied(), step, edges);
        assert_eq!(p.iter().map(|p| p.code).collect::<Vec<_>>(), [ProblemCode::NeverHappens], "{p:?}");
        assert_eq!(p[0].message, "The path \"stop\" can never happen.");
        assert_eq!(p[0].fix, "\"trigger > data > ended_by\" is always \"reply\" here.");

        // The same cases are fine on the event that covers everything.
        let heard = json!({"on": "event", "topic": "outreach", "event": "heard"});
        let (step, edges) = switch("{{ trigger.data.reply }}", &["reply", "Stop"]);
        assert!(check(heard, step, edges).is_empty());
    }

    #[test]
    fn a_value_the_event_does_not_carry_is_refused() {
        let (step, edges) = switch("{{ trigger.data.intent }}", &["promise", "paid"]);
        let p = check(replied(), step.clone(), edges.clone());
        assert!(blocks(&p) && p[0].code == ProblemCode::UnknownValue, "{p:?}");
        assert!(p[0].fix.contains("sequence_id"), "{p:?}");
        let understood = json!({"on": "event", "topic": "outreach", "event": "understood"});
        assert!(check(understood, step.clone(), edges.clone()).is_empty());
        // Nothing is known about this one, so nothing is refused.
        assert!(check(json!({"on": "event", "topic": "weather", "event": "rain"}), step, edges).is_empty());
    }

    #[test]
    fn filters_and_records_are_checked_too() {
        let (step, edges) = switch("{{ trigger.object.fields.stage }}", &["sent", "lost"]);
        let start = |field: &str, value: &str| json!({"on": "object", "type": "invoice", "change": ["updated"], "where": [{"field": field, "op": "eq", "value": value}]});
        let codes = |p: Vec<Problem>| p.iter().map(|p| (p.node.clone().unwrap(), p.code)).collect::<Vec<_>>();
        use ProblemCode::*;
        assert_eq!(
            codes(check(start("fields.stage", "sent"), step.clone(), edges.clone())),
            [("kind".to_string(), NeverHappens)]
        );
        assert_eq!(
            codes(check(start("fields.stage", "lost"), step.clone(), edges.clone()))[0],
            ("start".to_string(), NeverHappens)
        );
        assert_eq!(
            codes(check(start("fields.town", "Pune"), step, edges))[0],
            ("start".to_string(), UnknownValue)
        );
    }

    #[test]
    fn with_two_starts_either_will_do() {
        let def: Definition = serde_json::from_value(json!({
            "nodes": [
                {"id": "one", "kind": "trigger", "config": replied()},
                {"id": "two", "kind": "trigger", "config": {"on": "event", "topic": "outreach", "event": "bounced"}},
                {"id": "kind", "kind": "switch", "config": {"value": "{{ trigger.data.ended_by }}", "cases": [
                    {"id": "reply", "to": "reply"}, {"id": "bounce", "to": "bounce"}, {"id": "stop", "to": "stop"}]}},
                {"id": "a", "kind": "end", "config": {}}
            ],
            "edges": [{"from": "one", "to": "kind"}, {"from": "two", "to": "kind"}, {"from": "kind", "port": "reply", "to": "a"}]
        }))
        .unwrap();
        let p = validate(&def, &Catalog::default());
        let never: Vec<_> = p.iter().filter(|p| p.code == ProblemCode::NeverHappens).collect();
        assert_eq!(never.len(), 1, "{p:?}");
        assert!(never[0].fix.ends_with("is one of: reply, bounce."), "{never:?}");
    }
}
