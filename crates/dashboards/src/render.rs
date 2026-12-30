//! A dashboard as one standalone HTML report: no scripts, no outside requests. Used for export and
//! for published snapshots. Every chart sits beside the table of its numbers.

mod charts;

use crate::doc::{Doc, Widget};
use serde_json::{Map, Value};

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
fn label(key: &Map<String, Value>) -> String {
    key.values()
        .map(|v| {
            v.as_str()
                .map(str::to_string)
                .unwrap_or_else(|| if v.is_null() { "None".into() } else { v.to_string() })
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

fn series(data: &Value, measure: Option<&str>) -> Series {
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
        let key = g.get("key").and_then(Value::as_object).map(label).unwrap_or_default();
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
                all.rows.push((label, 0, "No recorded value".into()));
            }
        }
    }
    all.table_only |= units.len() > 1 || names.len() > 1;
    all
}

/// When a query's list of groups was cut, a line that says so; nothing otherwise.
fn cut(data: &Value, shown: usize) -> String {
    match data.get("groups_total").and_then(Value::as_u64) {
        Some(n) if n > shown as u64 => {
            format!("<p class=muted>{} of {} groups shown.</p>", group(shown as i64), group(n as i64))
        }
        _ => String::new(),
    }
}

fn bars(rows: &[(String, i64, String)]) -> String {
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
        s.push_str("<p class=muted>First 24 groups charted. See the table for the rest.</p>");
    }
    s
}

fn table(rows: &[Value]) -> String {
    let Some(first) = rows.first() else { return "<p class=muted>Nothing to show.</p>".into() };
    let keys: Vec<String> = first
        .get("fields")
        .and_then(Value::as_object)
        .map(|f| f.keys().take(6).cloned().collect())
        .unwrap_or_default();
    let mut s = String::from("<table><thead><tr><th>Title</th>");
    for k in &keys {
        s += &format!("<th>{}</th>", esc(&k.replace('_', " ")));
    }
    s += "<th>State</th></tr></thead><tbody>";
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
fn details(d: &Value, op: &str) -> String {
    let empty = "<p class=muted>No matching records.</p>";
    if op == "insights.list" {
        let Some(items) = d.as_array().filter(|v| !v.is_empty()) else {
            return "<p class=muted>Nothing needs attention.</p>".into();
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
            return "<p class=muted>No outstanding invoices.</p>".into();
        };
        let mut result = String::from(
            "<table><thead><tr><th>Invoice</th><th>Due</th><th class=n>Balance</th></tr></thead><tbody>",
        );
        for invoice in invoices.iter().take(200) {
            result += &format!(
                "<tr><td>{}</td><td>{}</td><td class=n>{}</td></tr>",
                esc(invoice["number"].as_str().unwrap_or("Unnumbered")),
                esc(invoice["due_date"].as_str().unwrap_or("No date")),
                esc(&num(invoice).map_or_else(|| "Unavailable".into(), |v| v.1))
            );
        }
        if invoices.len() > 200 {
            result +=
                &format!("</tbody></table><p class=muted>200 of {} invoices shown.</p>", invoices.len());
            return result;
        }
        return result + "</tbody></table>";
    }
    if d.get("groups").is_some() || d.get("rows").is_some() || d.as_array().is_some_and(Vec::is_empty) {
        return empty.into();
    }
    "<p class=muted>This widget has no printable summary.</p>".into()
}

/// A fixed chart or table contains only the visible headings and cells.
fn fixed_data(w: &Widget, data: &Value) -> String {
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
        html.push_str("<p class=muted>Fixed figures from chat");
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

fn widget(w: &Widget, data: Option<&Value>) -> String {
    let body = match data {
        None => "<p class=muted>No data.</p>".to_string(),
        Some(d) if d.get("error").is_some() => {
            format!("<p class=muted>Could not load: {}</p>", esc(d["error"].as_str().unwrap_or("")))
        }
        Some(d) if w.kind == "chart" || crate::chat::pinned(w) => fixed_data(w, d),
        Some(d) if w.kind == "text" => format!("<p>{}</p>", esc(d["text"].as_str().unwrap_or(""))),
        Some(d) => {
            let op = w.query.as_ref().and_then(|q| q["op"].as_str()).unwrap_or_default();
            let measure = match op {
                "dashboards.agent_work" | "dashboards.workflow_health" => Some("runs"),
                "dashboards.ai_usage" => Some("tokens"),
                "dashboards.margins" => Some("profit"),
                _ => None,
            };
            let Series { rows, table_only, groups, money } = series(d, measure);
            if let (true, Some((_, paid)), Some((_, owed))) =
                (w.kind == "goal", d.get("paid").and_then(num), d.get("owed").and_then(num))
            {
                // The goal's own figures; with no list of groups it would otherwise be an empty box.
                let goal = d.get("goal_minor").and_then(Value::as_i64).filter(|g| *g > 0);
                let of = goal.map(|g| {
                    let cur = d.get("currency").and_then(Value::as_str).unwrap_or("INR");
                    chausar_kernel::Money::new(g, cur)
                        .map(|m| format!(" of {}", m.display()))
                        .unwrap_or_default()
                });
                format!(
                    "<p class=stat>{}</p><p class=muted>{owed} still owed{}</p>",
                    esc(&paid),
                    esc(&of.unwrap_or_default())
                )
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
                shown.map_or_else(|| details(d, op), |value| format!("<p class=stat>{}</p>", esc(&value)))
            } else if !rows.is_empty() {
                let t = rows
                    .iter()
                    .map(|(k, _, v)| format!("<tr><td>{}</td><td class=n>{}</td></tr>", esc(k), esc(v)))
                    .collect::<String>();
                format!(
                    "{}<table class=data><thead><tr><th>Group</th><th class=n>Value</th></tr></thead><tbody>{t}</tbody></table>{}",
                    if w.kind == "table" || table_only {
                        String::new()
                    } else if money {
                        bars(&rows)
                    } else {
                        charts::groups(&w.kind, &rows).unwrap_or_else(|| bars(&rows))
                    },
                    cut(d, groups)
                )
            } else if let Some(r) = d.get("rows").and_then(Value::as_array) {
                table(r)
            } else {
                details(d, op)
            }
        }
    };
    format!("<section class=\"w w{}\"><h3>{}</h3>{body}</section>", w.layout.w.clamp(1, 12), esc(&w.title))
}

/// `data` maps widget id to its data.
pub fn report(doc: &Doc, data: &Map<String, Value>, workspace: &str, when: &str) -> String {
    let mut pages = String::new();
    for p in &doc.pages {
        if doc.pages.len() > 1 || p.title != doc.title {
            pages += &format!("<h2>{}</h2>", esc(&p.title));
        }
        if crate::reports::is_report(p) {
            // A report is saved prose, even beside widgets read at export time.
            pages += r#"<p class="muted"><strong>Saved report.</strong> Its figures stay as written. Check them against the latest dashboard totals.</p>"#;
            // Rebuild from the reviewed source. The live data map is not a trusted source of markup.
            let fragment = crate::reports::parts(&p.widgets[0])
                .and_then(|(format, body)| crate::report_html::fragment(format, body));
            pages += &fragment.unwrap_or_else(|e| format!("<p>{}</p>", esc(&e.message)));
            continue;
        }
        pages += "<div class=grid>";
        for w in &p.widgets {
            pages += &widget(w, data.get(&w.id));
        }
        pages += "</div>";
    }
    let stamp = if when.is_empty() { String::new() } else { format!(" · as of {}", esc(when)) };
    format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width"><meta name="robots" content="noindex">
<title>{title}</title><style>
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

    fn sample(kind: &str, op: &str, data: Value) -> String {
        let w: Widget =
            serde_json::from_value(json!({"kind":kind,"title":"Test","query":{"op":op}})).unwrap();
        widget(&w, Some(&data))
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
        assert!(bars(&[("Lowest".into(), i64::MIN, "Value".into())]).contains("width:100%"));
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
