//! The monthly money goal: exact paid, owed and goal amounts in one currency.

use crate::money::docs::text;
use crate::money::reports::{self, Figure, Period};
use crate::util;
use chausar_kernel::{Error, Ms, Result, Tx};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

// ---------- money goal ----------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct GoalSave {
    /// The amount to bring in each month, in minor units.
    pub monthly_minor: i64,
    #[serde(default)]
    pub currency: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "MoneyGoal")]
pub struct Goal {
    pub from: String,
    pub to: String,
    pub currency: String,
    /// None when no goal is set.
    pub goal_minor: Option<i64>,
    /// Received in the period, less refunds.
    pub paid: Figure,
    /// Still to be paid on invoices issued in the period.
    pub owed: Figure,
    /// What is left to reach the goal after paid and owed; never below zero.
    pub to_go_minor: i64,
}

pub fn goal_save(tx: &Tx, ws: &str, g: GoalSave) -> Result<Goal> {
    let place = util::place(tx, ws)?;
    let cur = g.currency.unwrap_or(place.currency).to_uppercase();
    chausar_kernel::Money::new(g.monthly_minor, &cur)?;
    if g.monthly_minor <= 0 {
        return Err(Error::invalid("A goal must be more than zero."));
    }
    tx.execute(
        "INSERT INTO money_goals(workspace_id, currency, monthly_minor, updated_at) VALUES(?,?,?,?)
         ON CONFLICT(workspace_id) DO UPDATE SET currency=excluded.currency, monthly_minor=excluded.monthly_minor, updated_at=excluded.updated_at",
        params![ws, cur, g.monthly_minor, tx.now],
    )?;
    goal(tx, ws, tx.now, &Period { from: None, to: None })
}

/// Exact paid, owed and goal amounts for this month (or a period), in the goal's currency.
pub fn goal(c: &Connection, ws: &str, now: Ms, p: &Period) -> Result<Goal> {
    let place = util::place(c, ws)?;
    let (from, to) = reports::period(&place, now, p)?;
    let set: Option<(String, i64)> = c
        .query_row("SELECT currency, monthly_minor FROM money_goals WHERE workspace_id=?", [ws], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .optional()?;
    let cur = set.as_ref().map_or(place.currency.clone(), |s| s.0.clone());
    let s = reports::summary(c, ws, now, &Period { from: Some(from.clone()), to: Some(to.clone()) })?;
    let empty = || Figure { minor: 0, currency: cur.clone(), ids: vec![] };
    let mut paid = s.received.get(&cur).cloned().unwrap_or_else(empty);
    if let Some(r) = s.refunded.get(&cur) {
        paid.minor -= r.minor;
        paid.ids.extend(r.ids.iter().cloned());
    }
    let mut owed = empty();
    for i in reports::of_type(c, ws, "invoice", &["issued", "part_paid"], Some(("issue_date", &from, &to)))? {
        if text(&i.fields, "currency") == Some(cur.as_str()) {
            owed.minor += crate::money::docs::minor(&i.fields, "balance").max(0);
            owed.ids.push(i.id);
        }
    }
    let goal_minor = set.map(|s| s.1);
    let to_go = goal_minor.map_or(0, |g| (g - paid.minor - owed.minor).max(0));
    Ok(Goal { from, to, currency: cur, goal_minor, paid, owed, to_go_minor: to_go })
}
