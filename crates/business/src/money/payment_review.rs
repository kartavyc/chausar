//! Proof of receipt and the owner review that covers a payment change.

use super::docs::{minor, text};
use super::payments::{self, Allocation};
use super::reconcile::{self, BankLine, StatementSource};
use crate::objects::{self, Fields};
use crate::util::sha256_hex;
use chausar_kernel::approval::{self, ApprovalState};
use chausar_kernel::shown::Shown;
use chausar_kernel::{Actor, Code, Ctx, Error, Money, Op, Result, Tx};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

pub(crate) fn once(op: Op) -> Op {
    op.owners_yes("The owner reviews each payment change.").fixed_approval()
}

pub(super) fn reference(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|r| {
        !r.is_empty()
            && !r.chars().all(|c| matches!(c, '-' | '–' | '—'))
            && !["n/a", "na", "none", "null"].iter().any(|empty| r.eq_ignore_ascii_case(empty))
    })
}

/// Compare the resolved payment under the same write lock as save. A link can cover
/// several payments, and the date a person enters can differ from the original.
pub(super) fn check_manual(
    tx: &Tx,
    ws: &str,
    fields: &Fields,
    allocations: &[Allocation],
    reviewed: Option<&str>,
) -> Result<()> {
    let changed = || Error::conflict("The matching payments changed. Check the entries again.");
    let Some(wanted) = reference(text(fields, "reference")) else {
        return if reviewed.is_some() { Err(changed()) } else { Ok(()) };
    };
    let mut split: Vec<_> = allocations.iter().map(|a| (a.invoice.clone(), a.minor)).collect();
    split.sort_unstable();
    let mut query = tx.prepare_cached(&format!(
        "SELECT {} FROM objects p WHERE p.workspace_id=?1 AND p.type='payment'
           AND p.merged_into IS NULL AND p.archived_at IS NULL
           AND json_extract(p.fields,'$.amount.minor')=?2 AND json_extract(p.fields,'$.amount.currency')=?3
           AND json_extract(p.fields,'$.customer') IS ?4 AND json_extract(p.fields,'$.method')=?5
           AND json_extract(p.fields,'$.bank_line') IS NULL AND json_extract(p.fields,'$.evidence') IS NULL
           AND {} ORDER BY p.id",
        objects::COLS,
        objects::visible_sql("p")
    ))?;
    let rows = query.query_map(
        params![
            ws,
            minor(fields, "amount"),
            fields["amount"]["currency"].as_str(),
            text(fields, "customer"),
            text(fields, "method")
        ],
        objects::row,
    )?;
    let mut history = Vec::new();
    let mut matches = Vec::new();
    for row in rows {
        let p = row?;
        if reference(text(&p.fields, "reference")) != Some(wanted)
            || minor(&p.fields, "tds") != minor(fields, "tds")
        {
            continue;
        }
        let mut existing = payments::allocations(&p);
        existing.sort_unstable();
        if existing != split {
            continue;
        }
        // A reviewed repeat that was subsequently reversed must still invalidate its old review.
        history.push((p.id.clone(), p.state.clone()));
        if matches!(p.state.as_deref(), Some("pending" | "cleared")) {
            matches.push(json!({"payment":p.id,"received_on":text(&p.fields,"received_on"),"state":p.state}));
        }
    }
    if matches.is_empty() {
        return if reviewed.is_some() { Err(changed()) } else { Ok(()) };
    }
    let review = sha256_hex(&serde_json::to_vec(&(ws, fields, history))?);
    if reviewed == Some(&review) {
        return Ok(());
    }
    Err(Error::conflict("A payment with this reference and amount is already recorded.")
        .recovery("Check your bank or payment provider. Record another payment only if you received the money separately.")
        .data(json!({"code":"PAYMENT_DUPLICATE","review":review,"matches":matches})))
}

pub(super) enum Evidence {
    Manual,
    Bank(BankLine),
    Document { id: String, shown: Vec<Shown> },
}

impl Evidence {
    pub(super) fn read(
        c: &Ctx,
        db: &Connection,
        ws: &str,
        bank: Option<&str>,
        evidence: Option<&str>,
    ) -> Result<Self> {
        let bank = bank.map(str::trim).filter(|id| !id.is_empty());
        let evidence = evidence.map(str::trim).filter(|id| !id.is_empty());
        match (bank, evidence) {
            (Some(_), Some(_)) => Err(Error::invalid("Choose either a bank statement line or other payment evidence.")),
            (Some(id), None) => {
                let line = reconcile::open_line(db, ws, id)?;
                unused(db, ws, id)?;
                Ok(Self::Bank(line))
            }
            (None, Some(id)) => {
                // Also used by approved jobs, which dispatch after policy rather than re-entering the
                // general reader checks. Check again inside the transaction that posts the payment.
                if !c.k.reader_can_see(db, &c.actor, id)? {
                    return Err(Error::not_found("payment evidence", id));
                }
                let shown = document(db, ws, id)?.ok_or_else(|| Error::not_found("payment evidence", id))?;
                unused(db, ws, id)?;
                Ok(Self::Document { id: id.to_string(), shown })
            }
            (None, None) if needs_review(c) => Err(Error::new(Code::Missing, "Say what shows this money arrived.")
                .recovery("Give bank_line (a bank statement line) or evidence (the id of the message or file that shows the payment).")),
            (None, None) => Ok(Self::Manual),
        }
    }

    pub(super) fn is_manual(&self) -> bool {
        matches!(self, Self::Manual)
    }

    pub(super) fn bank_id(&self) -> Option<&str> {
        match self {
            Self::Bank(line) => Some(&line.id),
            _ => None,
        }
    }

    pub(super) fn bank_date(&self) -> Option<&str> {
        match self {
            Self::Bank(line) => Some(&line.on_date),
            _ => None,
        }
    }

    pub(super) fn bank_currency(&self) -> Option<String> {
        match self {
            Self::Bank(line) => Some(line.currency.clone()),
            _ => None,
        }
    }

    pub(super) fn document_id(&self) -> Option<&str> {
        match self {
            Self::Document { id, .. } => Some(id),
            _ => None,
        }
    }

    pub(super) fn check_payment(
        &self,
        db: &Connection,
        ws: &str,
        received: &Money,
        date: &str,
        allocations: &[Allocation],
        review: Option<&str>,
    ) -> Result<Vec<Shown>> {
        if let Self::Bank(line) = self {
            if line.amount_minor != received.minor
                || line.currency != received.currency
                || line.on_date != date
            {
                return Err(Error::invalid(
                    "The bank statement line must show the same amount received, currency and date.",
                ));
            }
            return reconcile::check_new_payment(db, ws, line, allocations, review);
        }
        Ok(Vec::new())
    }

    pub(super) fn shown(&self) -> Vec<Shown> {
        match self {
            Self::Manual => vec![],
            Self::Bank(line) => bank_shown(line),
            Self::Document { shown, .. } => shown.clone(),
        }
    }
}

pub(super) fn bank_shown(line: &BankLine) -> Vec<Shown> {
    let mut shown = vec![Shown::new("Bank statement line", format!("{} · {}", line.id, line.description))];
    let source = match line.source {
        StatementSource::OwnerCsv => Shown::new("Statement source", "Owner-supplied CSV"),
        StatementSource::ImportedCsv => Shown::new("Statement source", "Imported CSV"),
    };
    shown.push(source);
    shown.extend(line.reference.as_deref().map(|reference| Shown::new("Bank reference", reference)));
    shown
}

// The review proof binds the candidates. Keep their private details out of the question.
pub(crate) fn review_shown(db: &Connection, ws: &str, id: &str) -> Result<Vec<Shown>> {
    let line = reconcile::open_line(db, ws, id)?;
    let mut shown = bank_shown(&line);
    shown.push(Shown::new("Statement date", &line.on_date));
    shown.push(Shown::money("Statement amount", &Money::new(line.amount_minor, &line.currency)?));
    shown.push(Shown::new(
        "After your yes",
        "The requester can read this line and any possible receipt, invoice and customer matches. No records will change.",
    ));
    Ok(shown)
}

fn unused(db: &Connection, ws: &str, id: &str) -> Result<()> {
    // The record remains the claim even if the payment is later reversed or the cheque bounces.
    // Include legacy records and use the same check for both entry points under the write lock.
    if db.query_row(
        "SELECT EXISTS(SELECT 1 FROM objects WHERE workspace_id=?1 AND type='payment'
         AND (trim(json_extract(fields,'$.evidence'))=?2 OR trim(json_extract(fields,'$.bank_line'))=?2))",
        [ws, id],
        |r| r.get::<_, bool>(0),
    )? {
        return Err(Error::conflict("This evidence has already been used to record a payment."));
    }
    Ok(())
}

fn has_table(db: &Connection, name: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?)",
        [name],
        |r| r.get(0),
    )?)
}

fn document(db: &Connection, ws: &str, id: &str) -> Result<Option<Vec<Shown>>> {
    if has_table(db, "files")?
        && let Some((version, hash, size)) = db
            .query_row(
                "SELECT version, sha256, size FROM files WHERE workspace_id=?1 AND id=?2",
                [ws, id],
                |r| Ok((r.get::<_, u32>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?)),
            )
            .optional()?
    {
        let path = chausar_files::store::copyable_revision(db, ws, id, version, &hash)?;
        return Ok(path.filter(|_| size > 0).map(|path| {
            vec![
                Shown::new("Evidence file", format!("{id} · {path}")),
                Shown::file(&path, size.unsigned_abs(), &hash),
            ]
        }));
    }
    if has_table(db, "inbox_messages")?
        && let Some((body, attachments)) = db.query_row(
            "SELECT text, attachments FROM inbox_messages WHERE workspace_id=?1 AND id=?2 AND direction='in'",
            [ws, id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        ).optional()?
        && (!body.trim().is_empty() || attachments != "[]")
    {
        return Ok(Some(message(Shown::new("Incoming payment message", id), &body, &attachments)));
    }
    if has_table(db, "messages")?
        && let Some(body) = db
            .query_row(
                "SELECT text FROM messages WHERE workspace_id=?1 AND id=?2 AND state='complete'
             AND sender IN ('owner','person') AND length(trim(text))>0",
                [ws, id],
                |r| r.get::<_, String>(0),
            )
            .optional()?
    {
        return Ok(Some(message(Shown::new("Message from a person", id), &body, "")));
    }
    Ok(None)
}

fn message(mut source: Shown, body: &str, attachments: &str) -> Vec<Shown> {
    source.digest = Some(sha256_hex(serde_json::json!([body, attachments]).to_string().as_bytes()));
    vec![source, Shown::new("Message", body)]
}

fn needs_review(c: &Ctx) -> bool {
    matches!(c.actor, Actor::Agent { .. } | Actor::Workflow { .. })
}

pub(crate) fn approved(
    c: &Ctx,
    tx: &Tx,
    ws: &str,
    tool: &str,
    shown: Option<&[Shown]>,
) -> Result<Option<String>> {
    approved_with_allocations(c, tx, ws, tool, shown, &[])
}

pub(super) fn approved_with_allocations(
    c: &Ctx,
    tx: &Tx,
    ws: &str,
    tool: &str,
    shown: Option<&[Shown]>,
    allocations: &[Allocation],
) -> Result<Option<String>> {
    if !needs_review(c) {
        return Ok(None);
    }
    let a = c.approval().map(|id| approval::get(tx, id)).transpose()?;
    let Some(mut a) = a.filter(|a| {
        a.workspace_id == ws
            && a.tool == tool
            && a.state == ApprovalState::Approved
            && a.facts.bound.is_some()
    }) else {
        return Err(Error::new(Code::Denied, "This payment change needs its own approval."));
    };
    // Use the invoices about to be written, including for approvals saved before policy
    // recorded every allocation.
    if let Some((first, rest)) = allocations.split_first() {
        a.facts.object_id = Some(first.invoice.clone());
        a.facts.object_ids = rest.iter().map(|a| a.invoice.clone()).collect();
    }
    if let Some(refusal) = approval::policy_denial(c, tx, tool, &a.facts, &a.agents)? {
        return Err(refusal);
    }
    if let Some(shown) = shown {
        let reviewed = a.facts.shown.iter().map(shown_terms);
        if !shown.iter().map(shown_terms).eq(reviewed) {
            return Err(Error::conflict("The payment details changed after approval."));
        }
    }
    Ok(Some(format!("approval:{}", a.id)))
}

fn shown_terms(s: &Shown) -> (&str, &str, Option<&str>, Option<&str>) {
    (&s.label, &s.text, s.before.as_deref(), s.digest.as_deref())
}
