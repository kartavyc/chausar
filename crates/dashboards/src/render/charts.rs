//! Static figures for client reports. Only the projection already approved for
//! the table reaches the drawing code. All SVG attributes are fixed or numeric.
//! The table remains the accessible, exact record of the data.
use super::esc;
use serde_json::Value;
use std::fmt::Write;

mod series;
mod special;

struct Frame {
    rows: Vec<Vec<String>>,
    headers: Vec<String>,
}

impl Frame {
    fn numbers(&self, col: usize) -> Option<Vec<f64>> {
        self.rows
            .iter()
            .map(|row| {
                let n = row.get(col)?.parse::<f64>().ok()?;
                (n.is_finite() && n.abs() <= 9_007_199_254_740_991.0 && (n == 0.0 || n.abs() >= 1e-12))
                    .then_some(n)
            })
            .collect()
    }

    fn key(&self) -> String {
        legend(self.headers.iter().skip(1).map(String::as_str))
    }
}

fn legend<'a>(labels: impl Iterator<Item = &'a str>) -> String {
    let mut s = String::from("<div class=key>");
    for (i, label) in labels.enumerate() {
        let _ = write!(s, "<span><i class=c{}></i>{}</span>", i % 6, esc(label));
    }
    s + "</div>"
}

fn svg(height: usize, body: String) -> String {
    format!(r#"<svg viewBox="0 0 520 {height}" fill="none" xmlns="http://www.w3.org/2000/svg">{body}</svg>"#)
}

fn short(s: &str, limit: usize) -> String {
    let mut t = s.chars().take(limit).collect::<String>();
    if t.len() != s.len() {
        t.push('…')
    }
    esc(&t)
}

fn label(x: f64, y: f64, anchor: &str, text: &str) -> String {
    format!(r#"<text x="{x:.2}" y="{y:.2}" text-anchor="{anchor}">{text}</text>"#)
}

fn scale(n: f64) -> String {
    if n == 0.0 {
        "0".into()
    } else if !(0.01..100_000.0).contains(&n.abs()) {
        format!("{n:.2e}")
    } else {
        format!("{n:.3}").trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn span(values: &[f64]) -> (f64, f64) {
    let lo = values.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    (lo, hi)
}

pub(super) fn figure(spec: &Value, columns: &[(&str, &str)], rows: &[Value]) -> Option<String> {
    let plot = &spec["plot"];
    let kind = if spec["type"] == "chart" { spec["kind"].as_str()? } else { plot["kind"].as_str()? };
    if !(2..=6).contains(&columns.len()) || !(1..=1000).contains(&rows.len()) {
        return None;
    }
    let values = rows
        .iter()
        .map(|row| {
            columns
                .iter()
                .map(|&(k, _)| match &row[k] {
                    Value::String(s) => Some(s.clone()),
                    Value::Number(n) => Some(n.to_string()),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()
        })
        .collect::<Option<Vec<_>>>()?;
    let f = Frame { rows: values, headers: columns.iter().map(|&(_, l)| l.to_owned()).collect() };
    let n = f.rows.len();
    let cols = f.headers.len();
    let picture = match kind {
        "line" | "bar" | "area" => {
            series::cartesian(&f, kind, plot["stacked"] == true, plot["horizontal"] == true)
        }
        "pie" if cols == 2 && n <= 24 => special::pie(&f),
        "funnel" if cols == 2 && n <= 24 => special::funnel(&f),
        "gauge" if cols == 2 && n == 1 => special::gauge(&f),
        "scatter" if cols <= 3 => series::scatter(&f),
        "radar" if (3..=12).contains(&n) => special::radar(&f),
        "heatmap" if cols == 2 && n <= 366 => special::heatmap(&f),
        "gantt" if (3..=4).contains(&cols) && n <= 60 => series::timeline(&f),
        "candlestick" if cols == 5 && n <= 120 => series::candles(&f),
        "sankey" if cols == 3 && n <= 100 => special::flows(&f),
        _ => return None,
    }?;
    // The kind is whitelisted above. The full table follows, including each exact numeric spelling.
    Some(format!(r#"<figure class="plot {kind}" aria-hidden="true">{picture}</figure>"#))
}

/// Grouped integer measures can use the same display as a pinned chart.
/// Monetary values stay in the parent's formatted bars, never on a minor-unit axis.
pub(super) fn groups(kind: &str, values: &[(String, i64, String)], headers: [&str; 2]) -> Option<String> {
    if !matches!(kind, "bar" | "line" | "pie" | "area") || values.len() > 366 {
        return None;
    }
    let frame = Frame {
        headers: headers.into_iter().map(str::to_owned).collect(),
        rows: values.iter().map(|(k, n, _)| vec![k.clone(), n.to_string()]).collect(),
    };
    let figure = match kind {
        "pie" if values.len() <= 24 => special::pie(&frame),
        "pie" => None,
        _ => series::cartesian(&frame, kind, false, false),
    }?;
    Some(format!(r#"<figure class="plot {kind}" aria-hidden="true">{figure}</figure>"#))
}

pub(super) const STYLE: &str = r#"
.plot{margin:16px auto;max-width:720px;font-variant-numeric:tabular-nums;overflow-wrap:anywhere}
.plot svg{display:block;width:100%;max-width:580px;margin:auto}.plot text{font:13px system-ui,sans-serif;fill:var(--ink)}
.plot .gridline{stroke:var(--line)}.plot .axis{stroke:var(--muted);stroke-width:1}
.plot .key{display:flex;gap:6px 18px;flex-wrap:wrap;justify-content:center;margin:8px 0;font-size:13px}
.plot .key span{min-width:0}.plot i{display:inline-block;background:currentColor;width:10px;height:10px;margin-right:6px;border-radius:2px}
.c0{color:#088058}.c1{color:#4463d8}.c2{color:#c45c15}.c3{color:#8850c9}.c4{color:#bc3971}.c5{color:#168099}
@media(prefers-color-scheme:dark){.c0{color:#42c795}.c1{color:#92acff}.c2{color:#ffad78}.c3{color:#c7a4fd}.c4{color:#fd96c0}.c5{color:#6bd6ec}}
.plot .matrix{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(90px,100%),1fr));gap:4px}
.matrix div{padding:6px 9px;border-radius:5px}.matrix b{display:block}.plot .amount{font-size:32px;font-weight:600}
.plot+.figures{font-variant-numeric:tabular-nums;overflow-wrap:anywhere}.figures th,.figures td{vertical-align:top}
@media print{.grid{display:block}.w{margin:12px 0;overflow:visible}.plot{break-inside:avoid;print-color-adjust:exact}.figures thead{display:table-header-group}tr{break-inside:avoid}}
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn draw(kind: &str, rows: Value) -> Option<String> {
        let spec = json!({"type":"table","plot":{"kind":kind}});
        figure(&spec, &[("k", "Key"), ("v", "Value")], rows.as_array().unwrap())
    }

    #[test]
    fn bad_or_partial_data_keeps_the_table_alone() {
        for row in [
            json!({}),
            json!({"v":3}),
            json!({"k":"First","v":null}),
            json!({"k":"First","v":"NaN"}),
            json!({"k":"First","v":"inf"}),
            json!({"k":"First","v":"1e40"}),
        ] {
            assert!(draw("line", json!([{"k":"Before","v":1},row])).is_none());
        }
        assert!(draw("gauge", json!([{"k":"9","v":"0"}])).is_none());
        assert!(draw("pie", json!([{"k":"Sales","v":"-2"}])).is_none());
        assert!(draw("pie", json!([{"k":"Sales","v":"0"}])).is_none());
        assert!(draw("not-a-chart", json!([{"k":"Sales","v":"3"}])).is_none());
        assert!(draw("bar", json!([{"k":"Sales","v":"12"}])).unwrap().contains("<rect"));
    }

    #[test]
    fn labels_stay_plain_text_and_the_order_is_stable() {
        let label = "</title><script>bad()</script>";
        let rows = json!([{"k":label,"v":1,"extra":"not selected"},{"k":"<b>A & B","v":4}]);
        for kind in ["bar", "pie", "line", "area", "heatmap", "funnel"] {
            let a = draw(kind, rows.clone()).unwrap();
            assert_eq!(a, draw(kind, rows.clone()).unwrap());
            assert!(a.contains("&lt;"));
            for forbidden in ["<script", "<b>A", "not selected", "href=", "NaN", "Infinity"] {
                assert!(!a.contains(forbidden));
            }
        }
    }

    #[test]
    fn cycles_bad_ohlc_and_reversed_days_are_not_silently_drawn() {
        let plot = |kind| json!({"plot":{"kind":kind}});
        let labels = [("a", "A"), ("b", "B"), ("c", "C")];
        let cycle = json!([{"a":"North","b":"South","c":"12"},{"a":"South","b":"North","c":"1"}]);
        assert!(figure(&plot("sankey"), &labels, cycle.as_array().unwrap()).is_none());
        let back = json!([{"a":"Audit","b":"2027-01-03","c":"2027-01-01"}]);
        assert!(figure(&plot("gantt"), &labels, back.as_array().unwrap()).is_none());
        let invalid = json!([{"a":"2027-01-01","b":"12","c":"4","d":"1","e":"3"}]);
        assert!(
            figure(
                &plot("candlestick"),
                &[("a", "Date"), ("b", "Open"), ("c", "High"), ("d", "Low"), ("e", "Close")],
                invalid.as_array().unwrap()
            )
            .is_none()
        );
    }
}
