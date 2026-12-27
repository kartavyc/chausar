//! An issued document on paper: invoice, credit note, quote or receipt, made by code from the record
//! and nothing else. What an Indian tax invoice must hold (rule 46 of the CGST Rules, 2017: number
//! and date, both parties with address and GSTIN, HSN or SAC, taxable value, rate and amount of each
//! tax, place of supply, whether tax is payable on reverse charge) is checked first, and what the
//! record does not know is listed, never printed as an empty box. Other countries show the same with
//! the tax id the record has. The page is self-contained HTML; a browser prints it.

use super::docs::{minor, text};
use super::render::esc;
use crate::objects::{self, Object};
use chausar_kernel::{Money, Result};
use rusqlite::Connection;
use serde_json::{Value, json};

/// How a document stands on paper.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Invoice,
    CreditNote,
    Quote,
    Receipt,
}
impl Kind {
    pub fn of(o: &Object) -> Option<Kind> {
        Some(match o.type_.as_str() {
            "invoice" => Kind::Invoice,
            "credit_note" => Kind::CreditNote,
            "offer" => Kind::Quote,
            "payment" => Kind::Receipt,
            _ => return None,
        })
    }
    fn title(self) -> &'static str {
        match self {
            Kind::Invoice => "Tax invoice",
            Kind::CreditNote => "Credit note",
            Kind::Quote => "Quote",
            Kind::Receipt => "Receipt",
        }
    }
    /// A short word for the file's name.
    pub fn slug(self) -> &'static str {
        match self {
            Kind::Invoice => "Invoice",
            Kind::CreditNote => "Credit note",
            Kind::Quote => "Quote",
            Kind::Receipt => "Receipt",
        }
    }
}

/// Not yet issued: it still changes, so its paper says so across the page.
pub fn is_draft(o: &Object) -> bool {
    o.state.as_deref() == Some("draft")
}

fn party(c: &Connection, ws: &str, f: &objects::Fields, key: &str) -> Option<Object> {
    text(f, key).and_then(|id| objects::load(c, ws, id).ok())
}

fn address_of(o: &Object) -> Option<String> {
    let f = &o.fields;
    let parts: Vec<&str> =
        ["address", "city", "region", "country"].iter().filter_map(|k| text(f, k)).collect();
    (!parts.is_empty()).then(|| parts.join(", "))
}

/// The record's fields; a credit note also carries what its invoice says (the supplier's and the
/// customer's tax numbers, place of supply) and which invoice it is against, as rule 53 asks.
fn fields_of(c: &Connection, ws: &str, doc: &Object) -> objects::Fields {
    let mut f = doc.fields.clone();
    if doc.type_ == "credit_note"
        && let Some(inv) = text(&doc.fields, "invoice").and_then(|id| objects::load(c, ws, id).ok())
    {
        for k in ["seller_tax_id", "buyer_tax_id", "place_of_supply", "reverse_charge", "tax_treatment"] {
            if !f.contains_key(k)
                && let Some(v) = inv.fields.get(k)
            {
                f.insert(k.into(), v.clone());
            }
        }
        if let Some(n) = text(&inv.fields, "number") {
            f.insert("against_number".into(), json!(n));
        }
        if let Some(d) = text(&inv.fields, "issue_date") {
            f.insert("against_date".into(), json!(d));
        }
    }
    f
}

/// What the record lacks for this paper, in the owner's words, one line each. Empty when it is whole.
pub fn missing(c: &Connection, ws: &str, doc: &Object) -> Result<Vec<String>> {
    let Some(kind) = Kind::of(doc) else { return Ok(vec![]) };
    let w = chausar_kernel::base::workspace(c, ws)?;
    let merged = fields_of(c, ws, doc);
    let f = &merged;
    let who = party(c, ws, f, "customer");
    let mut out = Vec::new();
    if kind == Kind::Receipt {
        if who.is_none() {
            out.push("Who the payment came from".to_string());
        }
        return Ok(out);
    }
    if who.is_none() {
        out.push("The customer's name".into());
    }
    let india = text(f, "currency").unwrap_or("INR") == "INR";
    if kind == Kind::Quote {
        return Ok(out);
    }
    if india {
        // Rule 46 (b): at most sixteen characters, letters, numerals, hyphen and slash, unique for a financial year.
        let number = text(f, "number").unwrap_or("");
        if number.is_empty() {
            out.push("An invoice number".into());
        } else if number.chars().count() > 16
            || !number.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '/')
        {
            out.push("An invoice number of at most 16 letters, numbers, hyphens or slashes".into());
        }
        if text(f, "issue_date").is_none() {
            out.push("The date of issue".into());
        }
    }
    if w.settings.get("address").and_then(Value::as_str).is_none_or(|a| a.trim().is_empty()) {
        out.push("Your business address (Settings)".into());
    }
    // A city is not an address: rule 46 asks for the recipient's address.
    if who.as_ref().and_then(|o| text(&o.fields, "address")).is_none() {
        out.push("The customer's address".into());
    }
    // No tax charged (a business that is not registered, or a supply with no tax): there is no GSTIN to
    // print, no place of supply to decide the tax by, and no reverse-charge answer to give. The owner's
    // answer to "how is tax added" is what says so; it is never guessed from a missing GSTIN.
    let taxed = text(f, "tax_treatment").unwrap_or("none") != "none";
    if taxed && text(f, "seller_tax_id").is_none() {
        out.push(if india { "Your GSTIN" } else { "Your tax number" }.into());
    }
    if india && taxed {
        if text(f, "place_of_supply").is_none() {
            out.push("Place of supply".into());
        }
        if text(f, "buyer_tax_id").is_none() && minor(f, "total") > 5_000_000 {
            out.push("The customer's GSTIN, or a note that they have none (needed above ₹50,000)".into());
        }
        // Rule 53 (credit notes) does not ask for these two; rule 46 (invoices) does.
        let lines = f.get("lines").and_then(Value::as_array).cloned().unwrap_or_default();
        if kind == Kind::Invoice
            && lines.iter().any(|l| l.get("code").and_then(Value::as_str).is_none_or(str::is_empty))
        {
            out.push("An HSN or SAC code on each line".into());
        }
        if kind == Kind::Invoice && f.get("reverse_charge").and_then(Value::as_bool).is_none() {
            out.push("Whether tax is payable on reverse charge".into());
        }
    }
    Ok(out)
}

/// An amount with all of its decimals, so a column of them lines up: ₹2,499.00, not ₹2,499.
fn money_text(n: i64, cur: &str) -> String {
    let Ok(m) = Money::new(n, cur) else { return format!("{n} {cur}") };
    let shown = m.display();
    let exp = chausar_kernel::money::exponent(cur) as usize;
    if exp > 0 && !shown.contains('.') { format!("{shown}.{}", "0".repeat(exp)) } else { shown }
}

/// The name of a GST state or union territory from its two-digit code (the first two characters of a GSTIN).
pub(crate) fn state_of(code: &str) -> Option<&'static str> {
    Some(match code {
        "01" => "Jammu and Kashmir",
        "02" => "Himachal Pradesh",
        "03" => "Punjab",
        "04" => "Chandigarh",
        "05" => "Uttarakhand",
        "06" => "Haryana",
        "07" => "Delhi",
        "08" => "Rajasthan",
        "09" => "Uttar Pradesh",
        "10" => "Bihar",
        "11" => "Sikkim",
        "12" => "Arunachal Pradesh",
        "13" => "Nagaland",
        "14" => "Manipur",
        "15" => "Mizoram",
        "16" => "Tripura",
        "17" => "Meghalaya",
        "18" => "Assam",
        "19" => "West Bengal",
        "20" => "Jharkhand",
        "21" => "Odisha",
        "22" => "Chhattisgarh",
        "23" => "Madhya Pradesh",
        "24" => "Gujarat",
        "26" => "Dadra and Nagar Haveli and Daman and Diu",
        "27" => "Maharashtra",
        "29" => "Karnataka",
        "30" => "Goa",
        "31" => "Lakshadweep",
        "32" => "Kerala",
        "33" => "Tamil Nadu",
        "34" => "Puducherry",
        "35" => "Andaman and Nicobar Islands",
        "36" => "Telangana",
        "37" => "Andhra Pradesh",
        "38" => "Ladakh",
        _ => return None,
    })
}
fn place_text(p: &str) -> String {
    match state_of(p.trim()) {
        Some(name) => format!("{name} ({})", p.trim()),
        None => p.to_string(),
    }
}

/// Every state and union territory a GSTIN can begin with, by code.
pub(crate) fn states() -> Vec<(String, &'static str)> {
    (1..=38)
        .filter_map(|n| {
            let c = format!("{n:02}");
            state_of(&c).map(|name| (c, name))
        })
        .collect()
}

/// The name the papers carry for the business: the one the owner gave for them, else the workspace's.
fn paper_name(w: &chausar_kernel::base::Workspace) -> String {
    w.settings
        .get("legal_name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| w.name.clone())
}

const ONES: [&str; 20] = [
    "",
    "One",
    "Two",
    "Three",
    "Four",
    "Five",
    "Six",
    "Seven",
    "Eight",
    "Nine",
    "Ten",
    "Eleven",
    "Twelve",
    "Thirteen",
    "Fourteen",
    "Fifteen",
    "Sixteen",
    "Seventeen",
    "Eighteen",
    "Nineteen",
];
const TENS: [&str; 10] =
    ["", "", "Twenty", "Thirty", "Forty", "Fifty", "Sixty", "Seventy", "Eighty", "Ninety"];

fn below_hundred(n: u64) -> String {
    if n < 20 {
        ONES[n as usize].to_string()
    } else {
        format!(
            "{}{}",
            TENS[(n / 10) as usize],
            if !n.is_multiple_of(10) { format!(" {}", ONES[(n % 10) as usize]) } else { String::new() }
        )
    }
}
fn below_thousand(n: u64) -> String {
    let (h, r) = (n / 100, n % 100);
    let mut s = String::new();
    if h > 0 {
        s += &format!("{} Hundred", ONES[h as usize]);
    }
    if r > 0 {
        if !s.is_empty() {
            s += " and ";
        }
        s += &below_hundred(r);
    }
    s
}
/// A whole number in words, the Indian way (crore, lakh, thousand) or the international way.
fn number_words(n: u64, indian: bool) -> String {
    if n == 0 {
        return "Zero".into();
    }
    let units: &[(u64, &str)] = if indian {
        &[(10_000_000, "Crore"), (100_000, "Lakh"), (1000, "Thousand")]
    } else {
        &[(1_000_000_000, "Billion"), (1_000_000, "Million"), (1000, "Thousand")]
    };
    let (mut n, mut parts) = (n, Vec::new());
    for (size, name) in units {
        if n >= *size {
            parts.push(format!("{} {name}", number_words(n / size, indian)));
            n %= size;
        }
    }
    if n > 0 {
        parts.push(below_thousand(n));
    }
    parts.join(" ")
}

/// The total in words: `Rupees One Thousand Two Hundred and Fifty and Fifty Paise Only`.
pub fn in_words(minor: i64, cur: &str) -> String {
    let (name, small) = match cur {
        "INR" => ("Rupees", "Paise"),
        "USD" => ("US Dollars", "Cents"),
        "EUR" => ("Euros", "Cents"),
        "GBP" => ("Pounds", "Pence"),
        _ => (cur, "hundredths"),
    };
    let abs = minor.unsigned_abs();
    let (whole, part) = (abs / 100, abs % 100);
    let mut s = format!("{name} {}", number_words(whole, cur == "INR"));
    if part > 0 {
        s += &format!(" and {} {small}", below_hundred(part));
    }
    s + " Only"
}

fn row(label: &str, value: &str) -> String {
    format!("<div><span>{}</span> {}</div>", esc(label), esc(value))
}

/// The page. `draft` puts DRAFT across it.
pub fn html(c: &Connection, ws: &str, doc: &Object) -> Result<String> {
    let kind = Kind::of(doc).ok_or_else(|| chausar_kernel::Error::invalid("This has no paper."))?;
    let w = chausar_kernel::base::workspace(c, ws)?;
    let merged = fields_of(c, ws, doc);
    let f = &merged;
    let cur = text(f, "currency").unwrap_or("INR").to_string();
    let draft = is_draft(doc);
    let who = party(c, ws, f, "customer");
    let seller_addr = w.settings.get("address").and_then(Value::as_str).filter(|a| !a.trim().is_empty());
    let mut meta = String::new();
    let number = text(f, "number").or_else(|| text(f, "reference")).unwrap_or("");
    for (k, v) in [
        ("Number", Some(number).filter(|n| !n.is_empty()).map(str::to_string)),
        ("Date", text(f, "issue_date").or_else(|| text(f, "received_on")).map(str::to_string)),
        ("Supply date", text(f, "supply_date").map(str::to_string)),
        ("Due", text(f, "due_date").map(str::to_string)),
        ("Valid until", text(f, "valid_until").map(str::to_string)),
        ("Place of supply", text(f, "place_of_supply").map(place_text)),
        (
            "Tax payable on reverse charge",
            f.get("reverse_charge")
                .and_then(Value::as_bool)
                .map(|b| if b { "Yes" } else { "No" }.to_string()),
        ),
        (
            "Against invoice",
            text(f, "against_number").map(|n| {
                format!("{n}{}", text(f, "against_date").map(|d| format!(", dated {d}")).unwrap_or_default())
            }),
        ),
        ("Reason", text(f, "reason").map(str::to_string)),
    ]
    .into_iter()
    .filter_map(|(k, v)| v.map(|v| (k, v)))
    {
        meta += &row(k, &v);
    }
    let mut seller = format!("<strong>{}</strong>", esc(&paper_name(&w)));
    if let Some(a) = seller_addr {
        seller += &format!("<br>{}", esc(a).replace('\n', "<br>"));
    }
    if let Some(g) = text(f, "seller_tax_id") {
        seller += &format!("<br>GSTIN {}", esc(g));
    }
    let mut buyer = String::new();
    if let Some(o) = &who {
        buyer = format!("<strong>{}</strong>", esc(&o.title));
        if let Some(a) = address_of(o) {
            buyer += &format!("<br>{}", esc(&a));
        }
        if let Some(g) = text(f, "buyer_tax_id") {
            buyer += &format!("<br>GSTIN {}", esc(g));
        }
    }
    let mut rows = String::new();
    let lines = f.get("lines").and_then(Value::as_array).cloned().unwrap_or_default();
    let has_code = lines.iter().any(|l| l.get("code").and_then(Value::as_str).is_some_and(|c| !c.is_empty()));
    for (i, l) in lines.iter().enumerate() {
        let g = |k: &str| l.get(k).and_then(Value::as_i64).unwrap_or(0);
        rows += &format!(
            "<tr><td class=c>{}</td><td>{}</td>{}<td class=n>{}</td><td class=n>{}</td><td class=n>{}</td><td class=n>{}</td><td class=n>{}</td></tr>",
            i + 1,
            esc(l.get("description").and_then(Value::as_str).unwrap_or("")),
            if has_code {
                format!("<td class=c>{}</td>", esc(l.get("code").and_then(Value::as_str).unwrap_or("")))
            } else {
                String::new()
            },
            g("qty"),
            money_text(g("unit_minor"), &cur),
            money_text(g("taxable"), &cur),
            if g("tax_bps") > 0 { super::calc::pct(g("tax_bps")) } else { String::new() },
            money_text(g("taxable") + g("tax"), &cur),
        );
    }
    let mut totals = String::new();
    if minor(f, "discount") > 0 {
        totals += &format!(
            "<tr><th>Discount</th><td class=n>-{}</td></tr>",
            money_text(minor(f, "discount"), &cur)
        );
    }
    totals +=
        &format!("<tr><th>Taxable value</th><td class=n>{}</td></tr>", money_text(minor(f, "taxable"), &cur));
    for t in f.get("tax_lines").and_then(Value::as_array).cloned().unwrap_or_default() {
        totals += &format!(
            "<tr><th>{} {}</th><td class=n>{}</td></tr>",
            esc(t.get("label").and_then(Value::as_str).unwrap_or("Tax")),
            super::calc::pct(t.get("rate_bps").and_then(Value::as_i64).unwrap_or(0)),
            money_text(t.get("amount").and_then(Value::as_i64).unwrap_or(0), &cur)
        );
    }
    let total = if kind == Kind::Receipt { minor(f, "amount") } else { minor(f, "total") };
    totals += &format!(
        "<tr class=total><th>{}</th><td class=n>{}</td></tr>",
        if kind == Kind::Receipt { "Received" } else { "Total" },
        money_text(total, &cur)
    );
    let table = if kind == Kind::Receipt {
        String::new()
    } else {
        format!(
            "<table class=lines><thead><tr><th>#</th><th>Item</th>{}<th class=n>Qty</th><th class=n>Rate</th><th class=n>Taxable value</th><th class=n>Tax rate</th><th class=n>Amount</th></tr></thead><tbody>{rows}</tbody></table>",
            if has_code { "<th>HSN/SAC</th>" } else { "" }
        )
    };
    let flag = if draft {
        "<div class=draft aria-hidden=true>DRAFT</div>"
    } else if doc.state.as_deref() == Some("void") {
        "<p class=void>Void. This invoice was cancelled and is not payable.</p>"
    } else {
        ""
    };
    let words = format!("<p class=words><span>Amount in words</span> {}</p>", esc(&in_words(total, &cur)));
    let notes = text(f, "notes").map(|n| format!("<p class=notes>{}</p>", esc(n))).unwrap_or_default();
    let title =
        if draft { format!("Draft {}", kind.title().to_lowercase()) } else { kind.title().to_string() };
    Ok(format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><title>{title} {num}</title>
<style>@page{{size:A4;margin:16mm 14mm}}
*{{box-sizing:border-box}}body{{font:12px/1.5 "Noto Sans","Noto Sans Devanagari","Kohinoor Devanagari","Mangal","Nirmala UI","Arial Unicode MS",system-ui,sans-serif;color:#1a1a1a;margin:0;overflow-wrap:break-word}}
h1{{font-size:20px;margin:0 0 4px}}header{{display:flex;justify-content:space-between;gap:20px;margin-bottom:16px}}header>div{{min-width:0}}
.meta div span,.words span,.party span{{color:#666;display:inline-block}}.meta div span{{min-width:150px;margin-right:6px}}.party{{display:flex;gap:24px;margin:12px 0}}.party>div{{flex:1;min-width:0}}
table{{width:100%;border-collapse:collapse;margin:12px 0}}th,td{{text-align:left;padding:5px 6px;border-bottom:1px solid #ddd;vertical-align:top}}thead{{display:table-header-group}}tr{{break-inside:avoid}}
.n,.c{{font-variant-numeric:tabular-nums;white-space:nowrap}}.n{{text-align:right}}th{{vertical-align:bottom}}.totals{{width:auto;margin-left:auto;min-width:280px;break-inside:avoid}}.total th,.total td{{font-weight:700;border-top:2px solid #1a1a1a}}
.void{{color:#b00020;font-weight:700}}.notes{{white-space:pre-wrap;color:#444}}.words{{margin:4px 0 12px}}.sign{{margin-top:36px;text-align:right;break-inside:avoid}}.sign span{{color:#666}}
.draft{{position:fixed;top:38%;left:0;right:0;text-align:center;font-size:120px;font-weight:800;letter-spacing:12px;color:rgba(176,0,32,.16);transform:rotate(-24deg);pointer-events:none}}</style></head><body>{flag}
<header><div><h1>{title}</h1>{seller}</div><div class=meta>{meta}</div></header>
<section class=party><div><span>{from}</span><br>{buyer}</div></section>{table}
<table class=totals>{totals}</table>{words}{notes}{sign}</body></html>"#,
        num = esc(number),
        sign = if kind == Kind::Invoice || kind == Kind::CreditNote {
            format!(
                "<p class=sign>For {}<br><br><br><span>Authorised signatory</span></p>",
                esc(&paper_name(&w))
            )
        } else {
            String::new()
        },
        from = if kind == Kind::Receipt { "Received from" } else { "Bill to" },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn amounts_in_words_the_indian_way() {
        assert_eq!(
            in_words(125_050, "INR"),
            "Rupees One Thousand Two Hundred and Fifty and Fifty Paise Only"
        );
        assert_eq!(in_words(1_000_000_000, "INR"), "Rupees One Crore Only");
        assert_eq!(
            in_words(123_456_789, "INR"),
            "Rupees Twelve Lakh Thirty Four Thousand Five Hundred and Sixty Seven and Eighty Nine Paise Only"
        );
        assert_eq!(in_words(0, "INR"), "Rupees Zero Only");
        assert_eq!(in_words(10_500, "USD"), "US Dollars One Hundred and Five Only");
    }
}
