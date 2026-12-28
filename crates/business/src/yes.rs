//! What a person reads before a yes about a record or a money document, and how a yes is tied to a
//! record (docs/design/what-a-yes-covers.md). The kernel binds the yes; this says the words.

use crate::money::{buyer, docs, paper};
use crate::objects::Fields;
use crate::{objects, util};
use chausar_kernel::shown::{Item, Shown, Stamp, bookkeeping, short};
use chausar_kernel::{Code, Ctx, Error, Money, Result};
use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub mod work;

/// A record as a yes is tied to it: its kind, state and every field, an invoice's lines one by one,
/// so a change says which field went from what to what. Counters and times it was touched are left
/// out; they change by themselves.
pub fn stamp(c: &Connection, ws: &str, id: &str) -> Result<Option<Stamp>> {
    type StampRow = (String, String, String, Option<String>, Option<i64>, Option<String>);
    let row: Option<StampRow> = c
        .query_row(
            &format!(
                "SELECT type, title, fields, state, archived_at, merged_into FROM objects o
                      WHERE id=? AND workspace_id=? AND {}",
                objects::visible_sql("o")
            ),
            [id, ws],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        )
        .optional()?;
    let Some((kind, title, fields, state, archived, merged)) = row else { return Ok(None) };
    let mut full = BTreeMap::new();
    full.insert("state".to_string(), state.unwrap_or_default());
    full.insert("archived".to_string(), if archived.is_some() { "yes" } else { "no" }.to_string());
    if let Some(m) = merged {
        full.insert("merged into".to_string(), m);
    }
    // Fields that cannot be read are no stamp of anything: a yes is not tied to them.
    let fields: Value = serde_json::from_str(&fields).map_err(|_| {
        Error::new(Code::Conflict, "This record cannot be read, so nothing about it can be agreed to.")
            .recovery("Open the record and save it again.")
    })?;
    flatten("", &fields, &mut full);
    let mut whole = Sha256::new();
    for (k, v) in &full {
        whole.update(k.as_bytes());
        whole.update([0]);
        whole.update(v.as_bytes());
        whole.update([1]);
    }
    Ok(Some(Stamp {
        id: id.to_string(),
        kind,
        name: Some(title).filter(|t| !t.is_empty()),
        values: full.iter().map(|(k, v)| (k.clone(), short(k, v))).collect(),
        version: hex::encode(whole.finalize()),
    }))
}
fn flatten(at: &str, v: &Value, out: &mut BTreeMap<String, String>) {
    let key =
        |k: &str| if at.is_empty() { k.replace('_', " ") } else { format!("{at} {}", k.replace('_', " ")) };
    match v {
        Value::Object(o) if o.contains_key("minor") && o.contains_key("currency") => {
            out.insert(at.to_string(), money(v));
        }
        Value::Object(o) => {
            for (k, x) in o.iter().filter(|(k, _)| !bookkeeping(k)) {
                flatten(&key(k), x, out);
            }
        }
        Value::Array(a) => {
            for (i, x) in a.iter().enumerate() {
                flatten(&format!("{at} {}", i + 1), x, out);
            }
        }
        Value::Null => {}
        Value::String(s) => {
            out.insert(at.to_string(), s.clone());
        }
        x => {
            out.insert(at.to_string(), x.to_string());
        }
    }
}
fn money(v: &Value) -> String {
    serde_json::from_value::<Money>(v.clone()).map(|m| m.display()).unwrap_or_else(|_| v.to_string())
}
fn amount(minor: i64, currency: &str) -> String {
    Money::new(minor, currency).map(|m| m.display()).unwrap_or_else(|_| format!("{minor} {currency}"))
}
fn field_money(f: &Fields, k: &str, cur: &str) -> String {
    amount(docs::minor(f, k), cur)
}

/// Who a document is for, by name: the customer's record when it names one.
fn customer(c: &Connection, ws: &str, f: &Fields) -> String {
    let who = docs::text(f, "customer").unwrap_or_default();
    objects::load(c, ws, who)
        .map(|o| o.title)
        .ok()
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| who.to_string())
}

/// The invoice a call names, or why it cannot be read: not found, or not an invoice.
fn invoice(db: &Connection, ws: &str, v: &Value, key: &str) -> Result<objects::Object> {
    let id = v.get(key).and_then(Value::as_str).unwrap_or_default();
    let o = objects::load(db, ws, id)?;
    if o.type_ != "invoice" {
        return Err(Error::invalid("That is not an invoice."));
    }
    Ok(o)
}

/// An invoice as it would be issued: who, every line, tax, total, the date, the due date and the
/// number it would take. Made from the draft itself, never from the request.
pub async fn invoice_issue(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let ws = c.workspace()?.to_string();
    let now = c.k.clock().now();
    c.read(|db| {
        let o = invoice(db, &ws, &v, "id")?;
        if o.state.as_deref() != Some("draft") {
            return Err(Error::new(Code::NotAllowedNow, "Only a draft can be issued."));
        }
        let place = util::place(db, &ws)?;
        let day = match v.get("issue_date").and_then(Value::as_str) {
            Some(d) => util::parse_date(d)?,
            None => place.day(now),
        };
        let due_days = o.fields.get("due_days").and_then(Value::as_i64).unwrap_or(7);
        let due = day + chrono::Days::new(due_days.max(0) as u64);
        let fy = place.fy(day);
        let last: i64 = db
            .query_row(
                "SELECT last FROM money_series WHERE workspace_id=? AND series='INV' AND period=?",
                [&ws, &fy],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(0);
        let mut out = vec![Shown::new("Customer", customer(db, &ws, &o.fields))];
        out.extend(lines(&o)?);
        out.extend(totals(&o));
        out.push(Shown::new("Issue date", util::fmt_date(day)));
        out.push(Shown::new("Due", format!("{} ({due_days} days)", util::fmt_date(due))));
        out.push(Shown::new("Number", format!("INV/{fy}/{:04}, the next in the series", last + 1)));
        out.extend(printed(db, &ws, &o)?);
        Ok(out)
    })
}
/// Every line, or a refusal: no lines at all is an empty list, lines that cannot be read are not.
fn lines(o: &objects::Object) -> Result<Vec<Shown>> {
    let cur = docs::currency(o);
    let lines: Vec<crate::money::calc::Line> = match o.fields.get("lines") {
        None | Some(Value::Null) => vec![],
        Some(l) => serde_json::from_value(l.clone()).map_err(|_| {
            Error::new(Code::Conflict, "The lines of this invoice cannot be read, so nobody was asked.")
                .recovery("Open the invoice and save its lines again.")
        })?,
    };
    Ok(lines
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let mut t = format!(
                "{}: {} × {} = {}",
                l.description,
                l.qty,
                amount(l.unit_minor, &cur),
                amount(l.total, &cur)
            );
            // The printed copy has a tax column on every line, nought included (finding 52).
            t += &format!(", tax {}", amount(l.tax, &cur));
            if l.tax_bps > 0 {
                t += &format!(" at {}", crate::money::calc::pct(l.tax_bps));
            }
            if l.discount > 0 {
                t += &format!(", discount {}", amount(l.discount, &cur));
            }
            Shown::new(format!("Line {}", i + 1), t)
        })
        .collect())
}
fn totals(o: &objects::Object) -> Vec<Shown> {
    let cur = docs::currency(o);
    // The totals as the printed copy has them: before tax, any discount, each tax by name, total.
    let mut out = vec![];
    if docs::minor(&o.fields, "discount") > 0 {
        out.push(Shown::new("Discount", format!("-{}", field_money(&o.fields, "discount", &cur))));
    }
    out.push(Shown::new("Before tax", field_money(&o.fields, "taxable", &cur)));
    let named = o.fields.get("tax_lines").and_then(Value::as_array).cloned().unwrap_or_default();
    for t in &named {
        let name = t.get("label").and_then(Value::as_str).unwrap_or("Tax");
        let rate = crate::money::calc::pct(t.get("rate_bps").and_then(Value::as_i64).unwrap_or(0));
        let sum = amount(t.get("amount").and_then(Value::as_i64).unwrap_or(0), &cur);
        out.push(Shown::new("Tax", format!("{name} {rate}: {sum}")));
    }
    if named.is_empty() && docs::minor(&o.fields, "tax") != 0 {
        out.push(Shown::new("Tax", field_money(&o.fields, "tax", &cur)));
    }
    out.push(Shown::new("Total", field_money(&o.fields, "total", &cur)));
    out
}
/// The document a step acts on: its number, who, how much and what is paid.
fn document(db: &Connection, ws: &str, o: &objects::Object) -> Result<Vec<Shown>> {
    let cur = docs::currency(o);
    let buyer = if paper::is_draft(o) { buyer::live(db, ws, o)? } else { buyer::invoice_history(db, ws, o)? };
    let mut out = vec![
        Shown::new(
            "Invoice",
            docs::text(&o.fields, "number").map_or_else(|| format!("Draft ({})", o.id), str::to_string),
        ),
        Shown::new("Customer", buyer.map(|b| b.name).unwrap_or_default()),
    ];
    out.extend(totals(o));
    if docs::minor(&o.fields, "paid") != 0 {
        out.push(Shown::new("Paid so far", field_money(&o.fields, "paid", &cur)));
    }
    Ok(out)
}
fn reason(v: &Value) -> Shown {
    Shown::new("Reason", v.get("reason").and_then(Value::as_str).unwrap_or_default())
}
/// Voiding: which invoice, for whom and how much, and why.
pub async fn invoice_void(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let ws = c.workspace()?.to_string();
    c.read(|db| {
        let o = invoice(db, &ws, &v, "id")?;
        let mut out = document(db, &ws, &o)?;
        // The lines the customer's copy lists, after who it is for.
        out.splice(2..2, lines(&o)?);
        out.extend(printed(db, &ws, &o)?);
        out.push(reason(&v));
        Ok(out)
    })
}
/// A credit note: on which invoice, how much before tax (or all that is left), and why.
pub async fn credit_note(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let ws = c.workspace()?.to_string();
    c.read(|db| {
        let o = invoice(db, &ws, &v, "invoice")?;
        let cur = docs::currency(&o);
        let mut out = document(db, &ws, &o)?;
        // The lines the customer's copy lists, after who it is for.
        out.splice(2..2, lines(&o)?);
        out.extend(printed(db, &ws, &o)?);
        out.push(Shown::new(
            "Credit before tax",
            match v.get("taxable_minor").and_then(Value::as_i64) {
                Some(n) => amount(n, &cur),
                None => "everything not yet credited".into(),
            },
        ));
        out.push(reason(&v));
        Ok(out)
    })
}

/// What forgetting a person takes away, as items: every record recognised as them (tied to its
/// stamp, so a record changed or added since is a different question), every address and every
/// published copy.
pub fn forgotten(
    k: &chausar_kernel::Kernel,
    c: &Connection,
    f: &chausar_kernel::forget::Forget,
) -> Result<Vec<Item>> {
    let mut out = vec![];
    for id in f.ids() {
        let s = k.stamp(c, &f.workspace_id, id)?;
        let o = objects::load_visible(c, &f.workspace_id, id).ok();
        out.push(Item {
            id: id.to_string(),
            version: s.map(|s| s.version).unwrap_or_default(),
            name: o
                .as_ref()
                .map(|o| o.title.clone())
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| id.to_string()),
            detail: o
                .map(|o| format!("a {} record with its history", o.type_.replace('_', " ")))
                .unwrap_or_else(|| "a record".into()),
            ..Default::default()
        });
    }
    for a in f.keys() {
        out.push(Item {
            id: format!("address:{a}"),
            version: String::new(),
            name: a,
            detail: "an address".into(),
            ..Default::default()
        });
    }
    for cp in &f.copies {
        out.push(Item {
            id: format!("copy:{}:{}", cp.type_, cp.key),
            version: String::new(),
            name: cp.key.clone(),
            detail: format!("a published {}", cp.type_.replace('_', " ")),
            ..Default::default()
        });
    }
    for file in crate::privacy::drafts::plan(c, f)?.files() {
        out.push(Item {
            id: file.id.clone(),
            version: format!("{}:{}", file.version, file.sha256),
            name: file.path.clone(),
            detail: "a generated draft preview with its earlier versions".into(),
            ..Default::default()
        });
    }
    Ok(out)
}

/// `privacy.forget`: who, and everything recognised as them that goes, with what stays and why.
pub async fn forget(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let ws = c.workspace()?.to_string();
    let subject = v.get("subject").and_then(Value::as_str).unwrap_or_default().to_string();
    c.read(|db| {
        let start = crate::privacy::who(db, &ws, &subject)?;
        let found = c.k.recognise(db, &start)?;
        let mut out =
            chausar_kernel::shown::all_of("Forgotten for good", &forgotten(&c.k, db, &found)?, None)?;
        out.push(Shown::new("Stays", crate::privacy::retention::BILLING_DETAILS));
        for item in crate::privacy::drafts::plan(db, &found)?.stays {
            out.push(Shown::new("Stays", format!("{} — {}", item.what, item.why)));
        }
        out.push(Shown::new("Addresses", "A one-way fingerprint keeps them from being contacted again."));
        Ok(out)
    })
}

/// Records as items of an "all of it" question, each tied to its stamp. A record that is gone is
/// still an item, so its going changes the question.
pub fn records(c: &Connection, ws: &str, ids: &[String], detail: &str) -> Result<Vec<Item>> {
    let mut out = vec![];
    for id in ids {
        objects::check_not_forgotten(c, ws, id)?;
        let s = stamp(c, ws, id)?;
        out.push(Item {
            id: id.clone(),
            version: s.as_ref().map(|s| s.version.clone()).unwrap_or_else(|| "gone".into()),
            name: s
                .as_ref()
                .and_then(|s| s.name.clone())
                .unwrap_or_else(|| "A record that is no longer here".into()),
            detail: detail.to_string(),
            ..Default::default()
        });
    }
    Ok(out)
}
fn strings(v: &Value, k: &str) -> Vec<String> {
    v.get(k)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect()
}

/// `objects.erase_fields`: every record whose fields are emptied, tied to how each is now.
pub fn erased(c: &Connection, ws: &str, ids: &[String]) -> Result<Vec<Item>> {
    records(c, ws, ids, "")
}
pub async fn erase(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let ws = c.workspace()?.to_string();
    let (ids, fields) = (strings(&v, "ids"), strings(&v, "fields"));
    let items = c.read(|db| erased(db, &ws, &ids))?;
    let mut out = chausar_kernel::shown::all_of("Fields emptied for good on", &items, None)?;
    out.push(Shown::new("Fields", fields.join(", ")));
    Ok(out)
}

/// `objects.merge`: the record kept, each duplicate folded into it, and every record that points
/// at a duplicate and so moves over, each tied to how it is now.
pub fn merged(c: &Connection, ws: &str, into: &str, from: &[String]) -> Result<Vec<Item>> {
    let mut out = records(c, ws, &[into.to_string()], "kept, its values win")?;
    for f in from.iter().filter(|f| *f != into) {
        out.extend(records(c, ws, std::slice::from_ref(f), "folded in and archived")?);
        crate::merge::check_links(c, ws, f)?;
        let moving: Vec<String> = crate::merge::pointing(c, ws, f)?.into_iter().map(|p| p.0).collect();
        out.extend(records(c, ws, &moving, "moves over")?);
    }
    Ok(out)
}
pub async fn merge(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let ws = c.workspace()?.to_string();
    let into = v.get("into").and_then(Value::as_str).unwrap_or_default().to_string();
    let from = strings(&v, "from");
    let items = c.read(|db| {
        if c.bound() {
            for id in std::iter::once(&into).chain(&from) {
                objects::load_live(db, &ws, id)?;
            }
        }
        merged(db, &ws, &into, &from)
    })?;
    let mut out = chausar_kernel::shown::all_of("Records in the merge", &items, None)?;
    out.push(Shown::new("Undo", "It can be undone with Undo merge, except for a record changed since"));
    Ok(out)
}

/// `money.offer_send`: the offer as it goes out, line by line, and the number it takes.
pub async fn offer_send(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let ws = c.workspace()?.to_string();
    c.read(|db| {
        let id = v.get("id").and_then(Value::as_str).unwrap_or_default();
        let o = docs::load_typed(db, &ws, id, "offer")?;
        let number = docs::text(&o.fields, "number")
            .map_or_else(|| "It takes the next offer number".to_string(), str::to_string);
        let mut out = vec![Shown::new("Offer", number), Shown::new("Customer", customer(db, &ws, &o.fields))];
        out.extend(lines(&o)?);
        out.extend(totals(&o));
        out.extend(printed(db, &ws, &o)?);
        out.push(Shown::new(
            "Message",
            "This marks it sent. The message itself goes from the inbox, which asks on its own",
        ));
        Ok(out)
    })
}

/// `money.refund_record`: which payment, how much is recorded as paid back, against which invoice.
pub async fn refund(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let ws = c.workspace()?.to_string();
    c.read(|db| {
        let i: crate::money::payments::RefundInput = serde_json::from_value(v.clone())
            .map_err(|_| Error::invalid("Say which payment and how much was paid back."))?;
        let p = docs::load_typed(db, &ws, &i.payment, "payment")?;
        let cur = p
            .fields
            .get("amount")
            .and_then(|a| a.get("currency"))
            .and_then(Value::as_str)
            .unwrap_or("INR")
            .to_string();
        let amount = i.amount.get(&cur, "amount refunded")?;
        let mut out = vec![
            Shown::new(
                "Payment",
                format!("{} from {}", field_money(&p.fields, "amount", &cur), customer(db, &ws, &p.fields)),
            ),
            Shown::money("Paid back", &Money::new(amount, &cur)?),
        ];
        if let Some(inv) = &i.invoice {
            out.push(Shown::new(
                "Invoice",
                objects::load(db, &ws, inv).map(|o| o.title).unwrap_or_else(|_| inv.clone()),
            ));
        }
        out.push(Shown::new("Money", "Chausar records it. It does not move the money"));
        Ok(out)
    })
}

/// Everything the customer's copy prints besides the lines and totals, in the words it prints them
/// (`money::render`): who it is from, the number and dates, both tax ids, the place of supply, the
/// reason, the customer's name and addresses, the notes and the terms. A question about an invoice,
/// a credit note or an offer shows all of it, so a bank account in the notes is read before the
/// yes (safety review six, finding 52). A test compares this with the printed page.
pub fn printed(db: &Connection, ws: &str, o: &objects::Object) -> Result<Vec<Shown>> {
    let f = &o.fields;
    let mut out = vec![Shown::new("From", chausar_kernel::base::workspace(db, ws)?.name)];
    for (label, k) in [
        ("Number", "number"),
        ("Issued", "issue_date"),
        ("Supplied", "supply_date"),
        ("Due", "due_date"),
        ("Valid until", "valid_until"),
        ("Your GSTIN", "seller_tax_id"),
        ("Customer GSTIN", "buyer_tax_id"),
        ("Place of supply", "place_of_supply"),
        ("Reason", "reason"),
    ] {
        if let Some(v) = docs::text(f, k) {
            out.push(Shown::new(label, v));
        }
    }
    if matches!(o.type_.as_str(), "invoice" | "credit_note") {
        let buyer =
            if paper::is_draft(o) { buyer::live(db, ws, o)? } else { buyer::invoice_history(db, ws, o)? };
        if let Some(buyer) = buyer {
            let address = buyer.address();
            let mut to = buyer.name;
            if let Some(address) = address {
                to.push_str(", ");
                to.push_str(&address);
            }
            out.push(Shown::new("Bill to", to));
        }
    } else if let Some(c) = buyer::live_party(db, ws, o)? {
        let mut to = vec![c.title.clone()];
        for k in ["address", "email", "phone"] {
            if let Some(v) = docs::text(&c.fields, k) {
                to.push(v.to_string());
            }
        }
        out.push(Shown::new("Bill to", to.join(", ")));
    }
    if let Some(n) = docs::text(f, "notes") {
        out.push(Shown::new("Notes, printed for the customer", n));
    }
    if let Some(t) = docs::text(f, "terms") {
        out.push(Shown::new("Terms, printed for the customer", t));
    }
    Ok(out)
}
