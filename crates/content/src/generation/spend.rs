//! An estimate is permission to ask a provider, never a bill. A generation owns at most one
//! charge, even when a job is resumed or produces several assets.
use super::{GenKind, GenerateInput, Generation, GenerationState, Quote, get, review};
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{
    Actor, Code, Ctx, Effect, Empty, Error, Money, NewEvent, Op, Result, Setup, Tx, json_col,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ChargeSource {
    Provider,
    Owner,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct GenerationCharge {
    pub amount: Money,
    pub source: ChargeSource,
}

fn read_amount(v: &Value, currency: &str) -> Option<Money> {
    let value = match v {
        Value::Number(n) => n.to_string(),
        Value::String(text) => text.clone(),
        _ => return None,
    };
    // Reject fractional minor units, signs and ambiguous locale separators. A missing amount
    // is preferable to silently rounding an invoice or treating a credit as a charge.
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return None;
    }
    Money::parse(&value, currency).ok()
}

/// Accept only an explicit monetary total in the provider's metadata. No tokens, durations,
/// credits, arbitrary model output, implied currencies or costs calculated from list prices.
pub(super) fn reported(v: &Value) -> Option<Money> {
    // A response can include both estimated and final amounts. Only explicit final fields
    // outrank an estimate flag. Never use credits or per-token usage as an invoice.
    if let Some(cost) = v.get("actual_cost") {
        let currency = cost["currency"].as_str()?;
        if let Some(minor) = cost.get("minor") {
            return Money::new(i64::try_from(minor.as_u64()?).ok()?, currency).ok();
        }
        return read_amount(&cost["amount"], currency);
    }
    if let Some(usd) = v.get("actual_cost_usd") {
        return read_amount(usd, "USD");
    }
    for data in [v, &v["usage"]] {
        if ["estimate", "estimated", "is_estimate", "cost_estimated"]
            .iter()
            .any(|key| data.get(key).is_some_and(|flag| flag != false))
        {
            return None;
        }
    }
    let usd = v.get("cost_usd").or_else(|| v.pointer("/usage/cost_usd"))?;
    read_amount(usd, "USD")
}

pub(super) fn header(h: &reqwest::header::HeaderMap) -> Option<Money> {
    read_amount(&Value::String(h.get("x-billed-cost-usd")?.to_str().ok()?.into()), "USD")
}

pub(super) fn provider_charge(c: &Ctx, id: &str, amount: &Option<Money>) -> Result<()> {
    let Some(amount) = amount else { return Ok(()) };
    let ws = c.workspace()?;
    let charge = GenerationCharge { amount: amount.clone(), source: ChargeSource::Provider };
    c.write(|tx| {
        if tx.execute(
            "UPDATE content_generations SET charge=?, updated_at=?
             WHERE workspace_id=? AND id=? AND charge IS NULL",
            params![serde_json::to_string(&charge)?, tx.now, ws, id],
        )? > 0
        {
            changed(tx, ws, id)?;
        }
        Ok(())
    })
}

fn changed(tx: &Tx, ws: &str, id: &str) -> Result<()> {
    tx.emit(NewEvent::new(ws, "content", "generation_charge", id, json!({})))?;
    Ok(())
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RecordGenerationCharge {
    pub id: String,
    /// Major units, in decimal notation.
    pub amount: String,
    pub currency: String,
    /// When correcting a manual entry, include exactly what was displayed.
    pub previous: Option<Money>,
}

fn owner(c: &Ctx) -> Result<&str> {
    if !matches!(c.actor, Actor::Owner) {
        return Err(Error::new(Code::Denied, "Only the owner can change generation costs and limits."));
    }
    c.workspace()
}

fn manual(c: &Ctx, i: RecordGenerationCharge) -> Result<Generation> {
    let ws = owner(c)?;
    let amount = read_amount(&Value::String(i.amount.trim().into()), &i.currency)
        .ok_or_else(|| Error::invalid("Enter the exact amount and a three-letter currency code."))?;
    let charge = GenerationCharge { amount, source: ChargeSource::Owner };
    c.write(|tx| {
        let generation = get(tx, ws, &i.id)?;
        if !generation.quote.paid
            || matches!(
                generation.state,
                GenerationState::Queued
                    | GenerationState::Submitted
                    | GenerationState::Dispatching
                    | GenerationState::Stopping
            )
            || generation.charge.as_ref().is_some_and(|v| v.source == ChargeSource::Provider)
        {
            return Err(Error::invalid(
                "Only finished paid requests without a provider charge can be edited.",
            ));
        }
        if generation.charge.as_ref() == Some(&charge) {
            return Ok(generation);
        }
        if generation.charge.as_ref().map(|v| &v.amount) != i.previous.as_ref() {
            return Err(Error::conflict("The charge changed. Check the current amount first."));
        }
        tx.execute(
            "UPDATE content_generations SET charge=?,updated_at=? WHERE workspace_id=? AND id=?",
            params![serde_json::to_string(&charge)?, tx.now, ws, i.id],
        )?;
        changed(tx, ws, &i.id)?;
        get(tx, ws, &i.id)
    })
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct PaidGenerationLimit {
    /// Paid pictures and videos combined per agent or workflow run. Zero blocks them.
    pub units: u32,
    /// Omit to change only the picture and video limit.
    pub always_ask: Option<bool>,
    /// Required with always_ask. Use the revision shown by content.spend.
    pub revision: Option<String>,
}

fn limit(db: &Connection, ws: &str) -> Result<u32> {
    Ok(db
        .query_row("SELECT units FROM content_paid_limits WHERE workspace_id=?", [ws], |r| r.get(0))
        .optional()?
        .unwrap_or(8))
}

/// Count the requested outputs, including concurrent jobs still waiting to be dispatched.
/// An uncertain provider request may already cost money. Retries use the same generation row.
pub(super) fn reserve(tx: &Tx, ws: &str, run: Option<&str>, i: &GenerateInput, q: &Quote) -> Result<u32> {
    let Some(run) = run else { return Ok(0) };
    if !q.paid || !matches!(i.kind, GenKind::Image | GenKind::Video) {
        return Ok(0);
    }
    let units = i.count.unwrap_or(1);
    let used: i64 = tx.query_row(
        "SELECT COALESCE(SUM(paid_units),0) FROM content_generations WHERE workspace_id=? AND paid_run=?",
        params![ws, run],
        |r| r.get(0),
    )?;
    if used + i64::from(units) > i64::from(limit(tx, ws)?) {
        return Err(Error::new(
            Code::BudgetExceeded,
            "This request would exceed the paid picture and video limit for this run.",
        )
        .recovery("Check the limit in Content under Generations."));
    }
    Ok(units)
}

fn change_limit(c: &Ctx, i: PaidGenerationLimit) -> Result<PaidGenerationLimit> {
    let ws = owner(c)?;
    if i.units > 100 {
        return Err(Error::invalid("Choose a limit from 0 to 100."));
    }
    c.write(|tx| {
        if let Some(ask) = i.always_ask {
            review::change(tx, ws, limit(tx, ws)?, ask, i.revision.as_deref())?;
        }
        tx.execute(
            "INSERT INTO content_paid_limits(workspace_id,units) VALUES(?,?)
             ON CONFLICT(workspace_id) DO UPDATE SET units=excluded.units",
            params![ws, i.units],
        )?;
        tx.emit(NewEvent::new(ws, "content", "paid_limit", ws, json!({"units":i.units})))?;
        let (always_ask, revision) = review::current(tx, ws, i.units)?;
        Ok(PaidGenerationLimit { units: i.units, always_ask: Some(always_ask), revision: Some(revision) })
    })
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct GenerationSpend {
    pub actual: Vec<Money>,
    /// Finished requests awaiting a charge. These figures never enter actual spend.
    pub estimates: Vec<Money>,
    pub unpriced: usize,
    /// In progress or interrupted, without a confirmed charge.
    pub outstanding: usize,
    pub limit: u32,
    /// Extra owner review of all paid generation by agents and workflows.
    pub always_ask: bool,
    pub revision: String,
}

fn add(totals: &mut BTreeMap<String, Money>, amount: Money) -> Result<()> {
    if let Some(value) = totals.get_mut(&amount.currency) {
        *value = value.add(&amount)?;
    } else {
        totals.insert(amount.currency.clone(), amount);
    }
    Ok(())
}

pub(super) fn load(
    r: &chausar_kernel::rusqlite::Row,
) -> chausar_kernel::rusqlite::Result<Option<GenerationCharge>> {
    if matches!(r.get_ref("charge")?, chausar_kernel::rusqlite::types::ValueRef::Null) {
        Ok(None)
    } else {
        json_col(r, "charge").map(Some)
    }
}

fn report(c: &Ctx) -> Result<GenerationSpend> {
    let ws = c.workspace()?;
    c.read(|db| {
        let mut stmt =
            db.prepare("SELECT quote,charge,state FROM content_generations WHERE workspace_id=?")?;
        let mut rows = stmt.query([ws])?;
        let (mut actual, mut estimates) = (BTreeMap::new(), BTreeMap::new());
        let (mut unpriced, mut outstanding) = (0, 0);
        while let Some(r) = rows.next()? {
            let q: Quote = json_col(r, "quote")?;
            if !q.paid {
                continue;
            }
            if let Some(charge) = load(r)? {
                add(&mut actual, charge.amount)?;
            } else if r.get::<_, String>("state")? != "done" {
                outstanding += 1;
            } else if let Some(amount) = q.amount {
                add(&mut estimates, amount)?;
            } else {
                unpriced += 1;
            }
        }
        let limit = limit(db, ws)?;
        let (always_ask, revision) = review::current(db, ws, limit)?;
        Ok(GenerationSpend {
            actual: actual.into_values().collect(),
            estimates: estimates.into_values().collect(),
            unpriced,
            outstanding,
            limit,
            always_ask,
            revision,
        })
    })
}

pub fn register(s: &mut Setup) {
    let o = &mut s.ops;
    o.add(Op::read("content.spend", "Review generation costs"), |c: Ctx, _: Empty| async move { report(&c) });
    o.add(
        Op::new(Effect::Admin, "content.record_charge", "Record the amount on a generation receipt")
            .ui_only(),
        |c: Ctx, i: RecordGenerationCharge| async move { manual(&c, i) },
    );
    o.add(
        Op::new(Effect::Admin, "content.paid_limit", "Set paid media limits and approvals").ui_only(),
        |c: Ctx, i: PaidGenerationLimit| async move { change_limit(&c, i) },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ignore_estimated_ambiguous_or_fractional_charges() {
        for data in [
            json!({"usage":{"credits":7,"seconds":9}}),
            json!({"output":{"cost_usd":1}}),
            json!({"cost_usd":0.15,"estimated":true}),
            json!({"usage":{"is_estimate":true,"cost_usd":0.08}}),
            json!({"actual_cost":{"amount":"1.00"}}),
            json!({"actual_cost_usd":"0.009"}),
            json!({"actual_cost":{"minor":-100,"currency":"USD"}}),
        ] {
            assert_eq!(reported(&data), None, "{data}");
        }
        assert_eq!(
            reported(&json!({"actual_cost_usd":"0.14","estimate":true})),
            Some(Money::new(14, "USD").unwrap())
        );
        assert_eq!(
            reported(&json!({"actual_cost":{"minor":0,"currency":"INR"}})),
            Some(Money::new(0, "INR").unwrap())
        );
    }
}
