//! Whether a payment provider says a candidate paid. An entry in the books is the owner's own note:
//! it clears as soon as it is typed and proves nothing. A payment is confirmed only when three
//! records agree: the entry, the receipt of the payment link made here for this candidate, and what
//! the same provider account answers when it is asked. Anything missing or different goes to a person.

mod recovery;
mod reviews;

pub(crate) use recovery::recover;
use recovery::{PaymentConcern, lookup};

use crate::db::{all, changed, opt, set, setting};
use crate::{candidates, flags};
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Actor, Ctx, Money, Ms, Op, Result, Setup, Tx, json_col, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PaymentAsk {
    pub candidate_id: String,
    /// The id of the payment record, if there is one.
    pub payment_id: Option<String>,
}
const PAYMENT_PENDING: &str =
    "We haven't verified the current payment status. A team member will check with the payment provider.";
const PAYMENT_CONFIRMED: &str = "The payment provider confirmed this payment.";

#[derive(Debug, Serialize, JsonSchema)]
pub struct PaymentAnswer {
    pub confirmed: bool,
    pub status: PaymentFinding,
    pub text: String,
}

/// The payment link behind an entry, from the receipt of making it.
#[derive(PartialEq)]
struct Made {
    receipt: String,
    provider: String,
    account: String,
    link: String,
    /// Whom the link was made for: the candidate, or their record in Chausar.
    reference: String,
    amount: Money,
}
impl Made {
    /// One link proves one entry, so this is also what stops it being used twice.
    fn key(&self) -> String {
        format!("payment:{}:{}:{}", self.provider, self.account, self.link)
    }
}

/// What the provider confirmed, kept so it still stands after a restart.
#[derive(Debug, Serialize, Deserialize)]
struct Proof {
    candidate_id: String,
    payment_id: String,
    receipt_id: String,
    provider_payment_id: String,
    /// Existing Stripe proofs name the session. New ones pin its charge too.
    #[serde(default)]
    charge_id: Option<String>,
    amount: Money,
    at: Ms,
}

/// Only the most recent completed verification can contribute a current relation.
pub fn confirmed(c: &Connection, ws: &str, candidate: &str) -> Result<Vec<String>> {
    let mut ids = vec![];
    for row in reviews::rows(c, ws, Some(candidate), None)? {
        if row.status == PaymentFinding::Confirmed {
            ids.push(row.payment_id);
        }
    }
    Ok(ids)
}

/// The one payment link made here with this id, if its receipt says everything a check needs.
fn made(c: &Connection, ws: &str, link: &str) -> Result<Option<Made>> {
    let rows = all(
        c,
        "SELECT id, tool, request, response FROM receipts WHERE workspace_id=? AND state='confirmed' AND tool IN ('razorpay.create_link','stripe.create_link') AND json_extract(response,'$.id')=? LIMIT 2",
        [ws, link],
        |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        },
    )?;
    let [(receipt, tool, request, response)] = rows.as_slice() else { return Ok(None) };
    let (asked, got): (Value, Value) = (serde_json::from_str(request)?, serde_json::from_str(response)?);
    let text = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_string);
    let (Some(provider), Some(account), Some(reference), Some(amount)) = (
        tool.split_once('.').map(|t| t.0.to_string()),
        text(&got["account"]),
        text(&asked["reference"]),
        money(&asked["amount"]),
    ) else {
        return Ok(None);
    };
    Ok(Some(Made { receipt: receipt.clone(), provider, account, link: link.into(), reference, amount }))
}
fn money(v: &Value) -> Option<Money> {
    let m: Money = serde_json::from_value(v.clone()).ok()?;
    Money::new(m.minor, &m.currency.to_uppercase()).ok()
}

/// Check the local binding in the same snapshot as the decision. A second owner
/// can reverse or reassign the entry while the provider is answering.
fn behind(db: &Connection, ws: &str, candidate: &str, payment: &str) -> Result<Option<Made>> {
    let fields: Option<Value> = opt(
        db,
        "SELECT fields FROM objects WHERE workspace_id=? AND id=? AND type='payment'
         AND state='cleared' AND archived_at IS NULL AND merged_into IS NULL
         AND NOT EXISTS (SELECT 1 FROM object_changes h WHERE h.object_id=objects.id
             AND h.workspace_id=objects.workspace_id AND h.kind='forgotten')",
        [ws, payment],
        |r| json_col(r, "fields"),
    )?;
    let Some(f) = fields else { return Ok(None) };
    let (Some(link), Some(amount)) = (f["reference"].as_str(), money(&f["amount"])) else { return Ok(None) };
    if f["method"] != "payment_link" || amount.minor <= 0 {
        return Ok(None);
    }
    // An entry billed to a customer needs a reviewed connection to this
    // candidate. A matching amount, name or reference alone cannot assign it.
    if let Some(buyer) = f["customer"].as_str()
        && !crate::forget::reviewed_fee_parties(db, ws, &[candidate])?.iter().any(|id| id == buyer)
    {
        return Ok(None);
    }
    let Some(m) = made(db, ws, link)?.filter(|m| m.amount == amount) else { return Ok(None) };
    let record: Option<String> = opt(
        db,
        "SELECT id FROM objects WHERE workspace_id=? AND type='candidate' AND project_key=?
         AND origin='module:careers' AND archived_at IS NULL AND merged_into IS NULL",
        [ws, candidate],
        |r| r.get(0),
    )?;
    if m.reference != candidate && record.as_ref() != Some(&m.reference) {
        return Ok(None);
    }
    let elsewhere = opt(
        db,
        "SELECT 1 FROM object_links l JOIN objects o ON o.workspace_id=l.workspace_id
         AND (o.id=l.from_id AND l.to_id=?2 OR o.id=l.to_id AND l.from_id=?2)
         WHERE l.workspace_id=?1 AND o.type='candidate' AND o.id IS NOT ?3 LIMIT 1",
        params![ws, payment, record],
        |_| Ok(()),
    )?;
    Ok(elsewhere.is_none().then_some(m))
}

/// Observations of the provider, independent of the state of the local books.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PaymentFinding {
    Confirmed,
    Pending,
    Reversed,
    PartialRefund,
    Disputed,
    Unavailable,
    Disconnected,
    Mismatch,
    Unknown,
}

/// A new attempt supersedes any unfinished read. Keep both the original proof
/// and the last substantive provider response through outages and restarts.
#[derive(Serialize, Deserialize)]
struct Check {
    candidate_id: String,
    payment_id: String,
    receipt_id: String,
    // Only an unfinished lookup has an attempt. Older checks did not record
    // an account scope or restore history and need one fresh verification.
    attempt: Option<String>,
    scope: Option<String>,
    history: Option<String>,
    concern: Option<PaymentConcern>,
    status: PaymentFinding,
    at: Ms,
    last_confirmed_at: Option<Ms>,
    reversed_at: Option<Ms>,
    last_result: Option<PaymentFinding>,
    last_result_at: Option<Ms>,
}

fn key(candidate: &str, payment: &str) -> String {
    format!("payment_check:{candidate}:{payment}")
}

struct Answer {
    status: PaymentFinding,
    payment: Option<String>,
    charge: Option<String>,
}

fn interpret(s: &Value, m: &Made) -> Answer {
    use PaymentFinding::*;
    let unknown = |status| Answer { status, payment: None, charge: None };
    if s["id"] != m.link || s["account"] != m.account || s["test"] != false {
        return unknown(Mismatch);
    }
    // Stripe has no session metadata before checkout. It cannot identify a
    // previously verified payment if the session disappears.
    if s["settlement"] == "pending" && m.provider == "stripe" {
        return unknown(Pending);
    }
    if s["reference"] != m.reference || s["currency"] != m.amount.currency || s["amount"] != m.amount.minor {
        return unknown(Mismatch);
    }
    if s["settlement"] == "pending" {
        return unknown(Pending);
    }
    if s["settlement"] != "reversed" && (s["paid"] != true || s["amount_paid"] != m.amount.minor) {
        return unknown(Unknown);
    }
    let Some(id) = s["payment_id"].as_str().filter(|v| !v.trim().is_empty()) else {
        return unknown(Unknown);
    };
    let status = match s["settlement"].as_str() {
        Some("confirmed") => Confirmed,
        Some("reversed") => Reversed,
        Some("partial_refund") => PartialRefund,
        Some("disputed") => Disputed,
        _ => Unknown,
    };
    Answer { status, payment: Some(id.into()), charge: s["charge_id"].as_str().map(str::to_owned) }
}

fn answer(status: PaymentFinding) -> PaymentAnswer {
    let confirmed = status == PaymentFinding::Confirmed;
    PaymentAnswer {
        confirmed,
        status,
        text: if confirmed { PAYMENT_CONFIRMED } else { PAYMENT_PENDING }.into(),
    }
}

fn flag(tx: &Tx, ws: &str, candidate: &str, payment: Option<&str>) -> Result<()> {
    let name = candidates::name(tx, candidate)?;
    let key = payment.map_or_else(|| "payment_claim".into(), |id| format!("payment_claim:{id}"));
    flags::raise(
        tx,
        ws,
        Some(candidate),
        "money",
        &key,
        &format!("Check with the payment provider before confirming payment for {name}."),
    )
}

fn save(tx: &Tx, ws: &str, check: &Check) -> Result<()> {
    set(tx, ws, &key(&check.candidate_id, &check.payment_id), &serde_json::to_value(check)?)?;
    changed(tx, ws, "careers_candidates", &check.candidate_id, "payment")
}

fn begin(tx: &Tx, ws: &str, candidate: &str, payment: Option<&str>) -> Result<Option<(Made, Check)>> {
    use PaymentFinding::*;
    if candidates::name(tx, candidate)? == "Erased" {
        return Ok(None);
    }
    let Some(payment) = payment else {
        flag(tx, ws, candidate, None)?;
        return Ok(None);
    };
    if opt(tx, "SELECT 1 FROM sqlite_schema WHERE type='table' AND name='objects'", [], |_| Ok(()))?.is_none()
    {
        flag(tx, ws, candidate, None)?;
        return Ok(None);
    }
    let previous = setting::<Check>(tx, ws, &key(candidate, payment))?;
    let Some(m) = behind(tx, ws, candidate, payment)? else {
        if let Some(mut old) = previous {
            old.attempt = None;
            old.concern = None;
            old.status = Mismatch;
            old.at = tx.now;
            save(tx, ws, &old)?;
            flag(tx, ws, candidate, Some(payment))?;
        } else {
            flag(tx, ws, candidate, None)?;
        }
        return Ok(None);
    };
    let proof = setting::<Proof>(tx, ws, &m.key())?;
    if proof.as_ref().is_some_and(|p| !p.matches(candidate, payment, &m))
        || previous.as_ref().is_some_and(|p| p.receipt_id != m.receipt)
    {
        flag(tx, ws, candidate, Some(payment))?;
        return Ok(None);
    }
    let mut check = previous.unwrap_or_else(|| Check {
        candidate_id: candidate.into(),
        payment_id: payment.into(),
        receipt_id: m.receipt.clone(),
        attempt: None,
        history: None,
        scope: None,
        concern: None,
        status: Unknown,
        at: tx.now,
        last_confirmed_at: proof.as_ref().map(|p| p.at),
        reversed_at: None,
        last_result: None,
        last_result_at: None,
    });
    check.attempt = Some(new_id("check"));
    check.history = Some(recovery::history(tx)?);
    check.concern = None;
    check.status = Unknown;
    check.at = tx.now;
    save(tx, ws, &check)?;
    Ok(Some((m, check)))
}

impl Proof {
    fn matches(&self, candidate: &str, payment: &str, m: &Made) -> bool {
        self.candidate_id == candidate
            && self.payment_id == payment
            && self.receipt_id == m.receipt
            && self.amount == m.amount
    }
}

fn finish(
    c: &Ctx,
    tx: &Tx,
    m: &Made,
    mut check: Check,
    connection: Option<(recovery::Account, String)>,
    result: Answer,
) -> Result<PaymentAnswer> {
    use PaymentFinding::*;
    let ws = c.workspace()?;
    let candidate = &check.candidate_id;
    let payment = &check.payment_id;
    let latest = setting::<Check>(tx, ws, &key(candidate, payment))?;
    if latest.is_none_or(|p| p.attempt != check.attempt) || candidates::name(tx, candidate)? == "Erased" {
        // Neither a late response nor a response after erasure can write anything.
        return Ok(answer(Unknown));
    }
    let proof = setting::<Proof>(tx, ws, &m.key())?;
    check.attempt = None;
    check.status = if behind(tx, ws, candidate, payment)?.as_ref() != Some(m) {
        Mismatch
    } else if check.history.as_ref() != Some(&recovery::history(tx)?) {
        check.concern = Some(PaymentConcern::Restored);
        Unknown
    } else if connection.is_none() || lookup(c, tx, m)? != connection {
        Disconnected
    } else if result.status == Confirmed && recovery::reused(tx, ws, m, &result)? {
        check.concern = Some(PaymentConcern::Duplicate);
        Mismatch
    } else if let Some(p) = &proof {
        if !p.matches(candidate, payment, m)
            || result.payment.as_ref().is_some_and(|id| id != &p.provider_payment_id)
            || p.charge_id.as_ref().zip(result.charge.as_ref()).is_some_and(|(a, b)| a != b)
        {
            Mismatch
        } else if result.status == Pending && m.provider == "stripe" {
            Unknown
        } else {
            result.status
        }
    } else {
        result.status
    };
    check.at = tx.now;
    if matches!(check.status, Confirmed | Reversed | PartialRefund | Disputed | Pending) {
        check.last_result = Some(check.status);
        check.last_result_at = Some(tx.now);
    }
    if check.status == Reversed {
        check.reversed_at = Some(tx.now);
    }
    if check.status == Confirmed {
        check.scope = connection.map(|(a, _)| a.scope);
        if proof.as_ref().is_none_or(|p| p.charge_id.is_none() && result.charge.is_some()) {
            let p = Proof {
                candidate_id: candidate.clone(),
                payment_id: payment.clone(),
                receipt_id: m.receipt.clone(),
                charge_id: result.charge,
                provider_payment_id: result.payment.expect("a confirmation names its payment"),
                amount: m.amount.clone(),
                at: proof.map_or(tx.now, |p| p.at),
            };
            set(tx, ws, &m.key(), &serde_json::to_value(p)?)?;
        }
        check.last_confirmed_at = Some(tx.now);
        flags::clear_key(
            tx,
            ws,
            &format!("{candidate}:money:payment_claim:{payment}"),
            "the payment provider confirmed it",
        )?;
    } else {
        flag(tx, ws, candidate, Some(payment))?;
    }
    save(tx, ws, &check)?;
    Ok(answer(check.status))
}

async fn check(c: &Ctx, i: &PaymentAsk) -> Result<PaymentAnswer> {
    crate::access::check(c, &i.candidate_id, "careers.payment_check")?;
    let ws = c.workspace()?;
    let Some((m, attempt)) = c.write(|tx| begin(tx, ws, &i.candidate_id, i.payment_id.as_deref()))? else {
        return Ok(answer(PaymentFinding::Mismatch));
    };
    // Fixed, read-only status lookup. The account and link come from our own receipt.
    let connection = c.read(|db| lookup(c, db, &m))?;
    let result = if let Some((a, _)) = &connection {
        let sys = c.clone().with_actor(Actor::system("careers"));
        let args = json!({"id": m.link, "connection_id": a.id, "verify": true});
        match sys.call(&format!("{}.link_status", m.provider), args).await {
            Ok(s) => interpret(&s, &m),
            Err(_) => Answer { status: PaymentFinding::Unavailable, payment: None, charge: None },
        }
    } else {
        Answer { status: PaymentFinding::Disconnected, payment: None, charge: None }
    };
    c.write(|tx| finish(c, tx, &m, attempt, connection, result))
}

pub fn register(s: &mut Setup) {
    reviews::register(s);
    s.subscribe("careers.payment_access", &["connections"], recovery::Watch);
    s.ops.add(
        Op::write("careers.payment_check", "Ask the team to verify a candidate's payment").describe(
            "Check the existing payment with the original provider account again. Only a matching entry, receipt and provider payment can confirm it. Never create a payment or change the books. If unconfirmed, refer it to the owner.",
        ),
        |c: Ctx, i: PaymentAsk| async move { check(&c, &i).await },
    );
}
