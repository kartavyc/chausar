//! A host-wide ceiling is an additional refusal, never an allowance. The
//! authoritative check and the reservation share the receipt's write transaction.

use crate::{
    Code, Ctx, Effect, Empty, Error, Money, Ms, Op, Result, Setup, Tx, base, money::MAX_MINOR, new_id,
};
use chrono::{Datelike, Days, TimeZone};
use chrono_tz::Tz;
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub(crate) const KEY: &str = "account:spending_limit";

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum SpendingPeriod {
    Day,
    Week,
    Month,
    None,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SpendingLimit {
    amount: Money,
    period: SpendingPeriod,
    timezone: String,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    revision: String,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    limit: Option<SpendingLimit>,
    // A sequence, not a timestamp. Two writes can share a millisecond.
    starts_after: i64,
}

#[derive(Serialize, JsonSchema)]
struct SpendingStatus {
    workspace_id: String,
    revision: String,
    limit: Option<SpendingLimit>,
    spent: Option<Money>,
    reserved: Option<Money>,
    remaining: Option<Money>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetSpendingLimit {
    workspace_id: String,
    revision: String,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    limit: Option<SpendingLimit>,
}

fn supported(m: &Money) -> bool {
    (0..=MAX_MINOR).contains(&m.minor)
        && matches!(
            m.currency.as_str(),
            "INR" | "USD" | "EUR" | "GBP" | "ILS" | "CAD" | "AUD" | "JPY" | "KWD"
        )
}

impl SpendingLimit {
    fn zone(&self) -> Result<Tz> {
        if !supported(&self.amount) || self.amount.minor == 0 {
            return Err(Error::invalid("Choose a supported currency and a positive spending limit."));
        }
        self.timezone.parse().map_err(|_| Error::invalid("Choose a valid time zone."))
    }

    fn start(&self, now: Ms) -> Result<Ms> {
        let zone = self.zone()?;
        let invalid = || Error::internal("Cannot determine the start of the spending period.");
        let today = zone.timestamp_millis_opt(now).single().ok_or_else(invalid)?.date_naive();
        let days = match self.period {
            SpendingPeriod::Day => 0,
            SpendingPeriod::Week => today.weekday().num_days_from_monday(),
            SpendingPeriod::Month => today.day0(),
            SpendingPeriod::None => return Ok(Ms::MIN),
        };
        let first = today.checked_sub_days(Days::new(days.into())).ok_or_else(invalid)?;
        let midnight = first.and_hms_opt(0, 0, 0).ok_or_else(invalid)?;
        // Some zones skip or repeat midnight. Take the first instant in the
        // new period, including when the first calendar date was skipped.
        (0..=1440)
            .find_map(|m| zone.from_local_datetime(&(midnight + chrono::Duration::minutes(m))).earliest())
            .map(|t| t.timestamp_millis())
            .ok_or_else(invalid)
    }
}

impl Saved {
    fn load(db: &Connection) -> Result<Self> {
        match base::setting(db, KEY)? {
            None => Ok(Self::default()),
            Some(value) => Ok(serde_json::from_value(value)?),
        }
    }

    fn revision(&self, ws: &str) -> String {
        format!("{ws}:{}", self.revision)
    }

    fn totals(&self, db: &Connection, limit: &SpendingLimit, now: Ms) -> Result<(i64, i64)> {
        // A press counts even if the merchant later declines it. A missing
        // receipt (a departed workspace) cannot prove a payment failed.
        let (spent, reserved): (i64, i64) = db.query_row(
            "SELECT coalesce(sum(p.minor) FILTER (WHERE r.state='confirmed' OR r.id IS NULL),0),
                    coalesce(sum(p.minor) FILTER (WHERE r.state NOT IN ('confirmed','failed','not_done')),0)
             FROM account_payments p LEFT JOIN receipts r ON r.id=p.receipt_id
             WHERE p.currency=? AND p.at>=? AND p.id>?",
            params![limit.amount.currency, limit.start(now)?, self.starts_after],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok((spent, reserved))
    }

    fn status(self, db: &Connection, ws: &str, now: Ms) -> Result<SpendingStatus> {
        let mut status = SpendingStatus {
            workspace_id: ws.to_string(),
            revision: self.revision(ws),
            limit: None,
            spent: None,
            reserved: None,
            remaining: None,
        };
        if let Some(limit) = &self.limit {
            let (spent, reserved) = self.totals(db, limit, now)?;
            let amount = |minor| Money::new(minor, &limit.amount.currency);
            status.spent = Some(amount(spent)?);
            status.reserved = Some(amount(reserved)?);
            status.remaining =
                Some(amount(limit.amount.minor.saturating_sub(spent).saturating_sub(reserved).max(0))?);
        }
        status.limit = self.limit;
        Ok(status)
    }
}

/// Derived by a payment adapter, never deserialized from an operation's input.
/// A web quote can block a press but must never populate Facts.amount.
#[derive(Clone, Debug)]
pub struct Payment {
    pub amount: Option<Money>,
    /// A connector may already have a receipt. Browser keys depend on a future approval.
    pub key: Option<String>,
}

impl Payment {
    pub(super) fn preview(&self, db: &Connection, now: Ms, ws: &str, tool: &str) -> Result<()> {
        if let Some(key) = &self.key
            && db.query_row(
                "SELECT EXISTS(SELECT 1 FROM receipts WHERE coalesce(workspace_id,'')=? AND tool=? AND key=?
                 AND state IN ('confirmed','sending','uncertain'))",
                params![ws, tool, key],
                |r| r.get::<_, bool>(0),
            )?
        {
            // Existing authority checks still run. The receipt path below
            // returns the saved result, or refuses to repeat an open attempt.
            return Ok(());
        }
        self.check(db, now)
    }

    fn check(&self, db: &Connection, now: Ms) -> Result<()> {
        let saved = Saved::load(db)?;
        let Some(limit) = &saved.limit else { return Ok(()) };
        let Some(amount) =
            self.amount.as_ref().filter(|a| supported(a) && a.currency == limit.amount.currency)
        else {
            return Err(Error::new(
                Code::BudgetExceeded,
                "This payment needs a clear total in the spending limit currency.",
            )
            .recovery("Check the total and currency with the owner."));
        };
        let (spent, reserved) = saved.totals(db, limit, now)?;
        if spent.saturating_add(reserved).saturating_add(amount.minor) > limit.amount.minor {
            return Err(Error::new(
                Code::BudgetExceeded,
                "This payment would exceed the account spending limit.",
            )
            .recovery("Ask the owner to check the spending limit and pending payments."));
        }
        Ok(())
    }

    pub(crate) fn reserve(&self, tx: &Tx, receipt: &str) -> Result<()> {
        self.check(tx, tx.now)?;
        if let Some(m) = self.amount.as_ref().filter(|m| supported(m)) {
            tx.execute(
                "INSERT INTO account_payments(receipt_id,at,currency,minor) VALUES(?,?,?,?)",
                params![receipt, tx.now, m.currency, m.minor],
            )?;
        }
        Ok(())
    }
}

fn owner(c: &Ctx) -> Result<&str> {
    if !c.is_host_owner() || c.is_local_script() || c.approval().is_some() || c.model_request().is_some() {
        return Err(Error::new(Code::Denied, "Only the owner can use this."));
    }
    c.workspace()
}

fn current(db: &Connection, ws: &str) -> Result<Saved> {
    if base::workspace(db, ws)?.state != base::WorkspaceState::Active {
        return Err(Error::not_found("workspace", ws));
    }
    Saved::load(db)
}

pub(crate) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("permissions.spending_limit", "See the account spending limit").ui_only().owner_only(),
        |c: Ctx, _: Empty| async move {
            let ws = owner(&c)?;
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                current(&snapshot, ws)?.status(&snapshot, ws, c.k.now())
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "permissions.set_spending_limit", "Change the account spending limit")
            .ui_only()
            .owner_only(),
        |c: Ctx, mut i: SetSpendingLimit| async move {
            let ws = owner(&c)?;
            c.write(|tx| {
                let mut saved = current(tx, ws)?;
                if i.workspace_id != ws || i.revision != saved.revision(ws) {
                    return Err(Error::conflict("The spending limit changed. Reload it before saving."));
                }
                if let Some(limit) = &mut i.limit {
                    // Intl accepts case variants of IANA identifiers. Persist the
                    // spelling used by the engine so retries see the same zone.
                    if let Some(zone) =
                        chrono_tz::TZ_VARIANTS.iter().find(|z| z.name().eq_ignore_ascii_case(&limit.timezone))
                    {
                        limit.timezone = zone.name().to_owned();
                    }
                    limit.zone()?;
                }
                if saved.limit != i.limit {
                    let never = |limit: &Option<SpendingLimit>| {
                        limit.as_ref().is_some_and(|l| l.period == SpendingPeriod::None)
                    };
                    if !never(&i.limit) {
                        saved.starts_after = 0;
                    } else if !never(&saved.limit) {
                        saved.starts_after =
                            tx.query_row("SELECT coalesce(max(id),0) FROM account_payments", [], |r| {
                                r.get(0)
                            })?;
                    }
                    saved.revision = new_id("spend");
                    saved.limit = i.limit;
                    base::set_setting(tx, KEY, &serde_json::to_value(&saved)?)?;
                }
                saved.status(tx, ws, tx.now)
            })
        },
    );
}
