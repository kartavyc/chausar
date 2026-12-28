//! Billing identity for paper. Issued invoices, their corrections and receipts never read a live customer.

use super::docs::{billing_party, text};
use crate::objects::{self, Object};
use chausar_kernel::{Code, Error, Result, Tx};
use rusqlite::{Connection, OptionalExtension, params};

pub(crate) struct Buyer {
    pub name: String,
    pub street: Option<String>,
    locality: Option<String>,
}

impl Buyer {
    fn from_party(party: &Object) -> Self {
        let street = text(&party.fields, "address").filter(|s| !s.trim().is_empty()).map(str::to_string);
        let parts: Vec<_> = ["city", "region", "country"]
            .into_iter()
            .filter_map(|key| text(&party.fields, key).filter(|s| !s.trim().is_empty()))
            .collect();
        let locality = (!parts.is_empty()).then(|| parts.join(", "));
        Self { name: party.title.clone(), street, locality }
    }

    pub fn address(&self) -> Option<String> {
        match (&self.street, &self.locality) {
            (Some(street), Some(locality)) => Some(format!("{street}, {locality}")),
            (Some(part), None) | (None, Some(part)) => Some(part.clone()),
            (None, None) => None,
        }
    }

    fn payer(name: String) -> Self {
        Self { name, street: None, locality: None }
    }
}

fn remember(tx: &Tx, ws: &str, doc_id: &str, buyer: &Buyer) -> Result<()> {
    let rows = tx.execute(
        "INSERT INTO money_buyers(document_id, name, street, locality)
         SELECT id, ?3, ?4, ?5 FROM objects WHERE workspace_id=?1 AND id=?2",
        params![ws, doc_id, buyer.name, buyer.street, buyer.locality],
    )?;
    if rows == 1 { Ok(()) } else { Err(Error::not_found("record", doc_id)) }
}

pub(super) fn remember_invoice(tx: &Tx, ws: &str, doc_id: &str, party: &Object) -> Result<()> {
    remember(tx, ws, doc_id, &Buyer::from_party(party))
}

pub(super) fn remember_payer(tx: &Tx, ws: &str, doc_id: &str, party: &Object) -> Result<()> {
    remember(tx, ws, doc_id, &Buyer::payer(party.title.clone()))
}

pub(crate) fn live_party(c: &Connection, ws: &str, doc: &Object) -> Result<Option<Object>> {
    let Some(id) = text(&doc.fields, "customer") else { return Ok(None) };
    match billing_party(c, ws, id) {
        Ok(party) => Ok(Some(party)),
        Err(e) if e.code == Code::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

pub(crate) fn live(c: &Connection, ws: &str, doc: &Object) -> Result<Option<Buyer>> {
    Ok(live_party(c, ws, doc)?.as_ref().map(Buyer::from_party))
}

fn saved(c: &Connection, ws: &str, doc_id: &str, kind: &str) -> Result<Option<Buyer>> {
    Ok(c.prepare_cached(
        "SELECT b.name, b.street, b.locality FROM money_buyers b JOIN objects o ON o.id=b.document_id
         WHERE o.workspace_id=?1 AND o.id=?2 AND o.type=?3",
    )?
    .query_row(params![ws, doc_id, kind], |r| {
        Ok(Buyer { name: r.get(0)?, street: r.get(1)?, locality: r.get(2)? })
    })
    .optional()?)
}

fn legacy_paper() -> Error {
    Error::new(Code::NotAllowedNow, "The buyer details from the time of issue are unavailable.")
        .recovery("Use the original document if you saved a copy.")
}

/// An invoice owns the issue-time identity. A credit note carries the identity of that invoice.
pub(crate) fn invoice_history(c: &Connection, ws: &str, doc: &Object) -> Result<Option<Buyer>> {
    let id = if doc.type_ == "credit_note" { text(&doc.fields, "invoice") } else { Some(doc.id.as_str()) };
    match id {
        Some(id) => saved(c, ws, id, "invoice"),
        None => Ok(None),
    }
}

pub(super) fn invoice(c: &Connection, ws: &str, doc: &Object) -> Result<Option<Buyer>> {
    if super::paper::is_draft(doc) {
        return live(c, ws, doc);
    }
    invoice_history(c, ws, doc)?.map(Some).ok_or_else(legacy_paper)
}

/// An allocated payment names a payer only if every allocated invoice agrees with the payment.
/// Only the name is needed on a receipt, even when the invoice also keeps a postal address.
pub(super) fn receipt(c: &Connection, ws: &str, doc: &Object) -> Result<Option<Buyer>> {
    let Some(customer) = text(&doc.fields, "customer") else { return Ok(None) };
    let allocations = super::payments::allocations(doc);
    let Some(((first, _), rest)) = allocations.split_first() else {
        return saved(c, ws, &doc.id, "payment")?.map(Some).ok_or_else(legacy_paper);
    };
    for (id, _) in &allocations {
        let inv = objects::load(c, ws, id)?;
        if inv.type_ != "invoice" || text(&inv.fields, "customer") != Some(customer) {
            return Ok(None);
        }
    }
    let buyer = saved(c, ws, first, "invoice")?.ok_or_else(legacy_paper)?;
    for (id, _) in rest {
        let other = saved(c, ws, id, "invoice")?.ok_or_else(legacy_paper)?;
        if other.name != buyer.name {
            return Ok(None);
        }
    }
    Ok(Some(Buyer::payer(buyer.name)))
}
