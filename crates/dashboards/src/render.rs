//! A dashboard as one standalone HTML report: no scripts, no outside requests. Used for export and
//! for published snapshots. Every chart sits beside the table of its numbers.

mod charts;

use crate::doc::{Doc, Widget};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Only the report's own labels change. Saved prose, titles and data are never translated.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ReportLanguage {
    #[default]
    En,
    Hi,
}

impl ReportLanguage {
    pub(crate) fn text(self, en: &'static str, hi: &'static str) -> &'static str {
        match self {
            Self::En => en,
            Self::Hi => hi,
        }
    }

    fn note(self, en: &'static str, hi: &'static str) -> String {
        format!("<p class=muted>{}</p>", self.text(en, hi))
    }

    fn opening(self) -> &'static str {
        self.text(r#"<!doctype html><html lang="en">"#, r#"<!doctype html><html lang="hi">"#)
    }

    // Only inspect our own document opening, never a language tag in a saved report.
    pub(crate) fn of_snapshot(html: &str) -> Self {
        if html.starts_with(Self::Hi.opening()) { Self::Hi } else { Self::En }
    }
}

pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn num(v: &Value) -> Option<(i64, String)> {
    if let Some(n) = v.as_i64() {
        return Some((n, group(n)));
    }
    if let Some(n) = v.as_f64() {
        return Some((n.round() as i64, format!("{n:.2}")));
    }
    let minor = v.get("minor")?.as_i64()?;
    minor.checked_abs()?;
    let cur = v.get("currency")?.as_str()?;
    let text = chausar_kernel::Money::new(minor, cur).ok()?.display();
    Some((minor, text))
}
fn group(n: i64) -> String {
    let s = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 { format!("-{out}") } else { out }
}
fn label(lang: ReportLanguage, key: &Map<String, Value>) -> String {
    key.values()
        .map(|v| {
            v.as_str().map(str::to_string).unwrap_or_else(|| {
                if v.is_null() { lang.text("None", "कोई नहीं").into() } else { v.to_string() }
            })
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

/// A common axis is only meaningful when every group carries the same unit.
/// Otherwise keep each measurement and currency alongside its own label.
#[derive(Default)]
struct Series {
    rows: Vec<(String, i64, String)>,
    table_only: bool,
    money: bool,
    groups: usize,
}

fn series(lang: ReportLanguage, data: &Value, measure: Option<&str>) -> Series {
    let Some(gs) = data.get("groups").and_then(Value::as_array) else { return Series::default() };
    let mut all = Series { groups: gs.len(), ..Default::default() };
    let mut units = std::collections::BTreeSet::new();
    let fields: std::collections::BTreeSet<_> = match measure {
        Some(m) => [m].into_iter().collect(),
        None => gs
            .iter()
            .filter_map(|g| g["measures"].as_object())
            .flat_map(|m| m.keys().map(String::as_str))
            .collect(),
    };
    let count = fields.is_empty();
    let names = if count { vec!["count"] } else { fields.into_iter().collect() };
    for g in gs {
        let key = g.get("key").and_then(Value::as_object).map(|k| label(lang, k)).unwrap_or_default();
        for &name in &names {
            let label = if names.len() > 1 { format!("{key} · {name}") } else { key.clone() };
            let v = if count { &g["count"] } else { &g["measures"][name] };
            let values = v.as_array().map_or(std::slice::from_ref(v), Vec::as_slice);
            let before = all.rows.len();
            for value in values {
                if let Some((n, mut text)) = num(value) {
                    let unit = value["currency"].as_str();
                    units.insert(unit);
                    if let Some(cur) = unit {
                        all.money = true;
                        text.push(' ');
                        text.push_str(cur);
                    }
                    all.table_only |= n < 0 || value.is_f64();
                    all.rows.push((label.clone(), n, text));
                }
            }
            if before == all.rows.len() {
                all.table_only = true;
                all.rows.push((label, 0, lang.text("No recorded value", "कोई मान दर्ज नहीं है").into()));
            }
        }
    }
    all.table_only |= units.len() > 1 || names.len() > 1;
    all
}

/// When a query's list of groups was cut, a line that says so; nothing otherwise.
fn cut(lang: ReportLanguage, data: &Value, shown: usize) -> String {
    match data.get("groups_total").and_then(Value::as_u64) {
        Some(n) if n > shown as u64 => {
            let shown = group(shown as i64);
            let total = group(n as i64);
            match lang {
                ReportLanguage::En => format!("<p class=muted>{shown} of {total} groups shown.</p>"),
                ReportLanguage::Hi => format!("<p class=muted>{total} में से {shown} समूह दिखाए गए हैं।</p>"),
            }
        }
        _ => String::new(),
    }
}

fn bars(lang: ReportLanguage, rows: &[(String, i64, String)]) -> String {
    let max = rows.iter().map(|r| r.1.unsigned_abs()).max().unwrap_or(0).max(1);
    let mut s = String::from("<div class=bars aria-hidden=true>");
    for (k, n, t) in rows.iter().take(24) {
        let w = (n.unsigned_abs() as i128 * 100 / max as i128) as i64;
        s += &format!(
            "<div class=bar><span class=k>{}</span><span class=track><span class=fill style=\"width:{w}%\"></span></span><span class=v>{}</span></div>",
            esc(k),
            esc(t)
        );
    }
    s.push_str("</div>");
    if rows.len() > 24 {
        s.push_str(lang.text(
            "<p class=muted>First 24 groups charted. See the table for the rest.</p>",
            "<p class=muted>चार्ट में पहले 24 समूह हैं। बाकी समूह तालिका में देखें।</p>",
        ));
    }
    s
}

fn table(lang: ReportLanguage, rows: &[Value]) -> String {
    let Some(first) = rows.first() else {
        return lang.note("Nothing to show.", "दिखाने के लिए कुछ नहीं है।");
    };
    let keys: Vec<String> = first
        .get("fields")
        .and_then(Value::as_object)
        .map(|f| f.keys().take(6).cloned().collect())
        .unwrap_or_default();
    let mut s = format!("<table><thead><tr><th>{}</th>", lang.text("Title", "शीर्षक"));
    for k in &keys {
        s += &format!("<th>{}</th>", esc(&k.replace('_', " ")));
    }
    s += &format!("<th>{}</th></tr></thead><tbody>", lang.text("State", "स्थिति"));
    for r in rows.iter().take(200) {
        s += &format!("<tr><td>{}</td>", esc(r["title"].as_str().unwrap_or("")));
        for k in &keys {
            let v = &r["fields"][k];
            let t = num(v).map(|x| x.1).unwrap_or_else(|| {
                v.as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| if v.is_null() { String::new() } else { v.to_string() })
            });
            s += &format!("<td>{}</td>", esc(&t));
        }
        s += &format!("<td>{}</td></tr>", esc(r["state"].as_str().unwrap_or("")));
    }
    s + "</tbody></table>"
}

/// Human-readable fields only. Internal identifiers, actions, debug details and raw
/// provider responses are never used as a fallback on a page the client can read.
fn details(lang: ReportLanguage, d: &Value, op: &str) -> String {
    if op == "insights.list" {
        let Some(items) = d.as_array().filter(|v| !v.is_empty()) else {
            return lang.note("Nothing needs attention.", "अभी किसी चीज़ पर ध्यान देने की ज़रूरत नहीं है।");
        };
        let mut result = String::new();
        for entry in items.iter().take(50) {
            if let Some(title) = entry["title"].as_str() {
                result += &format!(
                    "<p><strong>{}</strong><br>{}</p>",
                    esc(title),
                    esc(entry["body"].as_str().unwrap_or_default())
                );
            }
        }
        return result;
    }
    if op == "money.receivables" {
        let Some(invoices) = d["invoices"].as_array().filter(|v| !v.is_empty()) else {
            return lang.note("No outstanding invoices.", "कोई बिल बकाया नहीं है।");
        };
        let mut result = format!(
            "<table><thead><tr><th>{}</th><th>{}</th><th class=n>{}</th></tr></thead><tbody>",
            lang.text("Invoice", "बिल"),
            lang.text("Due", "भुगतान की तारीख"),
            lang.text("Balance", "बकाया राशि")
        );
        for invoice in invoices.iter().take(200) {
            result += &format!(
                "<tr><td>{}</td><td>{}</td><td class=n>{}</td></tr>",
                esc(invoice["number"].as_str().unwrap_or(lang.text("Unnumbered", "बिना नंबर का बिल"))),
                esc(invoice["due_date"].as_str().unwrap_or(lang.text("No date", "तारीख नहीं है"))),
                esc(&num(invoice).map_or_else(|| lang.text("Unavailable", "उपलब्ध नहीं").into(), |v| v.1))
            );
        }
        result += "</tbody></table>";
        let total = invoices.len();
        if total > 200 {
            result += &match lang {
                ReportLanguage::En => format!("<p class=muted>200 of {total} invoices shown.</p>"),
                ReportLanguage::Hi => format!("<p class=muted>{total} में से 200 बिल दिखाए गए हैं।</p>"),
            };
        }
        return result;
    }
    if d.get("groups").is_some() || d.get("rows").is_some() || d.as_array().is_some_and(Vec::is_empty) {
        return lang.note("No matching records.", "कोई मेल खाता रिकॉर्ड नहीं मिला।");
    }
    lang.note("This widget has no printable summary.", "इस विजेट का सारांश प्रिंट के लिए उपलब्ध नहीं है।")
}

/// A fixed chart or table contains only the visible headings and cells.
fn fixed_data(lang: ReportLanguage, w: &Widget, data: &Value) -> String {
    let spec = &data["spec"];
    let mut columns = Vec::new();
    let (headers, rows) = if let Some(x) = spec["x"].as_str() {
        columns.push((x, x));
        ("series", "data")
    } else {
        ("columns", "rows")
    };
    for field in spec[headers].as_array().into_iter().flatten() {
        if let (Some(key), Some(label)) = (field["key"].as_str(), field["label"].as_str()) {
            columns.push((key, label));
        }
    }
    let mut html = String::new();
    if crate::chat::pinned(w) {
        html.push_str("<p class=muted>");
        html.push_str(lang.text("Fixed figures from chat", "चैट से लिए गए आँकड़े अपने आप नहीं बदलते"));
        if let Some(time) = data["created_at"].as_i64().and_then(chrono::DateTime::from_timestamp_millis) {
            html.push_str(&format!(" · {}", time.format("%Y-%m-%d %H:%M UTC")));
        }
        if let Some(unit) = w.options.get("unit").and_then(Value::as_str).filter(|u| !u.is_empty()) {
            html.push_str(&format!(" · {}", esc(unit)));
        }
        html.push_str("</p>");
    } else if let Some(unit) = spec["plot"]["unit"].as_str().filter(|u| !u.is_empty()) {
        html.push_str(&format!("<p class=muted>{}</p>", esc(unit)));
    }
    let values = spec[rows].as_array().map(Vec::as_slice).unwrap_or_default();
    if let Some(figure) = charts::figure(spec, &columns, values) {
        html.push_str(&figure);
    }
    html.push_str("<table class=figures><thead><tr>");
    for (_, label) in &columns {
        html.push_str(&format!("<th>{}</th>", esc(label)));
    }
    html.push_str("</tr></thead><tbody>");
    for row in values {
        html.push_str("<tr>");
        for &(key, _) in &columns {
            let cell = match &row[key] {
                Value::Null => String::new(),
                Value::String(value) => esc(value),
                value => esc(&value.to_string()),
            };
            html.push_str(&format!("<td>{cell}</td>"));
        }
        html.push_str("</tr>");
    }
    html.push_str("</tbody></table>");
    html
}

fn widget(lang: ReportLanguage, w: &Widget, data: Option<&Value>) -> String {
    let body = match data {
        None => lang.note("No data.", "कोई डेटा नहीं है।"),
        Some(d) if d.get("error").is_some() => {
            format!(
                "<p class=muted>{}: {}</p>",
                lang.text("Could not load", "डेटा लोड नहीं हुआ"),
                esc(d["error"].as_str().unwrap_or(""))
            )
        }
        Some(d) if w.kind == "chart" || crate::chat::pinned(w) => fixed_data(lang, w, d),
        Some(d) if w.kind == "text" => format!("<p>{}</p>", esc(d["text"].as_str().unwrap_or(""))),
        Some(d) => {
            let op = w.query.as_ref().and_then(|q| q["op"].as_str()).unwrap_or_default();
            let measure = match op {
                "dashboards.agent_work" | "dashboards.workflow_health" => Some("runs"),
                "dashboards.ai_usage" => Some("tokens"),
                "dashboards.margins" => Some("profit"),
                _ => None,
            };
            let Series { rows, table_only, groups, money } = series(lang, d, measure);
            if let (true, Some((_, paid)), Some((_, owed))) =
                (w.kind == "goal", d.get("paid").and_then(num), d.get("owed").and_then(num))
            {
                // The goal's own figures; with no list of groups it would otherwise be an empty box.
                let goal = d.get("goal_minor").and_then(Value::as_i64).filter(|g| *g > 0);
                let target = goal.and_then(|g| {
                    let cur = d.get("currency").and_then(Value::as_str).unwrap_or("INR");
                    chausar_kernel::Money::new(g, cur).ok().map(|m| m.display())
                });
                let note = match (lang, target) {
                    (ReportLanguage::En, Some(total)) => format!("{owed} still owed of {total}"),
                    (ReportLanguage::En, None) => format!("{owed} still owed"),
                    (ReportLanguage::Hi, Some(total)) => format!("{owed} अभी बकाया है। लक्ष्य {total} है।"),
                    (ReportLanguage::Hi, None) => format!("{owed} अभी बकाया है।"),
                };
                format!("<p class=stat>{}</p><p class=muted>{}</p>", esc(&paid), esc(&note))
            } else if (w.kind == "stat" || w.kind == "goal")
                && (matches!(
                    op,
                    "dashboards.agent_work" | "dashboards.workflow_health" | "dashboards.ai_usage"
                ) || (rows.len() <= 1 && d["groups_total"].as_u64().unwrap_or_default() <= 1))
            {
                let shown = if matches!(
                    op,
                    "dashboards.agent_work" | "dashboards.workflow_health" | "dashboards.ai_usage"
                ) {
                    d.get("total").and_then(num).map(|n| n.1)
                } else {
                    rows.first().map(|r| r.2.clone()).or_else(|| {
                        if d["groups"].is_array() { None } else { d.get("total").and_then(num).map(|x| x.1) }
                    })
                };
                shown.map_or_else(
                    || details(lang, d, op),
                    |value| format!("<p class=stat>{}</p>", esc(&value)),
                )
            } else if !rows.is_empty() {
                let group = lang.text("Group", "समूह");
                let value = lang.text("Value", "मान");
                let t = rows
                    .iter()
                    .map(|(k, _, v)| format!("<tr><td>{}</td><td class=n>{}</td></tr>", esc(k), esc(v)))
                    .collect::<String>();
                format!(
                    "{}<table class=data><thead><tr><th>{group}</th><th class=n>{value}</th></tr></thead><tbody>{t}</tbody></table>{}",
                    if w.kind == "table" || table_only {
                        String::new()
                    } else if money {
                        bars(lang, &rows)
                    } else {
                        charts::groups(&w.kind, &rows, [group, value]).unwrap_or_else(|| bars(lang, &rows))
                    },
                    cut(lang, d, groups)
                )
            } else if let Some(r) = d.get("rows").and_then(Value::as_array) {
                table(lang, r)
            } else {
                details(lang, d, op)
            }
        }
    };
    format!("<section class=\"w w{}\"><h3>{}</h3>{body}</section>", w.layout.w.clamp(1, 12), esc(&w.title))
}

/// `data` maps widget id to its data.
pub fn report(doc: &Doc, data: &Map<String, Value>, workspace: &str, when: &str) -> String {
    report_in(ReportLanguage::En, doc, data, workspace, when)
}

pub fn report_in(
    lang: ReportLanguage,
    doc: &Doc,
    data: &Map<String, Value>,
    workspace: &str,
    when: &str,
) -> String {
    let mut pages = String::new();
    for p in &doc.pages {
        if doc.pages.len() > 1 || p.title != doc.title {
            pages += &format!("<h2>{}</h2>", esc(&p.title));
        }
        if crate::reports::is_report(p) {
            // A report is saved prose, even beside widgets read at export time.
            pages += lang.text(
                r#"<p class="muted"><strong>Saved report.</strong> Its figures stay as written. Check them against the latest dashboard totals.</p>"#,
                r#"<p class="muted"><strong>सहेजी गई रिपोर्ट।</strong> इसके आँकड़े अपने आप नहीं बदलते। इन्हें डैशबोर्ड के ताज़ा कुल आँकड़ों से मिलाएँ।</p>"#,
            );
            // Rebuild from the reviewed source. The live data map is not a trusted source of markup.
            let fragment = crate::reports::parts(&p.widgets[0])
                .and_then(|(format, body)| crate::report_html::fragment(format, body));
            pages += &fragment.unwrap_or_else(|e| match lang {
                ReportLanguage::En => format!("<p>{}</p>", esc(&e.message)),
                ReportLanguage::Hi => "<p>सहेजी गई रिपोर्ट दिखाई नहीं जा सकी।</p>".into(),
            });
            continue;
        }
        pages += "<div class=grid>";
        for w in &p.widgets {
            pages += &widget(lang, w, data.get(&w.id));
        }
        pages += "</div>";
    }
    let stamp = match lang {
        _ if when.is_empty() => String::new(),
        ReportLanguage::En => format!(" · as of {}", esc(when)),
        ReportLanguage::Hi => format!(" · {} तक के आँकड़े", esc(when)),
    };
    format!(
        r#"{opening}<head><meta charset="utf-8"><meta name="viewport" content="width=device-width"><meta name="robots" content="noindex">
<title>{title}</title>
<meta property="og:type" content="website">
<meta property="og:site_name" content="Chausar">
<meta property="og:locale" content="{locale}">
<meta property="og:title" content="{title}">
<meta property="og:description" content="{description}">
<meta name="twitter:card" content="summary">
<meta name="twitter:title" content="{title}">
<meta name="twitter:description" content="{description}">
<style>
:root{{--ink:#16181b;--page:#fbfbfa;--muted:#5d6166;--line:#e4e4e1;--jade:#2fb67c}}
@media (prefers-color-scheme:dark){{:root{{--ink:#ededeb;--page:#0b0d0e;--muted:#a3a7ab;--line:#26292c}}}}
.report-body{{max-width:100%;overflow-wrap:anywhere;line-height:1.65}}.report-body>*{{max-width:74ch}}.report-body .report-scroll{{max-width:none;overflow:auto}}.report-body pre{{white-space:pre-wrap}}.report-body blockquote{{border-left:3px solid var(--jade);margin-left:0;padding-left:1em}}
body{{font:14px/1.5 Geist,system-ui,sans-serif;color:var(--ink);background:var(--page);max-width:1100px;margin:32px auto;padding:0 20px}}
h1{{font-size:24px;margin:0}}h2{{font-size:17px;margin:28px 0 8px}}h3{{font-size:14px;margin:0 0 8px;font-weight:600}}.muted,small{{color:var(--muted)}}
.grid{{display:grid;grid-template-columns:repeat(12,minmax(0,1fr));gap:14px;margin-top:18px}}.w{{border:1px solid var(--line);border-radius:12px;padding:18px;overflow:auto}}.w p{{overflow-wrap:anywhere}}h1,h2,h3{{overflow-wrap:anywhere;letter-spacing:-.02em}}
{cols}
@media (max-width:700px){{.w{{grid-column:span 12}}}}
.stat{{font-size:28px;font-weight:600;margin:4px 0;font-variant-numeric:tabular-nums}}
table{{width:100%;border-collapse:collapse}}th,td{{text-align:left;padding:4px 6px;border-bottom:1px solid var(--line)}}.n{{text-align:right;font-variant-numeric:tabular-nums}}
.bars{{margin-bottom:10px}}.bar{{display:grid;grid-template-columns:minmax(80px,30%) 1fr auto;gap:8px;align-items:center;margin:3px 0}}
.k{{overflow:hidden;text-overflow:ellipsis;white-space:nowrap}}.track{{height:10px}}.fill{{display:block;height:10px;background:var(--jade);border-radius:0 4px 4px 0}}.v{{font-variant-numeric:tabular-nums}}
.data{{font-size:12px}}@media print{{body{{margin:0}}.w{{break-inside:avoid}}}}
{plot_style}
</style></head><body><h1>{title}</h1><small>{ws}{stamp}</small>{pages}</body></html>"#,
        opening = lang.opening(),
        locale = lang.text("en_IN", "hi_IN"),
        description =
            lang.text("View the shared dashboard snapshot.", "शेयर किए गए डैशबोर्ड की सहेजी हुई रिपोर्ट देखें।"),
        plot_style = charts::STYLE,
        title = esc(&doc.title),
        ws = esc(workspace),
        cols = (1..=12).map(|n| format!(".w{n}{{grid-column:span {n}}}")).collect::<String>(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn preview_only_uses_the_escaped_reviewed_title_and_localized_static_text() {
        let doc = Doc { title: r#"May & June "<img>""#.into(), pages: vec![] };
        for (language, locale) in [(ReportLanguage::En, "en_IN"), (ReportLanguage::Hi, "hi_IN")] {
            let html = report_in(language, &doc, &Map::new(), "private workspace", "private date");
            let (head, _) = html.split_once("</head>").unwrap();
            assert!(head.contains(&format!(r#"property="og:locale" content="{locale}""#)));
            assert!(head.contains(r#"property="og:title" content="May &amp; June &quot;&lt;img&gt;&quot;""#));
            assert!(head.contains("twitter:card"));
            assert!(!head.contains("private") && !head.contains("<img>"));
        }
    }

    fn sample(kind: &str, op: &str, data: Value) -> String {
        let w: Widget =
            serde_json::from_value(json!({"kind":kind,"title":"Test","query":{"op":op}})).unwrap();
        widget(ReportLanguage::En, &w, Some(&data))
    }

    #[test]
    fn a_client_never_gets_the_raw_query_or_private_fields() {
        let query_result = json!({"groups":[],"groups_total":0});
        let empty = sample("pie", "objects.query", query_result);
        assert!(empty.contains("No matching records") && !empty.contains("groups_total"));
        let q = sample(
            "queue",
            "insights.list",
            json!([{"title":"Needs review", "body":"<script>","key":"hidden","evidence":["internal"]}]),
        );
        assert!(q.contains("Needs review") && q.contains("&lt;script&gt;"));
        assert!(!q.contains("hidden") && !q.contains("internal"));
        let receivables =
            json!({"invoices":[{"number":"INV-104","invoice":"internal","currency":"INR","minor":50000}]});
        let owed = sample("table", "money.receivables", receivables);
        assert!(owed.contains("INV-104") && owed.contains("500") && !owed.contains("internal"));
    }

    #[test]
    fn headline_counts_and_plotted_values_have_the_right_units() {
        let groups = json!({"total":13,"groups":[{"key":{"model":"A"},"count":3,"measures":{"cost":{"minor":2200,"currency":"USD"},"tokens":3456,"turns":3}},{"key":{"model":"B"},"count":10,"measures":{"tokens":4321,"turns":10}}]});
        assert!(sample("stat", "dashboards.ai_usage", groups.clone()).contains(">13</p>"));
        let chart = sample("bar", "dashboards.ai_usage", groups);
        assert!(chart.contains("3,456") && chart.contains("4,321") && !chart.contains("USD"));
        assert!(
            bars(ReportLanguage::En, &[("Lowest".into(), i64::MIN, "Value".into())]).contains("width:100%")
        );
    }

    #[test]
    fn public_reports_keep_currencies_separate_and_show_unavailable_values() {
        let data = json!({"groups":[
            {"key":{"office":"Delhi"},"measures":{"paid":[{"minor":3000,"currency":"INR"},{"minor":5000,"currency":"USD"}]}},
            {"key":{"office":"London"},"measures":{"paid":[]}}
        ]});
        for kind in ["stat", "bar"] {
            let html = sample(kind, "objects.query", data.clone());
            assert!(html.contains("USD") && html.contains("INR") && html.contains("No recorded value"));
            assert!(!html.contains("class=bars"));
        }
        let usage_result = json!({"groups":[{"count":6,"key":{"model":"A"},"measures":{"turns":6}}]});
        let missing = sample("bar", "dashboards.ai_usage", usage_result);
        assert!(missing.contains("No recorded value") && !missing.contains(">6<"));
    }
}
