//! What a person reads before an offer is accepted, a payment changes its state, regular billing is
//! set up or run, a record's button is pressed, or the way records are kept changes. Each is read
//! from the records as they are, in the same pieces the operation itself uses.

use super::{amount, customer, field_money, lines, totals};
use crate::money::docs::{self, RecurringInput};
use crate::money::machines::PaymentMachine;
use crate::money::payments;
use crate::objects::{self, Fields, Object};
use crate::ops_money::{RecurringStep, Step, recurring_event, recurring_party, recurring_target};
use crate::types::{self, FieldDef, TypeDef, TypeSave};
use crate::{actions, insights, merge};
use chausar_kernel::op::parse;
use chausar_kernel::shown::{Shown, compared, input_in_words};
use chausar_kernel::{ById, Code, Ctx, Error, Machine, Result};
use rusqlite::Connection;
use serde_json::{Value, json};

fn named(c: &Connection, ws: &str, id: &str) -> String {
    objects::load(c, ws, id).map(|o| o.title).ok().filter(|t| !t.is_empty()).unwrap_or_else(|| id.to_string())
}
/// What another operation would show if it were asked for on its own, after its name.
async fn runs(c: &Ctx, op: &str, input: &Value) -> Result<Vec<Shown>> {
    let (spec, f) = c.facts(op, input).await?;
    if let Some(e) = f.unread {
        return Err(e);
    }
    let mut out = vec![Shown::new("What it does", format!("{} ({op})", spec.title))];
    out.extend(f.shown);
    Ok(out)
}
fn reason(i: &Step) -> Option<Shown> {
    i.reason.as_deref().filter(|r| !r.trim().is_empty()).map(|r| Shown::new("Reason", r))
}

// ---- money --------------------------------------------------------------------------------------

pub async fn offer_accept(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let i: ById = parse(v)?;
    let ws = c.workspace()?.to_string();
    c.read(|db| {
        let o = docs::load_typed(db, &ws, &i.id, "offer")?;
        let name = docs::text(&o.fields, "number").map_or_else(|| o.title.clone(), str::to_string);
        let mut out = vec![Shown::new("Offer", name), Shown::new("Customer", customer(db, &ws, &o.fields))];
        out.extend(lines(&o)?);
        out.extend(totals(&o));
        out.push(Shown::new(
            "After your yes",
            "The offer counts as accepted and an order opens at these prices. Nothing is sent or billed.",
        ));
        Ok(out)
    })
}
pub async fn payment_step(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let i: Step = parse(v)?;
    let ws = c.workspace()?.to_string();
    c.read(|db| {
        let p = docs::load_typed(db, &ws, &i.id, "payment")?;
        let cur = p.fields.get("amount").and_then(|a| a["currency"].as_str()).unwrap_or("INR").to_string();
        let from = p.state.as_deref().and_then(PaymentMachine::parse);
        let mut out = vec![Shown::new(
            "Payment",
            format!("{} from {}", field_money(&p.fields, "amount", &cur), customer(db, &ws, &p.fields)),
        )];
        out.extend(docs::text(&p.fields, "received_on").map(|d| Shown::new("Received", d)));
        for (inv, minor) in payments::allocations(&p) {
            out.push(Shown::new("Invoice", format!("{}, {}", named(db, &ws, &inv), amount(minor, &cur))));
        }
        out.extend(from.map(|s| Shown::new("It is now", PaymentMachine::explain(s))));
        out.push(match i.event.as_str() {
            "clear" => Shown::new("After your yes", "It counts as received, and settles its invoices."),
            "bounce" => Shown::new("After your yes", "It counts as not received. Its invoices stay unpaid."),
            "reverse" => Shown::new(
                "After your yes",
                "It counts as recorded by mistake, and its invoices are open again. Chausar moves no money.",
            ),
            other => return Err(Error::invalid(format!("A payment has no step \"{other}\"."))),
        });
        out.extend(reason(&i));
        Ok(out)
    })
}
/// A plan as it bills: for whom, each line with its tax, the total, how often and until when.
fn plan(db: &Connection, ws: &str, title: &str, f: &Fields) -> Result<Vec<Shown>> {
    let o = Object {
        id: String::new(),
        workspace_id: ws.into(),
        type_: "recurring_plan".into(),
        title: title.into(),
        fields: f.clone(),
        state: None,
        version: 0,
        created_at: 0,
        updated_at: 0,
        archived: false,
        origin: None,
        merged_into: None,
        links: None,
        lineage: None,
    };
    let mut out = vec![Shown::new("Plan", title), Shown::new("Customer", customer(db, ws, f))];
    out.extend(lines(&o)?);
    out.extend(totals(&o));
    out.push(match f.get("every").and_then(Value::as_str) {
        Some("quarter") => Shown::new("How often", "Every three months"),
        Some("year") => Shown::new("How often", "Every year"),
        _ => Shown::new("How often", "Every month"),
    });
    out.extend(f.get("day").and_then(Value::as_u64).map(|d| Shown::new("Day of the month", d.to_string())));
    out.extend(docs::text(f, "starts_on").map(|d| Shown::new("Starts on", d)));
    out.push(match docs::text(f, "ends_on") {
        Some(d) => Shown::new("Ends on", d),
        None => Shown::new("Ends on", "It is ended by hand"),
    });
    out.extend(f.get("due_days").and_then(Value::as_i64).map(|d| Shown::new("Days to pay", d.to_string())));
    out.extend(docs::text(f, "service").map(|s| Shown::new("Service", named(db, ws, s))));
    Ok(out)
}
pub async fn recurring_save(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let i: RecurringInput = parse(v)?;
    let ws = c.workspace()?.to_string();
    c.read(|db| {
        crate::crm::check_deny(
            &c,
            db,
            &ws,
            &["money.recurring_save"],
            Some(i.id.as_deref().unwrap_or(&i.customer)),
        )?;
        recurring_party(db, &ws, &i.customer)?;
        let mut out = plan(db, &ws, &i.title, &docs::recurring_fields(db, &ws, &i)?)?;
        if let Some(id) = &i.id {
            let was = recurring_target(db, &ws, id, i.version)?;
            out = compared(&plan(db, &ws, &was.title, &was.fields)?, out);
            out.extend(docs::text(&was.fields, "next_on").map(|d| Shown::new("Next draft", d)));
        }
        out.push(Shown::new(
            "After your yes",
            "A draft invoice is made each time. Nobody gets it until it is issued and sent.",
        ));
        Ok(out)
    })
}
pub async fn recurring_step(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let RecurringStep { step: i, version } = parse(v)?;
    let ws = c.workspace()?.to_string();
    c.read(|db| {
        crate::crm::check_deny(&c, db, &ws, &["money.recurring_step"], Some(&i.id))?;
        let p = recurring_target(db, &ws, &i.id, version)?;
        recurring_event(&p, &i.event)?;
        let mut out = plan(db, &ws, &p.title, &p.fields)?;
        out.push(match i.event.as_str() {
            "pause" => Shown::new("After your yes", "No drafts are made until it is resumed."),
            "resume" => Shown::new("After your yes", "Drafts are made again, missed ones included."),
            "end" => Shown::new("After your yes", "No more drafts are made, for good."),
            other => return Err(Error::invalid(format!("A plan has no step \"{other}\"."))),
        });
        if i.event == "resume" {
            let customer =
                docs::text(&p.fields, "customer").ok_or_else(|| Error::not_found("record", &i.id))?;
            recurring_party(db, &ws, customer)?;
            out.extend(docs::text(&p.fields, "next_on").map(|d| Shown::new("Next draft", d)));
        }
        out.extend(reason(&i));
        Ok(out)
    })
}
/// Every draft that would be made now.
pub async fn recurring_run(c: Ctx, _: Value) -> Result<Vec<Shown>> {
    let ws = c.workspace()?.to_string();
    let now = c.k.clock().now();
    c.read(|db| {
        let mut out = vec![];
        for p in docs::recurring_due(db, &ws, now)? {
            let total = field_money(&p.fields, "total", &docs::currency(&p));
            let day = docs::text(&p.fields, "next_on").unwrap_or_default();
            let who = customer(db, &ws, &p.fields);
            out.push(Shown::new("Draft invoice", format!("{}, {who}, {total}, for {day}", p.title)));
        }
        if out.is_empty() {
            out.push(Shown::new("Draft invoice", "None: no plan is due today."));
        }
        Ok(out)
    })
}

// ---- records ------------------------------------------------------------------------------------

/// Pressing a button on a record shows what its operation would show on its own.
pub async fn press(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let text = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    let extra = v.get("input").and_then(Value::as_object).cloned();
    let p = actions::press(&c, &text("id"), &text("action"), extra)?;
    let mut out =
        vec![Shown::new("Button", p.action.title.clone()), Shown::new("Record", p.object.title.clone())];
    out.extend(runs(&c, &p.action.op, &p.input).await?);
    Ok(out)
}
/// Taking a suggested step: why it was suggested, and what its operation would show on its own.
pub async fn suggestion(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let i: ById = parse(v)?;
    let (found, op, input) = insights::step(&c, &i.id).await?;
    let mut out = vec![Shown::new("Suggested because", found.title)];
    out.extend(runs(&c, &op, &input).await?);
    Ok(out)
}
/// One field in words: what it is called, its key and every setting it has.
fn field(f: &FieldDef) -> Result<String> {
    let mut v = serde_json::to_value(f)?;
    if let Some(m) = v.as_object_mut() {
        m.remove("title");
        m.remove("key");
    }
    let rest: Vec<String> =
        input_in_words(&v).into_iter().map(|s| format!("{}: {}", s.label, s.text)).collect();
    Ok(format!("{} ({}), {}", f.title, f.key, rest.join(", ")))
}
pub async fn type_save(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let i: TypeSave = parse(v)?;
    let ws = c.workspace()?.to_string();
    let old: Option<TypeDef> = c.read(|db| Ok(types::get(db, &ws, &i.name).ok()))?;
    let called = |t: &str, p: &str| format!("{t}, {p} ({})", i.name);
    let mut out = vec![match &old {
        Some(o) => Shown::change("Record type", called(&o.title, &o.plural), called(&i.title, &i.plural)),
        None => Shown::new("New record type", called(&i.title, &i.plural)),
    }];
    if i.agent_owned || old.as_ref().is_some_and(|o| o.schema_agent_id.is_some()) {
        out.push(Shown::new("Who can change the fields", "Only the creating agent and the workspace owner"));
    }
    let had = old.as_ref().map(|o| o.fields.as_slice()).unwrap_or_default();
    let mut same = 0;
    for f in &i.fields {
        let was = had.iter().find(|o| o.key == f.key).map(field).transpose()?;
        let now = field(f)?;
        match was {
            Some(w) if w == now => same += 1,
            w => out.push(Shown::change("Field", w.unwrap_or_default(), now)),
        }
    }
    for gone in had.iter().filter(|o| !i.fields.iter().any(|f| f.key == o.key)) {
        out.push(Shown::change("Field hidden, its values kept", field(gone)?, ""));
    }
    if same > 0 {
        out.push(Shown::new("Fields that stay as they are", same.to_string()));
    }
    let old_text = |f: fn(&TypeDef) -> Option<String>| old.as_ref().and_then(f).unwrap_or_default();
    for (was, now, label) in [
        (
            old_text(|o| Some(o.title_field.clone())),
            i.title_field.clone(),
            Shown::new("Named by the field", ""),
        ),
        (
            old_text(|o| o.managed_by.clone()),
            i.managed_by.clone().unwrap_or_default(),
            Shown::new("Kept by the module", ""),
        ),
        (
            old_text(|o| o.change_with.clone()),
            i.change_with.clone().unwrap_or_default(),
            Shown::new("Changed with", ""),
        ),
    ] {
        if was != now {
            out.push(Shown::change(label.label, was, now));
        }
    }
    let words = |s: &Option<types::StatesDef>| -> Result<String> {
        let Some(s) = s else { return Ok(String::new()) };
        let all = input_in_words(&serde_json::to_value(s)?);
        Ok(all.into_iter().map(|s| format!("{}: {}", s.label, s.text)).collect::<Vec<_>>().join("\n"))
    };
    let (was, now) = (words(&old.as_ref().and_then(|o| o.states.clone()))?, words(&i.states)?);
    if was != now {
        out.push(Shown::change("States", was, now));
    }
    let buttons = old.as_ref().map(|o| o.actions.as_slice()).unwrap_or_default();
    for a in actions::changed(old.as_ref(), &i.actions) {
        let spec = c.tool(&a.op).await?;
        let with: Vec<String> =
            input_in_words(&a.input).into_iter().map(|s| format!("{}: {}", s.label, s.text)).collect();
        let what = format!("\"{}\" runs {} ({}). {}", a.title, spec.title, a.op, with.join(", "));
        let was = buttons.iter().find(|b| b.name == a.name);
        let was = was.map(|b| format!("\"{}\" runs {}. {}", b.title, b.op, b.input)).unwrap_or_default();
        out.push(Shown::change("Button", was, what));
    }
    for b in buttons.iter().filter(|b| !i.actions.iter().any(|a| a.name == b.name)) {
        out.push(Shown::change("Button", format!("\"{}\" runs {}", b.title, b.op), ""));
    }
    Ok(out)
}
/// Undoing a merge: who comes back, and which records move back or stay because they changed.
pub async fn unmerge(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let i: ById = parse(v)?;
    let ws = c.workspace()?.to_string();
    c.read(|db| {
        let j = merge::journal(db, &ws, &i.id)?.filter(|j| j["old"] != true).ok_or_else(|| {
            Error::new(Code::NotAllowedNow, "This record was not merged, so there is nothing to undo.")
        })?;
        let into = named(db, &ws, j["into"].as_str().unwrap_or_default());
        let mut out = vec![
            Shown::new("Comes back as its own record", named(db, &ws, &i.id)),
            Shown::new("It was merged into", into),
        ];
        for m in j["moved"].as_array().into_iter().flatten() {
            let id = m["record"].as_str().unwrap_or_default();
            let Ok(p) = objects::load(db, &ws, id) else { continue };
            let whole = m["fields"].as_object().into_iter().flatten().all(|(k, ch)| {
                p.merged_into.is_none() && p.fields.get(k).cloned().unwrap_or(json!(null)) == ch["to"]
            });
            let name = m["title"].as_str().unwrap_or(id);
            out.push(match whole {
                true => Shown::new("Moves back with it", name),
                false => Shown::new("Stays, changed since the merge", name),
            });
        }
        Ok(out)
    })
}
