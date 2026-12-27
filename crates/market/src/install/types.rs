//! A playbook's object type in the business module's own shape (`objects.type_save`).
//!
//! What the business module cannot hold is kept by the market and enforced there: transition
//! guards (`playbooks.move` checks them before `objects.move`), `sensitive` (dropped from
//! exports), and computed fields whose expression has no business equivalent (worked out by the
//! playbook operations instead).

use crate::expr::{self, Expr, Op};
use crate::format::ObjectType;
use serde_json::{Value, json};

/// A playbook expression as a business formula, when it has one.
pub fn formula(src: &str) -> Option<Value> {
    fn go(e: &Expr) -> Option<Value> {
        Some(match e {
            Expr::Lit(v) => json!({"value": v.to_json()}),
            Expr::Path(p) if p.len() == 2 && p[0] == "fields" => json!({"field": p[1]}),
            Expr::Bin(op, a, b) => {
                let k = match op {
                    Op::Add => "add",
                    Op::Sub => "sub",
                    Op::Mul => "mul",
                    Op::Div => "div",
                    _ => return None,
                };
                json!({k: [go(a)?, go(b)?]})
            }
            Expr::Call(f, args) if (f == "days_since" || f == "days_until") && args.len() == 1 => {
                json!({f.as_str(): go(&args[0])?})
            }
            Expr::Call(f, args) if f == "coalesce" => {
                json!({"coalesce": args.iter().map(go).collect::<Option<Vec<_>>>()?})
            }
            _ => return None,
        })
    }
    go(&expr::parse(src).ok()?)
}

fn title_of(name: &str) -> String {
    let s = name.replace('_', " ");
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// The `objects.type_save` input, and notes on what the market keeps for itself.
pub fn type_save(t: &ObjectType, origin: &str) -> (Value, Vec<String>) {
    let mut notes = Vec::new();
    let mut fields = Vec::new();
    for f in &t.fields {
        let mut d = json!({"key": f.name, "title": f.title, "kind": f.kind, "origin": origin});
        if f.required {
            d["required"] = json!(true);
        }
        if !f.options.is_empty() {
            d["options"] = json!(f.options);
        }
        if let Some(to) = &f.to {
            d["to"] = json!([to]);
        }
        if let Some(h) = &f.help {
            d["help"] = json!(h);
        }
        // A connection is kept as its id. A rollup keeps its kind and is written only by the
        // playbook engine.
        if f.kind == "connection" {
            d["kind"] = json!("text");
            d["help"] = json!(
                f.help
                    .clone()
                    .unwrap_or_else(|| "A connected account, chosen from the owner's connections.".into())
            );
        }
        if f.required_unless_owner {
            d["required_unless_owner"] = json!(true);
        }
        if let Some(r) = &f.rollup {
            // Only the playbook engine writes a total, so it stays true: not an agent, not a
            // workflow, not the owner by hand.
            d["written_by"] = json!("system:market");
            notes.push(format!("{} is kept up to date by the playbook from {}.", f.title, r.from));
        }
        if f.kind == "computed" {
            match f.expr.as_deref().and_then(formula) {
                Some(x) => d["formula"] = x,
                None => {
                    notes.push(format!("{} is worked out by the playbook, not stored.", f.title));
                    continue;
                }
            }
        }
        fields.push(d);
    }
    let states = t.states.as_ref().map(|s| {
        for tr in s.transitions.iter().filter(|x| x.guard.is_some()) {
            notes.push(format!("{} from {} is checked by the playbook before the move.", tr.event, tr.from));
        }
        json!({
            "states": s.states.iter().map(|x| json!({"name": x.name, "title": title_of(&x.name), "terminal": x.terminal})).collect::<Vec<_>>(),
            "transitions": s.transitions.iter().map(|x| json!({"from": x.from, "event": x.event, "to": x.to, "title": title_of(&x.event)})).collect::<Vec<_>>(),
        })
    });
    let mut v = json!({
        "name": t.name, "title": t.title, "plural": t.plural, "fields": fields,
        "title_field": t.title_field, "origin": origin,
    });
    if let Some(i) = &t.icon {
        v["icon"] = json!(i);
    }
    if let Some(s) = states {
        v["states"] = s;
    }
    (v, notes)
}
