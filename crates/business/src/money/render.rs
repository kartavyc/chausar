//! A printable, self-contained HTML invoice or credit note. No scripts, no outside requests.
//! Print it to PDF from any browser.

use super::docs::{minor, text};
use crate::objects::{self, Object};
use chausar_kernel::{Money, Result};
use rusqlite::Connection;
use serde_json::Value;

pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            _ => o.push(c),
        }
    }
    o
}

fn money(n: i64, cur: &str) -> String {
    Money::new(n, cur).map(|m| m.display()).unwrap_or_else(|_| format!("{n} {cur}"))
}

pub fn invoice_html(c: &Connection, ws: &str, doc: &Object) -> Result<String> {
    let w = chausar_kernel::base::workspace(c, ws)?;
    let f = &doc.fields;
    let cur = text(f, "currency").unwrap_or("INR");
    let kind = if doc.type_ == "credit_note" {
        "Credit note"
    } else if doc.state.as_deref() == Some("draft") {
        "Draft invoice"
    } else {
        "Tax invoice"
    };
    let customer = text(f, "customer").and_then(|id| objects::load(c, ws, id).ok());
    let bill_to = customer.as_ref().map(|o| {
        let mut s = esc(&o.title);
        for k in ["address", "email", "phone"] {
            if let Some(v) = text(&o.fields, k) {
                s += &format!("<br>{}", esc(v));
            }
        }
        s
    });
    let mut rows = String::new();
    for l in f.get("lines").and_then(Value::as_array).cloned().unwrap_or_default() {
        let g = |k: &str| l.get(k).and_then(Value::as_i64).unwrap_or(0);
        rows += &format!(
            "<tr><td>{}</td><td class=n>{}</td><td class=n>{}</td><td class=n>{}</td><td class=n>{}</td></tr>",
            esc(l.get("description").and_then(Value::as_str).unwrap_or("")),
            g("qty"),
            money(g("unit_minor"), cur),
            money(g("tax"), cur),
            money(g("total"), cur)
        );
    }
    let mut totals =
        format!("<tr><th>Before tax</th><td class=n>{}</td></tr>", money(minor(f, "taxable"), cur));
    if minor(f, "discount") > 0 {
        totals = format!("<tr><th>Discount</th><td class=n>-{}</td></tr>", money(minor(f, "discount"), cur))
            + &totals;
    }
    for t in f.get("tax_lines").and_then(Value::as_array).cloned().unwrap_or_default() {
        let name = t.get("label").and_then(Value::as_str).unwrap_or("Tax");
        let rate = t.get("rate_bps").and_then(Value::as_i64).unwrap_or(0);
        totals += &format!(
            "<tr><th>{} {}</th><td class=n>{}</td></tr>",
            esc(name),
            super::calc::pct(rate),
            money(t.get("amount").and_then(Value::as_i64).unwrap_or(0), cur)
        );
    }
    totals +=
        &format!("<tr class=total><th>Total</th><td class=n>{}</td></tr>", money(minor(f, "total"), cur));
    if doc.type_ == "invoice" && f.contains_key("balance") {
        totals += &format!(
            "<tr><th>Paid</th><td class=n>{}</td></tr><tr><th>Left to pay</th><td class=n>{}</td></tr>",
            money(minor(f, "paid") - minor(f, "refunded"), cur),
            money(minor(f, "balance"), cur)
        );
    }
    let meta = [
        ("Number", text(f, "number")),
        ("Issued", text(f, "issue_date")),
        ("Supplied", text(f, "supply_date")),
        ("Due", text(f, "due_date")),
        ("Your GSTIN", text(f, "seller_tax_id")),
        ("Customer GSTIN", text(f, "buyer_tax_id")),
        ("Place of supply", text(f, "place_of_supply")),
        ("Reason", text(f, "reason")),
    ]
    .iter()
    .filter_map(|(k, v)| v.map(|v| format!("<div><span>{k}</span> {}</div>", esc(v))))
    .collect::<String>();
    let void = if doc.state.as_deref() == Some("void") {
        "<p class=void>Void. This invoice was cancelled and is not payable.</p>"
    } else {
        ""
    };
    let notes = text(f, "notes").map(|n| format!("<p class=notes>{}</p>", esc(n))).unwrap_or_default();
    Ok(format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>{kind} {num}</title>
<style>body{{font:14px/1.5 system-ui,sans-serif;color:#1a1a1a;max-width:780px;margin:32px auto;padding:0 20px}}h1{{font-size:22px;margin:0}}
header{{display:flex;justify-content:space-between;gap:24px;margin-bottom:24px}}.meta div span{{color:#666;display:inline-block;min-width:120px}}
table{{width:100%;border-collapse:collapse;margin:16px 0}}th,td{{text-align:left;padding:6px 8px;border-bottom:1px solid #e5e5e5}}.n{{text-align:right;font-variant-numeric:tabular-nums}}
.totals{{width:auto;margin-left:auto}}.total th,.total td{{font-weight:600;border-top:2px solid #1a1a1a}}.void{{color:#b00020;font-weight:600}}.notes{{color:#444;white-space:pre-wrap}}
@media print{{body{{margin:0}}}}</style></head><body>
<header><div><h1>{kind}</h1><strong>{seller}</strong></div><div class=meta>{meta}</div></header>{void}
<section><span style="color:#666">Bill to</span><br>{bill_to}</section>
<table><thead><tr><th>Item</th><th class=n>Qty</th><th class=n>Unit</th><th class=n>Tax</th><th class=n>Amount</th></tr></thead><tbody>{rows}</tbody></table>
<table class=totals>{totals}</table>{notes}</body></html>"#,
        num = esc(text(f, "number").unwrap_or("")),
        seller = esc(&w.name),
        bill_to = bill_to.unwrap_or_default(),
    ))
}
