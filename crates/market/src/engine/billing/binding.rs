//! The durable link between a playbook bill and the invoice created for it.

use chausar_business::money::{
    calc,
    docs::{self, InvoiceInput},
};
use chausar_business::objects::{self, Fields, Object};
use chausar_business::{ops_money::InvoiceBilling, ops_objects::JOB_SEARCH_FEE_REVIEW_SOURCE};
use chausar_kernel::{Code, Error, Money, Result, Setup, Tx};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[cfg(test)]
mod delivery_tests;

pub(super) fn register(s: &mut Setup) {
    s.provide(std::sync::Arc::new(InvoiceBilling { save, check_issue: check_draft }));
}

pub(super) fn changed() -> Error {
    Error::conflict("The draft invoice does not match the playbook bill.")
        .recovery("Check its customer, lines, currency and tax before billing again.")
}

pub(super) const RECONCILE: &str =
    "An interrupted bill could not be linked to an invoice. Review the customer's invoices in Money.";
pub(super) const REVIEW_ISSUED_FEE: &str =
    "Review the original fee letter, the reply and the issued invoice in Money before sending this invoice.";

fn reconcile() -> Error {
    Error::conflict(RECONCILE)
}

const TERM_FIELDS: &[&str] = &[
    "customer",
    "order",
    "part",
    "lines",
    "currency",
    "subtotal",
    "discount",
    "taxable",
    "tax",
    "tax_lines",
    "tax_treatment",
    "total",
    "due_days",
    "notes",
    "supply_date",
    "seller_tax_id",
    "buyer_tax_id",
    "place_of_supply",
    "reverse_charge",
];

fn fingerprint(fields: &Fields) -> String {
    // Compare the invoice fields as stored. Draft metadata and information added when issuing
    // are outside the billing terms.
    let mut terms = json!(TERM_FIELDS.iter().map(|field| fields.get(*field)).collect::<Vec<_>>());
    terms.sort_all_objects();
    hex::encode(Sha256::digest(terms.to_string()))
}

fn expected(i: &InvoiceInput) -> Result<String> {
    let Some(cur) = i.currency.as_deref() else { return Err(changed()) };
    if i.customer.is_none() || i.order.is_some() || i.part.is_some() {
        return Err(changed());
    }
    let cur = cur.to_uppercase();
    let treatment = i.tax_treatment.unwrap_or_else(|| {
        if i.lines.iter().any(|line| line.tax_bps > 0) {
            calc::Treatment::Single
        } else {
            calc::Treatment::None
        }
    });
    let (lines, totals) = calc::price(&i.lines, &cur, treatment)?;
    let fields = [
        ("customer", json!(i.customer)),
        ("lines", json!(lines)),
        ("currency", json!(cur)),
        ("subtotal", docs::m(totals.subtotal, &cur)),
        ("discount", docs::m(totals.discount, &cur)),
        ("taxable", docs::m(totals.taxable, &cur)),
        ("tax", docs::m(totals.tax, &cur)),
        ("tax_lines", json!(totals.tax_lines)),
        ("tax_treatment", json!(treatment)),
        ("total", docs::m(totals.total, &cur)),
        ("due_days", json!(i.due_days.unwrap_or(7))),
        ("notes", json!(i.notes)),
        ("supply_date", json!(i.supply_date)),
        ("seller_tax_id", json!(i.seller_tax_id)),
        ("buyer_tax_id", json!(i.buyer_tax_id)),
        ("place_of_supply", json!(i.place_of_supply)),
        ("reverse_charge", json!(i.reverse_charge)),
    ]
    .into_iter()
    .map(|(k, v)| (k.into(), v))
    .collect();
    Ok(fingerprint(&fields))
}

pub(super) fn planned(input: &Value) -> Result<String> {
    expected(&serde_json::from_value(input.clone())?)
}

fn verify(invoice: &Object, terms: &str) -> Result<()> {
    if invoice.type_ != "invoice"
        || invoice.state.as_deref() != Some("draft")
        || invoice.archived
        || invoice.merged_into.is_some()
        || fingerprint(&invoice.fields) != terms
    {
        return Err(changed());
    }
    Ok(())
}

fn issued(state: Option<&str>) -> bool {
    matches!(state, Some("issued" | "part_paid" | "paid"))
}

/// As issued, with the draft's original supply date. Issuing can fill in an omitted supply
/// date. Its recorded change is the only difference allowed in the original terms.
fn issued_terms(db: &Connection, ws: &str, invoice: &Object) -> Result<(String, i64)> {
    if invoice.type_ != "invoice"
        || !issued(invoice.state.as_deref())
        || invoice.archived
        || invoice.merged_into.is_some()
    {
        return Err(reconcile());
    }
    let issue = db.query_row(
        "SELECT min(terms.changes), min(terms.id) FROM object_changes issued
         JOIN object_changes terms ON terms.workspace_id=issued.workspace_id AND terms.object_id=issued.object_id
            AND terms.version=issued.version-1 AND terms.at=issued.at
            AND terms.kind='updated' AND terms.source='money.invoice_issue'
         WHERE issued.workspace_id=?1 AND issued.object_id=?2 AND issued.kind='state'
            AND issued.changes ->> '$.event'='issue' AND issued.changes ->> '$.from'='draft'
            AND issued.changes ->> '$.to'='issued'
            AND NOT EXISTS (SELECT 1 FROM object_changes later, json_each(later.changes) changed
                WHERE later.workspace_id=issued.workspace_id AND later.object_id=issued.object_id
                  AND later.version>issued.version AND later.kind='updated'
                  AND changed.key IN (SELECT value FROM json_each(?3)))
         HAVING count(*)=1",
        params![ws, invoice.id, json!(TERM_FIELDS).to_string()], |r| Ok((r.get::<_, String>(0)?, r.get(1)?)),
    ).optional()?;
    let (issue, issue_change) = issue.ok_or_else(reconcile)?;
    let issue: Value = serde_json::from_str(&issue)?;
    for field in ["number", "issue_date"] {
        let value = docs::text(&invoice.fields, field).filter(|v| !v.is_empty());
        if value.is_none() || value != issue[field]["to"].as_str() {
            return Err(reconcile());
        }
    }
    let mut fields = invoice.fields.clone();
    if let Some(change) = issue.get("supply_date") {
        if change.get("from") != Some(&Value::Null)
            || change["to"].as_str() != docs::text(&fields, "supply_date")
            || change["to"] != issue["issue_date"]["to"]
        {
            return Err(reconcile());
        }
        fields.remove("supply_date");
    }
    Ok((fingerprint(&fields), issue_change))
}

struct Claim {
    key: String,
    record: String,
    terms: Option<String>,
    created_at: i64,
}

/// A bill must be the only claimant of its invoice, including for data saved by the old recovery.
fn bound(db: &Connection, ws: &str, id: &str) -> Result<Option<Claim>> {
    let mut query = db.prepare(
        "SELECT key, record, invoice_terms, created_at FROM market_bills WHERE workspace_id=?1 AND invoice=?2 LIMIT 2",
    )?;
    let mut rows = query.query(params![ws, id])?;
    let Some(first) = rows.next()? else { return Ok(None) };
    let bill =
        Claim { key: first.get(0)?, record: first.get(1)?, terms: first.get(2)?, created_at: first.get(3)? };
    if rows.next()?.is_some() {
        return Err(reconcile());
    }
    Ok(Some(bill))
}

fn fee_record(db: &Connection, ws: &str, key: &str) -> Result<Option<String>> {
    Ok(db
        .query_row(
            "SELECT bill.record FROM market_bills bill
         JOIN market_installations inst ON inst.workspace_id=bill.workspace_id AND inst.id=bill.installation
         WHERE bill.workspace_id=?1 AND bill.key=?2 AND bill.rule='service'
           AND inst.kind='playbook' AND inst.ref_id='job-search-service'",
            params![ws, key],
            |r| r.get(0),
        )
        .optional()?)
}

fn verify_fee(db: &Connection, ws: &str, key: &str, invoice: &Object) -> Result<()> {
    if let Some(record) = fee_record(db, ws, key)? {
        verify_fee_for(db, ws, &record, invoice)?;
    }
    Ok(())
}

fn verify_fee_for(db: &Connection, ws: &str, record: &str, invoice: &Object) -> Result<()> {
    let client = objects::load(db, ws, record)?;
    let buyer = docs::text(&client.fields, "customer");
    if client.type_ != "js_client"
        || client.archived
        || client.merged_into.is_some()
        || buyer.is_none()
        || buyer != docs::text(&invoice.fields, "customer")
    {
        return Err(reconcile());
    }
    crate::job_search_fee::verify_invoice_fee(db, ws, record, invoice)
}

fn verify_issued_fee(db: &Connection, ws: &str, record: &str, invoice: &Object, issue: i64) -> Result<()> {
    let review = || Error::conflict(REVIEW_ISSUED_FEE);
    verify_fee_for(db, ws, record, invoice).map_err(|e| match e.code {
        Code::Conflict | Code::NotFound => review(),
        _ => e,
    })?;
    let shared: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM objects other WHERE other.workspace_id=?1 AND other.id<>?2
         AND other.type='js_client' AND other.archived_at IS NULL AND other.merged_into IS NULL
         AND other.fields ->> '$.customer'=?3)",
        params![ws, record, docs::text(&invoice.fields, "customer")],
        |r| r.get(0),
    )?;
    if shared {
        return Err(review());
    }
    // Read the wording at the reserved review. If the fee workflow already wrote those words,
    // the review's patch has no delta for them. Current Terms cannot establish the earlier price.
    let words: Option<String> = db
        .query_row(
            "SELECT CASE words.kind WHEN 'created' THEN words.changes ->> '$.fee_words'
                    ELSE words.changes ->> '$.fee_words.to' END
         FROM object_changes review JOIN object_changes words ON words.id=(
             SELECT max(id) FROM object_changes WHERE workspace_id=?1 AND object_id=?2
               AND id<=review.id AND kind IN ('created','updated')
               AND json_type(changes, '$.fee_words') IS NOT NULL)
         WHERE review.workspace_id=?1 AND review.object_id=?2 AND review.kind='updated'
           AND review.source=?3 AND review.id<?4",
            params![ws, record, JOB_SEARCH_FEE_REVIEW_SOURCE, issue],
            |r| r.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten();
    let price: Money = serde_json::from_value(invoice.fields["subtotal"].clone()).map_err(|_| review())?;
    if !words.as_deref().is_some_and(|words| price.matches_price_sentence(words)) {
        return Err(review());
    }
    Ok(())
}

pub(super) fn check_draft(db: &Connection, ws: &str, id: &str) -> Result<()> {
    if let Some(claim) = bound(db, ws, id)? {
        let terms = claim
            .terms
            .ok_or_else(|| changed().recovery("Run playbook billing again to check this draft first."))?;
        let invoice = objects::load(db, ws, id)?;
        verify(&invoice, &terms)?;
        verify_fee(db, ws, &claim.key, &invoice)?;
    }
    Ok(())
}

pub(super) fn prepare_correction(tx: &Tx, ws: &str, key: &str, id: &str, terms: &str) -> Result<()> {
    let Some(claim) = bound(tx, ws, id)? else { return Err(changed()) };
    if claim.key != key {
        return Err(changed());
    }
    let current = claim
        .terms
        .ok_or_else(|| changed().recovery("Run playbook billing again to check this draft first."))?;
    verify(&objects::load(tx, ws, id)?, &current)?;
    tx.execute(
        "UPDATE market_bills SET pending_terms=?3 WHERE workspace_id=?1 AND key=?2",
        params![ws, key, terms],
    )?;
    Ok(())
}

pub(super) struct Recovered {
    pub invoice: Object,
    pub fee_record: Option<String>,
    pub needs_fee_review: bool,
}

/// Recheck the object and its link in one transaction. A legacy link can be recorded when the
/// original terms and the plan agree, and a Switchkar fee also has its reviewed price.
pub(super) fn recover(tx: &Tx, ws: &str, id: &str, plan: &super::Planned, terms: &str) -> Result<Recovered> {
    let Some(claim) = bound(tx, ws, id)? else { return Err(reconcile()) };
    let invoice = objects::load(tx, ws, id)?;
    let buyer = plan.input["customer"].as_str();
    if claim.key != plan.key
        || claim.record != plan.record
        || buyer.is_none()
        || buyer != docs::text(&invoice.fields, "customer")
    {
        return Err(reconcile());
    }
    let expected = claim.terms.as_deref().unwrap_or(terms);
    let fee_record = fee_record(tx, ws, &claim.key)?;
    if invoice.state.as_deref() == Some("draft") {
        verify(&invoice, expected)?;
        verify_fee(tx, ws, &claim.key, &invoice)?;
    } else {
        let (original, issue) = issued_terms(tx, ws, &invoice)?;
        if (claim.terms.is_none() && claim.created_at > invoice.created_at) || original != expected {
            return Err(reconcile());
        }
        if let Some(record) = &fee_record
            && let Err(e) = verify_issued_fee(tx, ws, record, &invoice, issue)
        {
            if e.code == Code::Conflict {
                return Ok(Recovered { invoice, fee_record, needs_fee_review: true });
            }
            return Err(e);
        }
    }
    if claim.terms.is_none() {
        tx.execute(
            "UPDATE market_bills SET invoice_terms=?3 WHERE workspace_id=?1 AND key=?2",
            params![ws, claim.key, terms],
        )?;
    }
    Ok(Recovered { invoice, fee_record, needs_fee_review: false })
}

pub(super) fn check_fee_delivery(
    db: &Connection,
    ws: &str,
    id: &str,
    record: &str,
    buyer: Option<&str>,
) -> Result<()> {
    let buyer = buyer.ok_or_else(reconcile)?;
    let claim = bound(db, ws, id)?.ok_or_else(reconcile)?;
    let invoice = objects::load(db, ws, id)?;
    let (original, issue) = issued_terms(db, ws, &invoice)?;
    if docs::text(&invoice.fields, "customer") != Some(buyer)
        || claim.record != record
        || fee_record(db, ws, &claim.key)?.as_deref() != Some(record)
        || claim.terms.as_deref() != Some(original.as_str())
    {
        return Err(reconcile());
    }
    verify_issued_fee(db, ws, record, &invoice, issue)
}

/// A priced fee being planned anew needs current acceptance. A linked issued invoice is
/// checked against its frozen terms and exact claim by `recover` instead.
pub(super) fn has_issued_claim(db: &Connection, ws: &str, key: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM market_bills bill
         JOIN objects invoice ON invoice.workspace_id=bill.workspace_id AND invoice.id=bill.invoice
         WHERE bill.workspace_id=?1 AND bill.key=?2 AND invoice.type='invoice'
           AND invoice.state IN ('issued','part_paid','paid'))",
        params![ws, key],
        |r| r.get(0),
    )?)
}

type Bill = (String, Option<String>, Option<String>, Option<i64>, i64);

fn save(tx: &Tx, ws: &str, key: &str, i: InvoiceInput) -> Result<Object> {
    let row: Option<Bill> = tx
        .query_row(
            "SELECT invoice, invoice_terms, pending_terms, adjust_from, COALESCE(amount_minor,0)
         FROM market_bills WHERE workspace_id=?1 AND key=?2",
            params![ws, key],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?;
    let Some((id, terms, pending, adjust_from, amount)) = row else { return Err(changed()) };
    let expected = expected(&i)?;

    if let Some(target) = i.id.as_deref() {
        if target != id || i.version.is_none() || bound(tx, ws, &id)?.is_none_or(|claim| claim.key != key) {
            return Err(changed());
        }
        let current = objects::load(tx, ws, &id)?;
        if terms.as_deref() == Some(&expected) {
            verify(&current, &expected)?;
            verify_fee(tx, ws, key, &current)?;
            return Ok(current);
        }
        if pending.as_deref() != Some(&expected) {
            return Err(changed());
        }
        verify(&current, terms.as_deref().ok_or_else(changed)?)?;
        let invoice = docs::invoice_save(tx, ws, i)?;
        verify(&invoice, &expected)?;
        verify_fee(tx, ws, key, &invoice)?;
        tx.execute(
            "UPDATE market_bills SET invoice_terms=?3, pending_terms=NULL, amount_minor=?4, currency=?5, notes=?6
             WHERE workspace_id=?1 AND key=?2",
            params![ws, key, expected, docs::minor(&invoice.fields, "taxable"), docs::currency(&invoice),
                docs::text(&invoice.fields, "notes").unwrap_or_default()],
        )?;
        return Ok(invoice);
    }

    if terms.as_deref() != Some(&expected) {
        return Err(changed());
    }
    if !id.is_empty() {
        if bound(tx, ws, &id)?.is_none_or(|claim| claim.key != key) {
            return Err(changed());
        }
        let invoice = objects::load(tx, ws, &id)?;
        if invoice.state.as_deref() == Some("draft") {
            verify(&invoice, &expected)?;
            verify_fee(tx, ws, key, &invoice)?;
        } else {
            let (original, issue) = issued_terms(tx, ws, &invoice)?;
            if original != expected {
                return Err(reconcile());
            }
            if let Some(record) = fee_record(tx, ws, key)? {
                verify_issued_fee(tx, ws, &record, &invoice, issue)?;
            }
        }
        return Ok(invoice);
    }

    let invoice = docs::invoice_save(tx, ws, i)?;
    verify(&invoice, &expected)?;
    verify_fee(tx, ws, key, &invoice)?;
    if let Some(from) = adjust_from {
        let (original, _) = key.rsplit_once(":adj:").ok_or_else(changed)?;
        let n = tx.execute(
            "UPDATE market_bills SET amount_minor=?3 WHERE workspace_id=?1 AND key=?2 AND COALESCE(amount_minor,0)=?4",
            params![ws, original, from + amount, from],
        )?;
        if n != 1 {
            return Err(changed());
        }
    }
    tx.execute(
        "UPDATE market_bills SET invoice=?3 WHERE workspace_id=?1 AND key=?2",
        params![ws, key, invoice.id],
    )?;
    Ok(invoice)
}
