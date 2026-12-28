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
    value.map(str::trim).filter(|r| {
        !r.is_empty()
            && !r.chars().all(|c| matches!(c, '-' | '–' | '—'))
            && !["n/a", "na", "none", "null"].iter().any(|empty| r.eq_ignore_ascii_case(empty))
    })
}

struct Match {
    payment: objects::Object,
    allocations: Vec<(String, i64)>,
    date_matches: bool,
    reference_matches: bool,
    reference_differs: bool,
    status: ReceiptMatchStatus,
}

impl Match {
    fn blocks_new_payment<'a>(&self, mut invoices: impl Iterator<Item = &'a str>) -> bool {
        self.reference_matches
            || self.date_matches
            || invoices.any(|invoice| self.allocations.iter().any(|(id, _)| id == invoice))
    }

    fn distinct_for(&self, receipt: &ReceiptMatch, invoice: &objects::Object, buyer: Option<&str>) -> bool {
        self.status == ReceiptMatchStatus::CanLink
            && self.reference_differs
            && self.allocations.len() == receipt.invoices.len()
            && !self.allocations.iter().any(|(id, _)| id == &invoice.id)
            && matches!((receipt.buyer_id.as_deref(), buyer), (Some(existing), Some(new)) if existing != new)
    }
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
                   ORDER BY b.id LIMIT 1) AS bank_reference,
          (SELECT json_group_array(json_array(b.reference, b.on_date)) FROM transitions t
             JOIN bank_lines b ON b.workspace_id=t.workspace_id AND b.id=t.entity_id
             WHERE p.state='reversed' AND t.workspace_id=p.workspace_id AND t.machine='bank_line'
               AND t.event='unmatch' AND t.reason=p.id) AS released_lines
         FROM objects p WHERE p.workspace_id=?1 AND p.type='payment' AND p.merged_into IS NULL
           AND json_extract(p.fields,'$.amount.currency')=?2 AND json_extract(p.fields,'$.amount.minor')=?3
           AND (p.state IS NOT 'reversed' OR NOT EXISTS (
               SELECT 1 FROM transitions t WHERE t.workspace_id=p.workspace_id AND t.machine='bank_line'
                 AND t.event='unmatch' AND t.entity_id=?4 AND t.reason=p.id))
           AND {} ORDER BY p.id",
        objects::COLS,
        objects::visible_sql("p"),
    ))?;
    let rows = q.query_map(params![ws, line.currency, line.amount_minor, line.id], |r| {
        Ok((
            objects::row(r)?,
            r.get::<_, bool>("linked")?,
            r.get::<_, Option<String>>("bank_reference")?,
            r.get::<_, String>("released_lines")?,
        ))
    })?;
    let mut matches = Vec::new();
    for row in rows {
        let (payment, claimed_by_line, bank_reference, released) = row?;
        let released: Vec<(Option<String>, String)> = serde_json::from_str(&released)?;
        let linked = claimed_by_line
            || docs::text(&payment.fields, "bank_line").is_some_and(|id| !id.trim().is_empty());
        // The released line can be reconciled again. Its statement evidence still helps
        // keep a different import of the same transfer from being recorded again.
        let has_statement_evidence = linked || !released.is_empty();
        if !has_statement_evidence && docs::text(&payment.fields, "method") == Some("cash") {
            continue;
        }
        let mut references: Vec<_> = released.iter().map(|(r, _)| reference(r.as_deref())).collect();
        if linked {
            references.push(reference(bank_reference.as_deref()));
        } else if !has_statement_evidence {
            references.push(reference(docs::text(&payment.fields, "reference")));
        }
        let statement_reference = reference(line.reference.as_deref());
        let reference_matches = statement_reference
            .is_some_and(|r| references.iter().flatten().any(|other| r.eq_ignore_ascii_case(other)));
        let reference_differs =
            statement_reference.is_some() && !reference_matches && references.iter().all(Option::is_some);
        // A hand-entered reference could be an order number. Only compare two statement
        // references to rule out a duplicate automatically.
        if reference_differs && has_statement_evidence {
            continue;
        }
        let date_matches = docs::text(&payment.fields, "received_on") == Some(line.on_date.as_str())
            || released.iter().any(|(_, on_date)| on_date == &line.on_date);
        let cleared = !payment.archived && payment.state.as_deref() == Some("cleared");
        let allocations = payments::allocations(&payment);
        // A manually recorded invoice payment can have the date it was entered. Keep it visible
        // for review, while reserving the workspace-wide duplicate check for date or reference.
        if !reference_matches
            && !date_matches
            && (has_statement_evidence || !cleared || allocations.is_empty())
        {
            continue;
        }
        let status = if linked {
            ReceiptMatchStatus::AlreadyLinked
        } else if !cleared {
            ReceiptMatchStatus::NotCleared
        } else {
            ReceiptMatchStatus::CanLink
        };
        matches.push(Match {
            payment,
            allocations,
            date_matches,
            reference_matches,
            reference_differs,
            status,
        });
    }
    Ok(matches)
}

/// The same duplicate guard is used even if the caller bypasses the statement matcher UI.
pub(in crate::money) fn check_new_payment(
    db: &Connection,
    ws: &str,
    line: &BankLine,
    allocations: &[payments::Allocation],
    proof: Option<&str>,
) -> Result<Vec<Shown>> {
    let candidates = possible_receipts(db, ws, line)?;
    let reviewed = if let Some(proof) = proof {
        let review = prepared_review(db, ws, line.clone(), &candidates)?;
        if review.proof != proof {
            return Err(stale());
        }
        Some(review)
    } else {
        None
    };
    if !candidates.iter().any(|m| m.blocks_new_payment(allocations.iter().map(|a| a.invoice.as_str()))) {
        return Ok(Vec::new());
    }
    // The review shows exactly which single invoices have enough evidence to record a new payment.
    if let (Some(review), [allocation]) = (reviewed, allocations)
        && review.invoices.iter().any(|invoice| invoice.invoice == allocation.invoice)
    {
        let mut shown =
            vec![Shown::new("Reference", "The recorded reference differs from the statement reference.")];
        shown.extend(review.receipts.iter().filter(|receipt| receipt.date_matches).map(|receipt| {
            Shown::new(
                "Existing receipt",
                format!("{} · {}", receipt.payment, receipt.buyer_title.as_deref().unwrap_or_default()),
            )
        }));
        return Ok(shown);
    }
    Err(Error::conflict("A recorded payment may already cover this statement line.")
        .recovery(
            "Review the existing payments and link the receipt for this transfer, or set the line aside.",
        )
        .data(json!({"code": "BANK_RECEIPT_CONFLICT"})))
}

fn receipt_view(db: &Connection, ws: &str, line: &str, matched: &Match) -> Result<ReceiptMatch> {
    let Match { payment, allocations, date_matches, reference_matches, reference_differs, status } = matched;
    let mut buyer = current_buyer(db, ws, docs::text(&payment.fields, "customer"))?;
    let mut invoices = Vec::with_capacity(allocations.len());
    for (id, minor) in allocations {
        let invoice = match objects::load_live(db, ws, id) {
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
            id: id.clone(),
            number: docs::text(&invoice.fields, "number").map(str::to_owned),
            buyer_id: here.as_ref().map(|b| b.id.clone()),
            buyer_title: here.map(|b| b.title),
            minor: *minor,
        });
    }
    // The selection identifies this pair without bringing the old receipt's private details
    // into the approval's generic record snapshot.
    let choice = util::sha256_hex(json!([ws, line, payment.id]).to_string().as_bytes());
    Ok(ReceiptMatch {
        payment: payment.id.clone(),
        choice,
        received_on: docs::text(&payment.fields, "received_on").unwrap_or_default().to_string(),
        date_matches: *date_matches,
        reference_matches: *reference_matches,
        reference_differs: *reference_differs,
        status: *status,
        invoices,
        buyer_id: buyer.as_ref().map(|b| b.id.clone()),
        buyer_title: buyer.map(|b| b.title),
        receipt_version: payment.version,
    })
}

fn prepared_review(db: &Connection, ws: &str, line: BankLine, matches: &[Match]) -> Result<BankReview> {
    let receipts = matches.iter().map(|m| receipt_view(db, ws, &line.id, m)).collect::<Result<Vec<_>>>()?;
    let invoices = if line.amount_minor > 0 {
        let eligible = suggestion_invoices(db, ws)?
            .into_iter()
            .filter(|(invoice, buyer)| {
                matches.iter().zip(&receipts).all(|(matched, receipt)| {
                    !matched.blocks_new_payment(std::iter::once(invoice.id.as_str()))
                        || matched.distinct_for(
                            receipt,
                            invoice,
                            buyer.as_ref().map(|buyer| buyer.id.as_str()),
                        )
                })
            })
            .collect::<Vec<_>>();
        suggestions_for(&line, &eligible)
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
    current_review(&snapshot, ws, open_line(&snapshot, ws, id)?)
}

fn stale() -> Error {
    Error::conflict("The statement or payment details changed since review.")
        .recovery("Open the statement line again and review the latest details.")
}

fn current_review(db: &Connection, ws: &str, line: BankLine) -> Result<BankReview> {
    let matches = possible_receipts(db, ws, &line)?;
    prepared_review(db, ws, line, &matches)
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
    let review = current_review(db, ws, line)?;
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
