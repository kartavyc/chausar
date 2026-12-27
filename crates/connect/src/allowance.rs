//! A monthly allowance for services that charge per call (Exa, Firecrawl, ...).
//!
//! The owner sets an amount per connection. It is saved as a standing permission that allows the
//! connector's spending tools up to that much in any 30 days, so the kernel counts it the way it
//! counts every other limit. Calls past it, calls whose price is not known in advance, and every
//! call when no allowance is set go to the owner as usual.

use chausar_kernel::rusqlite::params;
use chausar_kernel::{Ctx, Effect, Error, Money, Op, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::connection::{self, Connection};

const DAY: i64 = 86_400_000;

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct AllowanceSet {
    /// The connection.
    pub id: String,
    /// Most it may spend in any 30 days without asking. Leave out to remove the allowance.
    #[serde(default)]
    pub monthly: Option<Money>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Allowance {
    pub connection_id: String,
    /// Whether the service charges per call at all.
    pub priced: bool,
    /// The currency its prices are in, for setting an allowance.
    pub currency: Option<String>,
    pub monthly: Option<Money>,
    /// Spent inside the allowance in the last 30 days.
    pub used: Option<Money>,
    pub left: Option<Money>,
    /// The standing permission that holds it.
    pub policy_id: Option<String>,
}

fn policy_id(c: &Connection) -> Option<String> {
    c.config.get("allowance_policy_id").and_then(Value::as_str).map(str::to_string)
}

/// The service has calls that spend money, priced or not.
pub fn priced(m: &crate::manifest::Manifest) -> bool {
    m.verbs.iter().any(|v| v.price.is_some() || v.effect == Effect::Spend)
}

/// What the allowance on this connection is and how much of it is used.
pub fn get(ctx: &Ctx, c: &Connection) -> Result<Allowance> {
    let hub = crate::poll::hub(ctx)?;
    let (_, m) = hub.connector(&c.connector)?;
    let pid = policy_id(c);
    let mut out = Allowance {
        connection_id: c.id.clone(),
        priced: priced(&m),
        currency: m.verbs.iter().find_map(|v| v.price.as_ref().map(|p| p.currency.clone())),
        monthly: None,
        used: None,
        left: None,
        policy_id: None,
    };
    let Some(pid) = pid else { return Ok(out) };
    let (limits, now): (Option<String>, i64) = ctx.read(|db| {
        let l =
            db.query_row("SELECT limits FROM policies WHERE id=?", [&pid], |r| r.get::<_, String>(0)).ok();
        Ok((l, ctx.k.clock().now()))
    })?;
    let Some(limits) = limits else { return Ok(out) };
    let l: Value = serde_json::from_str(&limits)?;
    let Some(monthly) = l.get("max_per_month").and_then(|v| serde_json::from_value::<Money>(v.clone()).ok())
    else {
        return Ok(out);
    };
    let used: i64 = ctx.read(|db| {
        Ok(db.query_row(
            "SELECT coalesce(sum(amount_minor),0) FROM policy_uses WHERE policy_id=? AND at>? AND currency=?",
            params![pid, now - 30 * DAY, monthly.currency],
            |r| r.get(0),
        )?)
    })?;
    let cur = monthly.currency.clone();
    out.left = Some(Money { minor: (monthly.minor - used).max(0), currency: cur.clone() });
    out.used = Some(Money { minor: used, currency: cur });
    out.monthly = Some(monthly);
    out.policy_id = Some(pid);
    Ok(out)
}

/// "US$4.20 left of US$5.00 this month", for the approval.
pub fn words(a: &Allowance) -> Option<String> {
    match (&a.left, &a.monthly) {
        (Some(l), Some(m)) => Some(format!("{} left of {} this month", l.display(), m.display())),
        _ => None,
    }
}

async fn set(ctx: &Ctx, i: AllowanceSet) -> Result<Allowance> {
    let ws = ctx.workspace()?.to_string();
    let c = ctx.read(|db| connection::get(db, &ws, &i.id))?;
    let hub = crate::poll::hub(ctx)?;
    let (_, m) = hub.connector(&c.connector)?;
    if !priced(&m) {
        return Err(Error::invalid(format!(
            "{} does not charge per call, so it needs no allowance.",
            m.name
        )));
    }
    let existing = policy_id(&c);
    let pid = match &i.monthly {
        None => {
            if let Some(p) = &existing {
                ctx.call("permissions.remove", json!({ "id": p })).await.ok();
            }
            None
        }
        Some(money) => {
            if money.minor <= 0 {
                return Err(Error::invalid(
                    "An allowance must be more than nothing. Leave it out to remove it.",
                ));
            }
            let policy = json!({
                "title": format!("{} allowance: up to {} a month", m.name, money.display()),
                "rule": "allow",
                "scope": { "tools": [format!("{}.*", m.id)], "connectors": [m.id], "effects": ["spend"] },
                "limits": { "max_per_month": money },
            });
            let mut input = json!({ "policy": policy });
            if let Some(p) = &existing {
                input["id"] = json!(p);
            }
            let saved = ctx.call("permissions.save", input).await?;
            saved.get("id").and_then(Value::as_str).map(str::to_string)
        }
    };
    ctx.write(|tx| {
        let mut config = c.config.clone();
        match &pid {
            Some(p) => config["allowance_policy_id"] = json!(p),
            None => {
                if let Some(o) = config.as_object_mut() {
                    o.remove("allowance_policy_id");
                }
            }
        }
        tx.execute(
            "UPDATE connections SET config=?, updated_at=? WHERE id=?",
            params![config.to_string(), tx.now, c.id],
        )?;
        Ok(())
    })?;
    let c = ctx.read(|db| connection::get(db, &ws, &i.id))?;
    get(ctx, &c)
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(Effect::Admin, "connections.allowance_set", "Set a monthly allowance")
            .describe("For a service that charges per call: how much it may spend in any 30 days without asking. Past it, or for calls whose price is not known in advance, the owner is asked. Leave monthly out to remove it.")
            .ui_only(),
        |c: Ctx, i: AllowanceSet| async move { set(&c, i).await },
    );
    s.ops.add(
        Op::read("connections.allowance", "How much of an allowance is used"),
        |c: Ctx, i: chausar_kernel::ById| async move {
            let ws = c.workspace()?.to_string();
            let conn = c.read(|db| connection::get(db, &ws, &i.id))?;
            get(&c, &conn)
        },
    );
}
