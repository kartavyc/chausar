//! Existing receipts are matched in the same write transaction that consumes the statement line.

use super::{BankLine, Suggestion, mark_matched, open_line, suggestion_invoices, suggestions_for};
use crate::money::{docs, payment_review, payments};
use crate::{objects, util};
use chausar_kernel::shown::Shown;
use chausar_kernel::{Actor, Code, Ctx, Error, Money, Result, Tx};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;

const LINK: &str = "money.bank_link";

/// A merged buyer can be followed for live matching. Never read paper snapshots or display aliases.
pub(in crate::money) fn current_buyer(
    db: &Connection,
    ws: &str,
    id: Option<&str>,
) -> Result<Option<objects::Object>> {
    let mut visited = HashSet::new();
    let mut id = id.map(str::to_owned);
    while let Some(candidate) = id {
        if !visited.insert(candidate.clone()) {
            break;
        }
        let buyer = match objects::load_visible(db, ws, &candidate) {
            Ok(buyer) if matches!(buyer.type_.as_str(), "customer" | "lead") => buyer,
            Ok(_) => break,
            Err(err) if err.code == Code::NotFound => break,
            Err(err) => return Err(err),
        };
        if let Some(into) = buyer.merged_into {
            id = Some(into);
        } else {
            return Ok((!buyer.archived).then_some(buyer));
        }
    }
    Ok(None)
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct BankReview {
    pub line: BankLine,
    pub receipts: Vec<ReceiptMatch>,
    pub invoices: Vec<Suggestion>,
    pub proof: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct ReceiptMatch {
    pub payment: String,
    pub choice: String,
    pub received_on: String,
    pub date_matches: bool,
    pub reference_matches: bool,
    pub reference_differs: bool,
    pub status: ReceiptMatchStatus,
    pub invoices: Vec<ReceiptInvoice>,
    pub buyer_id: Option<String>,
    pub buyer_title: Option<String>,
    pub receipt_version: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct ReceiptInvoice {
    pub id: String,
    pub number: Option<String>,
    pub buyer_id: Option<String>,
    pub buyer_title: Option<String>,
    pub minor: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ReceiptMatchStatus {
    CanLink,
    AlreadyLinked,
    NotCleared,
}

fn reference(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|r| !r.is_empty())
}

struct Match {
    payment: objects::Object,
    date_matches: bool,
    reference_matches: bool,
    reference_differs: bool,
    status: ReceiptMatchStatus,
}

fn possible_receipts(db: &Connection, ws: &str, line: &BankLine) -> Result<Vec<Match>> {
    if line.amount_minor <= 0 {
        return Ok(Vec::new());
    }
    let mut q = db.prepare_cached(&format!(
        "SELECT {}, EXISTS(SELECT 1 FROM bank_lines b WHERE b.workspace_id=p.workspace_id
                           AND b.payment_id=p.id) AS linked,
          (SELECT b.reference FROM bank_lines b WHERE b.workspace_id=p.workspace_id
                   AND (b.payment_id=p.id OR b.id=json_extract(p.fields,'$.bank_line'))
                   ORDER BY b.id LIMIT 1) AS bank_reference
         FROM objects p WHERE p.workspace_id=?1 AND p.type='payment' AND p.merged_into IS NULL
           AND json_extract(p.fields,'$.amount.currency')=?2 AND json_extract(p.fields,'$.amount.minor')=?3
           AND {} ORDER BY p.id",
        objects::COLS,
        objects::visible_sql("p"),
    ))?;
    let rows = q.query_map(params![ws, line.currency, line.amount_minor], |r| {
        Ok((objects::row(r)?, r.get::<_, bool>("linked")?, r.get::<_, Option<String>>("bank_reference")?))
    })?;
    let mut matches = Vec::new();
    for row in rows {
        let (payment, claimed_by_line, bank_reference) = row?;
        let has_bank_line = reference(docs::text(&payment.fields, "bank_line")).is_some();
        if !claimed_by_line
            && !has_bank_line
            && matches!(docs::text(&payment.fields, "method"), Some("cash" | "cheque"))
        {
            continue;
        }
        let receipt_reference = if claimed_by_line || has_bank_line {
            reference(bank_reference.as_deref())
        } else {
            reference(docs::text(&payment.fields, "reference"))
        };
        let (reference_matches, reference_differs) =
            match (reference(line.reference.as_deref()), receipt_reference) {
                (Some(a), Some(b)) => (a.eq_ignore_ascii_case(b), !a.eq_ignore_ascii_case(b)),
                _ => (false, false),
            };
        // A hand-entered reference could be an order number. Only compare two statement
        // references to rule out a duplicate automatically.
        if reference_differs && (claimed_by_line || has_bank_line) {
            continue;
        }
        let date_matches = docs::text(&payment.fields, "received_on") == Some(line.on_date.as_str());
        let cleared = !payment.archived && payment.state.as_deref() == Some("cleared");
        // A manually recorded invoice payment can have the date it was entered. Keep it visible
        // for review, while reserving the workspace-wide duplicate check for date or reference.
        if !reference_matches
            && !date_matches
            && (claimed_by_line || has_bank_line || !cleared || payments::allocations(&payment).is_empty())
        {
            continue;
        }
        let status = if claimed_by_line || has_bank_line {
            ReceiptMatchStatus::AlreadyLinked
        } else if !cleared {
            ReceiptMatchStatus::NotCleared
        } else {
            ReceiptMatchStatus::CanLink
        };
        matches.push(Match { payment, date_matches, reference_matches, reference_differs, status });
    }
    Ok(matches)
}

/// The same duplicate guard is used even if the caller bypasses the statement matcher UI.
pub(in crate::money) fn check_new_payment(
    db: &Connection,
    ws: &str,
    line: &BankLine,
    allocations: &[payments::Allocation],
) -> Result<()> {
    let candidates = possible_receipts(db, ws, line)?;
    if candidates.iter().any(|m| {
        m.reference_matches
            || m.date_matches
            || payments::allocations(&m.payment)
                .iter()
                .any(|(id, _)| allocations.iter().any(|allocation| &allocation.invoice == id))
    }) {
        return Err(Error::conflict("A recorded payment may already cover this statement line.")
            .recovery(
                "Review the existing payments and link the receipt for this transfer, or set the line aside.",
            )
            .data(json!({"code": "BANK_RECEIPT_CONFLICT"})));
    }
    Ok(())
}

fn receipt_view(db: &Connection, ws: &str, line: &str, matched: Match) -> Result<ReceiptMatch> {
    let Match { payment, date_matches, reference_matches, reference_differs, status } = matched;
    let mut buyer = current_buyer(db, ws, docs::text(&payment.fields, "customer"))?;
    let allocations = payments::allocations(&payment);
    let mut invoices = Vec::with_capacity(allocations.len());
    for (id, minor) in allocations {
        let invoice = match objects::load_live(db, ws, &id) {
            Ok(invoice) if invoice.type_ == "invoice" => invoice,
            Ok(_) => continue,
            Err(err) if err.code == Code::NotFound => continue,
            Err(err) => return Err(err),
        };
        let here = current_buyer(db, ws, docs::text(&invoice.fields, "customer"))?;
        if buyer.as_ref().map(|b| &b.id) != here.as_ref().map(|b| &b.id) {
            buyer = None;
        }
        invoices.push(ReceiptInvoice {
            id,
            number: docs::text(&invoice.fields, "number").map(str::to_owned),
            buyer_id: here.as_ref().map(|b| b.id.clone()),
            buyer_title: here.map(|b| b.title),
            minor,
        });
    }
    // The selection identifies this pair without bringing the old receipt's private details
    // into the approval's generic record snapshot.
    let choice = util::sha256_hex(json!([ws, line, payment.id]).to_string().as_bytes());
    Ok(ReceiptMatch {
        payment: payment.id,
        choice,
        received_on: docs::text(&payment.fields, "received_on").unwrap_or_default().to_string(),
        date_matches,
        reference_matches,
        reference_differs,
        status,
        invoices,
        buyer_id: buyer.as_ref().map(|b| b.id.clone()),
        buyer_title: buyer.map(|b| b.title),
        receipt_version: payment.version,
    })
}

fn prepared_review(db: &Connection, ws: &str, line: BankLine) -> Result<BankReview> {
    let matches = possible_receipts(db, ws, &line)?;
    let receipts =
        matches.into_iter().map(|m| receipt_view(db, ws, &line.id, m)).collect::<Result<Vec<_>>>()?;
    let invoices = if line.amount_minor > 0 && !receipts.iter().any(|r| r.date_matches || r.reference_matches)
    {
        suggestions_for(&line, &suggestion_invoices(db, ws)?)
            .into_iter()
            .filter(|i| !receipts.iter().any(|r| r.invoices.iter().any(|ri| ri.id == i.invoice)))
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let transition: Option<i64> = db.query_row(
        "SELECT max(id) FROM transitions WHERE machine='bank_line' AND workspace_id=?1 AND entity_id=?2",
        [ws, &line.id],
        |r| r.get(0),
    )?;
    let terms = json!([ws, line, transition, receipts, invoices]);
    let proof = util::sha256_hex(terms.to_string().as_bytes());
    Ok(BankReview { line, receipts, invoices, proof })
}

pub(crate) fn review(db: &Connection, ws: &str, id: &str) -> Result<BankReview> {
    let snapshot = db.unchecked_transaction()?;
    prepared_review(&snapshot, ws, open_line(&snapshot, ws, id)?)
}

fn stale() -> Error {
    Error::conflict("The statement or payment details changed since review.")
        .recovery("Open the statement line again and review the latest details.")
}

pub(super) fn check_review(db: &Connection, ws: &str, line: &BankLine, proof: Option<&str>) -> Result<()> {
    if let Some(proof) = proof
        && prepared_review(db, ws, line.clone())?.proof != proof
    {
        return Err(stale());
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct LinkInput {
    pub line: String,
    /// The chosen receipt's selection returned by money.bank_review.
    pub receipt: String,
    /// The proof returned by money.bank_review for this statement line.
    pub review: String,
}

fn link_terms(c: &Ctx, db: &Connection, ws: &str, i: &LinkInput) -> Result<(String, Vec<Shown>)> {
    let line = open_line(db, ws, &i.line)?;
    // Refuse claims from older records even if the forward link is missing.
    payment_review::Evidence::read(c, db, ws, Some(&i.line), None)?;
    let review = prepared_review(db, ws, line)?;
    if review.proof != i.review {
        return Err(stale());
    }
    let receipt = review
        .receipts
        .iter()
        .find(|receipt| receipt.choice == i.receipt && receipt.status == ReceiptMatchStatus::CanLink)
        .ok_or_else(|| Error::conflict("This receipt cannot be linked to the statement line."))?;
    if !c.k.reader_can_see(db, &c.actor, &receipt.payment)? {
        return Err(Error::conflict("This receipt cannot be linked to the statement line."));
    }
    crate::crm::check_deny(c, db, ws, &[LINK], Some(&receipt.payment))?;
    let payment = objects::load_live(db, ws, &receipt.payment)?;
    for (invoice, _) in payments::allocations(&payment) {
        crate::crm::check_deny(c, db, ws, &[LINK], Some(&invoice))?;
    }
    let mut shown = payment_review::bank_shown(&review.line);
    shown
        .push(Shown::money("Amount received", &Money::new(review.line.amount_minor, &review.line.currency)?));
    shown.push(Shown::new("Statement date", &review.line.on_date));
    shown.push(Shown::new("Existing receipt", &receipt.payment));
    shown.push(Shown::new("Received", &receipt.received_on));
    if !receipt.date_matches && !receipt.reference_matches {
        shown.push(Shown::new("Matching details", "The amounts match. Verify the transfer before linking."));
    }
    if receipt.reference_differs {
        shown.push(Shown::new("Reference", "The recorded reference differs from the statement reference."));
    }
    shown.extend(receipt.buyer_title.as_deref().map(|name| Shown::new("Customer", name)));
    for invoice in &receipt.invoices {
        let amount = Money::new(invoice.minor, &review.line.currency)?.display();
        let words = [
            invoice.number.as_deref().unwrap_or(&invoice.id),
            invoice.buyer_title.as_deref().unwrap_or(""),
            &amount,
        ];
        shown.push(Shown::new(
            "Invoice",
            words.into_iter().filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" · "),
        ));
    }
    shown.push(Shown::new(
        "After your yes",
        "Link the statement line to this receipt and keep the recorded amount and invoice balances.",
    ));
    Ok((payment.id, shown))
}

pub(crate) async fn link_shown(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let i: LinkInput = chausar_kernel::op::parse(v)?;
    let ws = c.workspace()?;
    c.read(|db| Ok(link_terms(&c, &*db.unchecked_transaction()?, ws, &i)?.1))
}

pub(crate) fn link(c: &Ctx, tx: &Tx, ws: &str, i: LinkInput) -> Result<BankLine> {
    if matches!(c.actor, Actor::System { .. }) {
        return Err(Error::new(Code::Denied, "A person must review the receipt link."));
    }
    let (payment, shown) = link_terms(c, tx, ws, &i)?;
    payment_review::approved(c, tx, ws, LINK, Some(&shown))?;
    let line = open_line(tx, ws, &i.line)?;
    mark_matched(tx, ws, &line, &payment)?;
    super::line(tx, ws, &line.id)
}
