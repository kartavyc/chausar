//! Rollup fields: totals over the records that point at a record, such as what has been paid
//! on an invoice. Kept in code whenever one of those records changes, so nothing a model writes
//! ever stands in for them, and queries and dashboards read them like any field.

use super::{Parsed, installed};
use crate::format::{Field, Playbook};
use crate::live::plain;
use chausar_kernel::{Actor, Ctx, Event, Kernel, Result, Setup, Subscriber};
use serde_json::{Value, json};
use std::sync::Arc;

pub const CURSOR: &str = "market.rollups";

/// A field of `owner_type` that totals records of another type.
pub struct Target<'a> {
    pub owner_type: &'a str,
    pub field: &'a Field,
}

/// Every rollup field that totals records of `from`.
pub fn targets<'a>(pb: &'a Playbook, from: &str) -> Vec<Target<'a>> {
    pb.objects
        .types
        .iter()
        .flat_map(|t| t.fields.iter().map(move |f| (t, f)))
        .filter(|(_, f)| f.rollup.as_ref().is_some_and(|r| r.from == from))
        .map(|(t, f)| Target { owner_type: &t.name, field: f })
        .collect()
}

/// Work the total out again for one record and store it if it changed.
pub async fn recompute(c: &Ctx, pb: &Playbook, t: &Target<'_>, target_id: &str) -> Result<()> {
    let Some(r) = &t.field.rollup else { return Ok(()) };
    let mut wh = vec![json!({"field": r.via, "op": "eq", "value": target_id})];
    if !r.states.is_empty() {
        wh.push(json!({"field": "state", "op": "in", "value": r.states}));
    }
    let mut m = json!({"fn": r.func, "as": "v"});
    if let Some(f) = &r.field {
        m["field"] = json!(f);
    }
    let out = c.call("objects.query", json!({"type": r.from, "where": wh, "measures": [m]})).await?;
    let raw = out.pointer("/groups/0/measures/v").cloned().unwrap_or(Value::Null);
    let currency = pb.manifest.currency.clone().unwrap_or_else(|| "INR".into());
    let value = match raw {
        // Money sums come per currency. A playbook keeps one: a total that mixes currencies, or
        // is in another one, is not written, and the owner is told.
        Value::Array(a) => match super::money_in(&Value::Array(a.clone()), &currency) {
            Ok(_) => a.first().cloned().unwrap_or(json!({"minor": 0, "currency": currency})),
            Err(why) => {
                let title = c
                    .call("objects.get", json!({"id": target_id}))
                    .await
                    .ok()
                    .and_then(|o| o["title"].as_str().map(str::to_string))
                    .unwrap_or_else(|| target_id.to_string());
                super::raise(c, json!({
                    "kind": "playbook_total", "key": format!("rollup:{target_id}:{}", t.field.name), "fingerprint": why,
                    "title": format!("{} on {title} cannot be totalled", t.field.title),
                    "body": format!("The records it adds up hold {why}. The total was left as it was. Correct the currency on the record that is wrong; the total is worked out again by itself."),
                    "severity": "high", "evidence": [target_id],
                })).await?;
                return Ok(());
            }
        },
        Value::Null if r.func == "count" => json!(0),
        Value::Null if is_money(pb, &r.from, r.field.as_deref()) => json!({"minor": 0, "currency": currency}),
        v => v,
    };
    let now = c.call("objects.get", json!({"id": target_id})).await?;
    let had = now.pointer(&format!("/fields/{}", t.field.name)).cloned().unwrap_or(Value::Null);
    if plain(&had) == plain(&value) {
        return Ok(());
    }
    c.call("objects.update", json!({"id": target_id, "fields": {t.field.name.clone(): value}})).await?;
    Ok(())
}

fn is_money(pb: &Playbook, ty: &str, field: Option<&str>) -> bool {
    let Some(f) = field else { return false };
    pb.objects
        .types
        .iter()
        .find(|t| t.name == ty)
        .and_then(|t| t.fields.iter().find(|x| x.name == f))
        .is_some_and(|x| x.kind == "money")
}

struct Listener(Arc<Parsed>);

#[async_trait::async_trait]
impl Subscriber for Listener {
    async fn on_event(&self, k: &Kernel, e: &Event) -> Result<()> {
        let Some(ws) = e.workspace_id.as_deref() else { return Ok(()) };
        if e.topic != "objects"
            || !matches!(e.kind.as_str(), "created" | "updated" | "state" | "archived" | "restored")
        {
            return Ok(());
        }
        let Some(ty) = e.data.get("type").and_then(Value::as_str) else { return Ok(()) };
        let c = k.ctx(Actor::system("market"), Some(ws));
        for inst in installed(&c)? {
            let Some(pb) = self.0.get(&inst) else { continue };
            let ts = targets(&pb, ty);
            if ts.is_empty() {
                continue;
            }
            let row = c.call("objects.get", json!({"id": e.entity_id})).await?;
            // When a record is moved from one target to another (a payment put against another
            // invoice), the one it left is totalled again too.
            let last = if e.kind == "updated" {
                c.call("objects.history", json!({"id": e.entity_id}))
                    .await
                    .ok()
                    .and_then(|h| h.as_array().and_then(|a| a.first().cloned()))
            } else {
                None
            };
            for t in &ts {
                let via = t.field.rollup.as_ref().map(|r| r.via.as_str()).unwrap_or_default();
                if let Some(target) = row.pointer(&format!("/fields/{via}")).and_then(Value::as_str) {
                    recompute(&c, &pb, t, target).await?;
                }
                let left = last
                    .as_ref()
                    .and_then(|h| h.pointer(&format!("/changes/{via}/from")))
                    .and_then(Value::as_str);
                if let Some(old) = left
                    .filter(|o| Some(*o) != row.pointer(&format!("/fields/{via}")).and_then(Value::as_str))
                {
                    recompute(&c, &pb, t, old).await?;
                }
            }
        }
        Ok(())
    }
}

pub fn register(s: &mut Setup, parsed: Arc<Parsed>) {
    s.subscribe(CURSOR, &["objects"], Listener(parsed));
}
