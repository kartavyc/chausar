//! A text reply can contain several charts as well as private prose, other code
//! and examples. Resolve exactly one closed block at the selected line. The
//! pinning caller supplies neither chart data nor Markdown. Both pinned and
//! manually entered charts project their columns as plain cells.

use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

/// Only the four basic charts have a matching native dashboard layout. All
/// plots retain a table for static publication and older dashboard readers.
pub(super) fn widget(plot: &Value) -> &str {
    match plot["kind"].as_str() {
        Some(kind @ ("line" | "area" | "bar" | "pie"))
            if plot["stacked"] == false && plot["horizontal"] == false =>
        {
            kind
        }
        _ => "table",
    }
}

fn marker(line: &str) -> Option<(&str, &str)> {
    let left = line.trim_start_matches(' ');
    if line.len() - left.len() > 3 {
        return None;
    }
    let ch = left.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let info = left.trim_start_matches(ch);
    let size = left.len() - info.len();
    (size >= 3).then(|| (&left[..size], info.trim()))
}

pub(super) fn read(text: &str, line: u32) -> Option<Value> {
    let mut open: Option<&str> = None;
    let mut lines = text.lines().enumerate();
    for (index, start) in lines.by_ref() {
        if index + 1 > line as usize {
            return None;
        }
        let Some((mark, info)) = marker(start) else { continue };
        if index + 1 == line as usize {
            // Never accept a shorter example nested in another code block.
            if open.is_some() || info.is_empty() || info.len() > 12 {
                return None;
            }
            let mut body = Vec::new();
            let mut size = 0;
            for (n, raw) in lines {
                if marker(raw).is_some_and(|(end, rest)| end.starts_with(mark) && rest.is_empty()) {
                    return chart(&info.to_ascii_lowercase(), body);
                }
                size += raw.encode_utf16().count() + usize::from(n > line as usize);
                if size > 48_000 {
                    return None;
                }
                if !raw.trim().is_empty() {
                    body.push(raw.trim());
                    if body.len() > 372 {
                        return None;
                    }
                }
            }
            return None;
        }
        match open {
            Some(previous) if mark.starts_with(previous) && info.is_empty() => open = None,
            None if !mark.starts_with('`') || !info.contains('`') => open = Some(mark),
            _ => {}
        }
    }
    None
}

// Match the chat reader's bounded, single-line CSV format. A misplaced quote
// or an extra value invalidates the entire chart rather than truncating it.
fn cells(line: &str) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut chars = line.chars().peekable();
    let mut cell = String::new();
    let (mut quoted, mut closed) = (false, false);
    while let Some(ch) = chars.next() {
        match ch {
            '"' if quoted && chars.next_if_eq(&'"').is_some() => cell.push('"'),
            '"' if quoted => {
                quoted = false;
                closed = true;
            }
            _ if quoted => cell.push(ch),
            ',' => {
                out.push(cell.trim().to_owned());
                cell.clear();
                closed = false;
            }
            '"' if !closed && cell.trim().is_empty() => {
                cell.clear();
                quoted = true;
            }
            '"' => return None,
            _ if closed && !ch.is_whitespace() => return None,
            _ => cell.push(ch),
        }
        if cell.len() > 640 || out.len() >= 8 {
            return None;
        }
    }
    out.push(cell.trim().to_owned());
    (!quoted && out.iter().all(|s| s.encode_utf16().count() <= 160)).then_some(out)
}

fn dimensions(kind: &str, cols: usize, rows: usize) -> bool {
    match kind {
        "gantt" => (3..=4).contains(&cols) && rows <= 60,
        "sankey" => cols == 3 && rows <= 100,
        "candlestick" => cols == 5 && rows <= 120,
        "radar" => (2..=6).contains(&cols) && (3..=12).contains(&rows),
        "scatter" => (2..=3).contains(&cols),
        "gauge" => cols == 2 && rows == 1,
        "pie" | "funnel" => cols == 2 && rows <= 24,
        "heatmap" => cols == 2,
        "line" | "bar" | "area" => (2..=6).contains(&cols),
        _ => false,
    }
}

fn numeric(kind: &str, column: usize) -> bool {
    match kind {
        "scatter" | "gauge" => column < 2,
        "gantt" => false,
        "sankey" => column == 2,
        _ => column > 0,
    }
}

fn valid_number(raw: &str, nonnegative: bool, positive: bool) -> bool {
    let Ok(n) = raw.parse::<f64>() else { return false };
    if n == 0.0 {
        let mantissa = raw.split(['e', 'E']).next().unwrap_or_default();
        return !positive && !mantissa.contains(['1', '2', '3', '4', '5', '6', '7', '8', '9']);
    }
    (1e-12..=9_007_199_254_740_991.0).contains(&n.abs()) && (!nonnegative || n > 0.0)
}

fn chart(language: &str, lines: Vec<&str>) -> Option<Value> {
    let mut config = HashMap::new();
    let mut lines = lines.into_iter().peekable();
    while let Some((key, value)) = lines.peek().and_then(|s| s.split_once(':')) {
        let key = key.trim().to_ascii_lowercase();
        if !matches!(key.as_str(), "type" | "title" | "unit" | "stacked" | "horizontal") {
            break;
        }
        let value = value.trim();
        if value.is_empty() || value.encode_utf16().count() > 140 || config.insert(key, value).is_some() {
            return None;
        }
        lines.next();
    }
    let get = |k: &str| config.get(k).copied().unwrap_or_default();
    let flag = |k| if config.contains_key(k) { get(k).parse::<bool>().ok() } else { Some(false) };
    let (stacked, horizontal) = (flag("stacked")?, flag("horizontal")?);
    let kind = config.get("type").copied().unwrap_or(language).to_ascii_lowercase();
    if language != "chart" && language != kind {
        return None;
    }
    table(&kind, get("title"), get("unit"), stacked, horizontal, lines)
}

/// The dashboard editor supplies the chart settings separately from the cells.
pub(crate) fn csv(kind: &str, unit: &str, stacked: bool, horizontal: bool, source: &str) -> Option<Value> {
    if source.encode_utf16().count() > 48_000 || unit.encode_utf16().count() > 140 {
        return None;
    }
    let lines = source.lines().map(str::trim).filter(|line| !line.is_empty()).collect::<Vec<_>>();
    table(kind, "", unit, stacked, horizontal, lines.into_iter())
}

fn table<'a>(
    kind: &str,
    title: &str,
    unit: &str,
    stacked: bool,
    horizontal: bool,
    mut lines: impl ExactSizeIterator<Item = &'a str>,
) -> Option<Value> {
    let labels = cells(lines.next()?)?;
    let x = labels.first()?.to_ascii_lowercase();
    if !(1..=366).contains(&lines.len())
        || !dimensions(kind, labels.len(), lines.len())
        || (stacked && !matches!(kind, "bar" | "area"))
        || (horizontal && (kind != "bar" || stacked || labels.len() != 2))
        || labels.iter().any(String::is_empty)
        || labels.iter().collect::<HashSet<_>>().len() != labels.len()
        || matches!(x.as_str(), "__proto__" | "constructor" | "prototype")
        || x.strip_prefix('n').is_some_and(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()))
    {
        return None;
    }
    let columns: Vec<_> = labels
        .iter()
        .enumerate()
        .map(|(i, label)| json!({"key":format!("c{i}"),"label":label,"numeric":numeric(kind,i)}))
        .collect();
    let nonnegative = stacked || matches!(kind, "radar" | "pie" | "gauge" | "funnel" | "sankey");
    let mut rows = Vec::new();
    for line in lines {
        let fields = cells(line)?;
        if fields.len() != labels.len() || fields.first()?.is_empty() {
            return None;
        }
        let mut row = Map::new();
        for (i, value) in fields.into_iter().enumerate() {
            if numeric(kind, i) && !valid_number(&value, nonnegative, kind == "gauge" && i == 1) {
                return None;
            }
            // Preserve labels and numeric spelling, including trailing zeros.
            row.insert(format!("c{i}"), Value::String(value));
        }
        rows.push(row);
    }
    Some(json!({
        "type":"table", "columns":columns, "rows":rows,
        "plot":{"kind":kind,"title":title,"unit":unit,"stacked":stacked,"horizontal":horizontal}
    }))
}

#[cfg(test)]
mod tests {
    use super::read;

    #[test]
    fn strict_csv_and_dimensions_for_text_only_providers() {
        for (kind, body) in [
            ("gantt", "Task,Start,End\nA,2026-01-01,2026-01-15"),
            ("sankey", "From,To,Count\nA,B,4"),
            ("candlestick", "Day,Open,High,Low,Close\nMon,2,4,1,3"),
            ("area", "stacked: true\nX,Y,Z\na,1,2"),
            ("bar", "horizontal: true\nX,Y\na,4"),
            ("radar", "X,Y\na,1\nb,2\nc,3"),
            ("scatter", "X,Y,Label\n.25,2e1,A"),
            ("gauge", "Value,Goal\n10,30"),
            ("pie", "X,Y\nA,0"),
            ("funnel", "X,Y\nA,1"),
            ("heatmap", "X,Y\na,-2"),
        ] {
            let view = read(&format!("~~~{kind}\r\n{body}\r\n~~~~"), 1).unwrap();
            assert_eq!(view["plot"]["kind"], kind);
        }
        for body in [
            "type: pie\na,b\na,-2",
            "type: gauge\na,b\na,0",
            "type: gauge\na,b\na,1\nb,2",
            "type: line\na,a\na,4",
            "type: bar\n__proto__,b\na,3",
            "type: bar\nn0,b\na,3",
            "type: bar\na,b\na,1e-900",
            "type: bar\na,b\na,Infinity",
            "type: bar\na,b\na,NaN",
            "type: bar\na,b\na,1,2",
            "type: bar\na,b\n\"open,4",
            "type: bar\na,b\na,9007199254740992",
            "type: line\ntype: bar\na,b\na,3",
            "type: bar\nstacked: true\na,b\nA,-2",
            "type: line\nhorizontal: true\na,b\nA,1",
            "type: html\na,b\na,3",
        ] {
            assert!(read(&format!("```chart\n{body}\n```"), 1).is_none(), "{body}");
        }
        assert!(read("```bar\na,b\na,1", 1).is_none());
        assert!(read("```bar\na,b\na,1\n~~~", 1).is_none());
        assert!(read(&format!("```bar\na,b\n{}```", "A,3\n".repeat(367)), 1).is_none());
        assert!(read(&format!("```bar\na,b\n{}A,3\n```", " ".repeat(48000)), 1).is_none());
    }
}
