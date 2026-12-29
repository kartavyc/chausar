//! A local read for the owner. Opening a case or report must never contact a provider.
use super::*;
use std::collections::BTreeMap;

#[derive(Deserialize, JsonSchema)]
struct PaymentReviews {
    candidate_id: Option<String>,
    payment_id: Option<String>,
}

#[derive(Serialize, JsonSchema)]
pub(super) struct PaymentReview {
    candidate_id: String,
    name: String,
    pub payment_id: String,
    reference: String,
    amount: Money,
    provider_payment_id: Option<String>,
    first_confirmed_at: Option<Ms>,
    last_confirmed_at: Option<Ms>,
    reversed_at: Option<Ms>,
    pub status: PaymentFinding,
    concern: Option<PaymentConcern>,
    flag_id: Option<String>,
    checked_at: Option<Ms>,
    last_result: Option<PaymentFinding>,
    last_result_at: Option<Ms>,
}

#[derive(Default)]
struct Evidence {
    proof: Option<Proof>,
    check: Option<Check>,
}

pub(super) fn rows(
    db: &Connection,
    ws: &str,
    candidate: Option<&str>,
    only_payment: Option<&str>,
) -> Result<Vec<PaymentReview>> {
    let mut entries: BTreeMap<(String, String), Evidence> = BTreeMap::new();
    let saved: Vec<(String, String)> = all(
        db,
        "SELECT key,value FROM careers_settings WHERE workspace_id=?1
         AND (key GLOB 'payment:*' OR key GLOB 'payment_check:*')
         AND (?2 IS NULL OR value ->> '$.candidate_id'=?2)
         AND (?3 IS NULL OR value ->> '$.payment_id'=?3)",
        params![ws, candidate, only_payment],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    for (k, value) in saved {
        if k.starts_with("payment:") {
            let p: Proof = serde_json::from_str(&value)?;
            let key = (p.candidate_id.clone(), p.payment_id.clone());
            entries.entry(key).or_default().proof = Some(p);
        } else {
            let p: Check = serde_json::from_str(&value)?;
            let key = (p.candidate_id.clone(), p.payment_id.clone());
            entries.entry(key).or_default().check = Some(p);
        }
    }
    let mut rows = vec![];
    let line = recovery::history(db)?;
    for ((id, payment), e) in entries {
        let Some(name) = opt(
            db,
            "SELECT name FROM careers_candidates WHERE workspace_id=? AND id=? AND name!='Erased'",
            [ws, &id],
            |r| r.get::<_, String>(0),
        )?
        else {
            continue;
        };
        let Some(fields): Option<Value> = opt(
            db,
            "SELECT fields FROM objects WHERE workspace_id=? AND id=? AND type='payment' AND merged_into IS NULL
             AND NOT EXISTS (SELECT 1 FROM object_changes h WHERE h.object_id=objects.id
                 AND h.workspace_id=objects.workspace_id AND h.kind='forgotten')",
            [ws, &payment],
            |r| json_col(r, "fields"),
        )?
        else {
            continue;
        };
        let Some(amount) = e.proof.as_ref().map(|p| p.amount.clone()).or_else(|| money(&fields["amount"]))
        else {
            continue;
        };
        let first = e.proof.as_ref().map(|p| p.at);
        let check = e.check.as_ref();
        let (status, concern) = match check {
            Some(c) if c.status == PaymentFinding::Confirmed => recovery::current(db, ws, c, &line)?,
            _ => match behind(db, ws, &id, &payment)? {
                Some(m)
                    if check.is_none_or(|c| c.receipt_id == m.receipt)
                        && e.proof.as_ref().is_none_or(|p| p.matches(&id, &payment, &m)) =>
                {
                    // A historical proof on its own never represents a new check.
                    check.map_or((PaymentFinding::Unknown, None), |c| (c.status, c.concern))
                }
                _ => (PaymentFinding::Mismatch, None),
            },
        };
        let flag_id = opt(
            db,
            "SELECT id FROM careers_flags WHERE workspace_id=? AND candidate_id=? AND key=? AND state='open'",
            params![ws, id, format!("{id}:money:payment_claim:{payment}")],
            |r| r.get(0),
        )?;
        rows.push(PaymentReview {
            flag_id,
            concern,
            candidate_id: id,
            name,
            payment_id: payment,
            amount,
            reference: fields["reference"].as_str().unwrap_or_default().into(),
            provider_payment_id: e.proof.map(|p| p.provider_payment_id),
            first_confirmed_at: first,
            reversed_at: check.and_then(|c| c.reversed_at),
            last_confirmed_at: check.and_then(|c| c.last_confirmed_at).or(first),
            status,
            checked_at: check.map(|c| c.at),
            last_result: check.and_then(|c| c.last_result),
            last_result_at: check.and_then(|c| c.last_result_at),
        });
    }
    rows.sort_by_key(|r| (r.status == PaymentFinding::Confirmed, std::cmp::Reverse(r.checked_at)));
    Ok(rows)
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("careers.payment_reviews", "Review checks on candidate payments").ui_only().owner_only(),
        |c: Ctx, i: PaymentReviews| async move {
            let ws = c.workspace()?;
            c.read(|db| rows(db, ws, i.candidate_id.as_deref(), i.payment_id.as_deref()))
        },
    );
}
