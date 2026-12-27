//! Whether a payment provider says a candidate paid. An entry in the books is the owner's own note:
//! it clears as soon as it is typed and proves nothing. A payment is confirmed only when three
//! records agree: the entry, the receipt of the payment link made here for this candidate, and what
//! the same provider account answers when it is asked. Anything missing or different goes to a person.

use crate::db::{all, changed, maybe, set, setting};
use crate::{candidates, flags, project};
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Actor, Code, Ctx, Money, Ms, Op, Result, Setup};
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
    "We haven't verified this payment yet. A team member will check with the payment provider.";
const PAYMENT_CONFIRMED: &str = "The payment provider confirmed this payment.";

#[derive(Debug, Serialize, JsonSchema)]
pub struct PaymentAnswer {
    pub confirmed: bool,
    pub text: String,
}

/// The payment link behind an entry, from the receipt of making it.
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
    amount: Money,
    at: Ms,
}

/// Entries of this candidate the provider confirmed. The receipt must be here too: a proof that came
/// with a copied workspace says nothing about an account of this one.
pub fn confirmed(c: &Connection, ws: &str, candidate: &str) -> Result<Vec<String>> {
    crate::db::strings(
        c,
        "SELECT json_extract(s.value,'$.payment_id') FROM careers_settings s JOIN receipts r ON r.id=json_extract(s.value,'$.receipt_id') AND r.workspace_id=s.workspace_id AND r.state='confirmed' WHERE s.workspace_id=? AND s.key GLOB 'payment:*' AND json_extract(s.value,'$.candidate_id')=? ORDER BY 1",
        [ws, candidate],
    )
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

/// The link the entry names, when the entry is this candidate's and says the same amount.
async fn behind(c: &Ctx, ws: &str, candidate: &str, payment: &str) -> Result<Option<Made>> {
    let p = match maybe(c, "objects.get", json!({"id": payment, "links": true})).await {
        Ok(Some(p)) => p,
        Ok(None) => return Ok(None),
        Err(e) if e.code == Code::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let f = &p["fields"];
    let (Some(link), Some(amount)) = (f["reference"].as_str(), money(&f["amount"])) else { return Ok(None) };
    if p["type"] != "payment" || p["state"] != "cleared" || f["method"] != "payment_link" {
        return Ok(None);
    }
    let Some(m) = c.read(|db| made(db, ws, link))?.filter(|m| m.amount == amount) else { return Ok(None) };
    let record = project::record(c, candidate).await?;
    let theirs = |id: &str| id == candidate || record.as_deref() == Some(id);
    let elsewhere = p["links"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|l| l["type"] == "candidate" && !l["id"].as_str().is_some_and(theirs));
    Ok((theirs(&m.reference) && !elsewhere).then_some(m))
}

/// Ask the account that made the link. Gives the provider's id for the payment when every detail is
/// the same and real money moved.
async fn paid(c: &Ctx, ws: &str, m: &Made) -> Result<Option<String>> {
    let accounts = c.read(|db| chausar_connect::connection::list(db, ws, Some(&m.provider)))?;
    let Some(row) = accounts.into_iter().find(|a| {
        chausar_connect::connection::works(a)
            && !a.orphaned
            && a.account.as_ref().is_some_and(|w| w.id == m.account)
    }) else {
        return Ok(None);
    };
    let s = c
        .call(&format!("{}.link_status", m.provider), json!({"id": m.link, "connection_id": row.id}))
        .await?;
    let same = s["id"] == m.link.as_str()
        && s["account"] == m.account.as_str()
        && s["reference"] == m.reference.as_str()
        && s["currency"] == m.amount.currency.as_str()
        && s["amount"] == m.amount.minor
        && s["amount_paid"] == m.amount.minor;
    let real = s["paid"] == true && s["test"] == false;
    Ok(s["payment_id"].as_str().filter(|id| same && real && !id.is_empty()).map(str::to_string))
}

fn flag_key(payment: &str) -> String {
    format!("payment_claim:{payment}")
}

/// Whether the provider confirmed this entry, asking it only when nothing is saved yet.
async fn proven(c: &Ctx, ws: &str, candidate: &str, payment: &str, m: &Made) -> Result<bool> {
    let key = m.key();
    let mine = |p: &Proof| {
        p.candidate_id == candidate
            && p.payment_id == payment
            && p.receipt_id == m.receipt
            && p.amount == m.amount
    };
    if let Some(p) = c.read(|db| setting::<Proof>(db, ws, &key))? {
        return Ok(mine(&p));
    }
    let Some(provider_payment_id) = paid(c, ws, m).await? else { return Ok(false) };
    c.write(|tx| {
        // Two checks can ask at once. The first to save decides which entry the link belongs to.
        if let Some(p) = setting::<Proof>(tx, ws, &key)? {
            return Ok(mine(&p));
        }
        let proof = Proof {
            candidate_id: candidate.into(),
            payment_id: payment.into(),
            receipt_id: m.receipt.clone(),
            provider_payment_id,
            amount: m.amount.clone(),
            at: tx.now,
        };
        set(tx, ws, &key, &serde_json::to_value(&proof)?)?;
        flags::clear_key(
            tx,
            ws,
            &format!("{candidate}:money:{}", flag_key(payment)),
            "the payment provider confirmed it",
        )?;
        changed(tx, ws, "careers_candidates", candidate, "payment")?;
        Ok(true)
    })
}

async fn check(c: &Ctx, i: &PaymentAsk) -> Result<PaymentAnswer> {
    crate::access::check(c, &i.candidate_id, "careers.payment_check")?;
    let ws = c.workspace()?.to_string();
    // Fixed reads, with ids taken from our own receipt and never from the caller.
    let sys = c.clone().with_actor(Actor::system("careers"));
    let mut key = "payment_claim".to_string();
    if let Some(payment) = &i.payment_id {
        let answer: Result<bool> = async {
            let Some(m) = behind(&sys, &ws, &i.candidate_id, payment).await? else { return Ok(false) };
            key = flag_key(payment);
            proven(&sys, &ws, &i.candidate_id, payment, &m).await
        }
        .await;
        match answer {
            Ok(true) => return Ok(PaymentAnswer { confirmed: true, text: PAYMENT_CONFIRMED.into() }),
            Ok(false) => {}
            // No answer is not a no. A person looks either way, and it can be asked again.
            Err(e) => tracing::warn!(error = %e.message, "a payment could not be checked with its provider"),
        }
    }
    c.write(|tx| {
        let name = candidates::name(tx, &i.candidate_id)?;
        flags::raise(
            tx,
            &ws,
            Some(&i.candidate_id),
            "money",
            &key,
            &format!("Check with the payment provider before confirming payment for {name}."),
        )
    })?;
    Ok(PaymentAnswer { confirmed: false, text: PAYMENT_PENDING.into() })
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("careers.payment_check", "Ask the team to verify a candidate's payment").describe(
            "Confirms a payment only when a payment link made here with the candidate's id as its reference, the payment record with the link's id as its reference, and the provider's own answer all agree. A record, reference or screenshot alone never confirms it. Anything else is flagged for a team member to verify with the provider.",
        ),
        |c: Ctx, i: PaymentAsk| async move { check(&c, &i).await },
    );
}
