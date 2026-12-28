//! Small labels for finished visual replies. The underlying message stays untouched.
use crate::view::{TextSize, View};
use chausar_files::documents::{blocks::find_fenced_code, text::decode_html_entities};
use chausar_kernel::Result;
use regex::Regex;
use rusqlite::Connection;
use serde::Deserialize;
use std::sync::LazyLock;

const CHARTS: &[&str] = &[
    "bar",
    "line",
    "area",
    "pie",
    "funnel",
    "gauge",
    "radar",
    "heatmap",
    "scatter",
    "candlestick",
    "gantt",
    "sankey",
];

pub(crate) fn message_title(db: &Connection, id: &str) -> Result<Option<String>> {
    let mut query = db.prepare_cached(
        "SELECT body->>'$.type' AS kind, coalesce(body->>'$.text', body->'$.spec') AS content
         FROM message_parts WHERE message_id=? AND kind IN ('text','view')
         AND length(CAST(content AS BLOB)) <= 64000 ORDER BY idx",
    )?;
    let mut parts = query.query([id])?;
    while let Some(row) = parts.next()? {
        let content: String = row.get(1)?;
        let label = match row.get::<_, String>(0)?.as_str() {
            "text" => title(&content),
            "view" => serde_json::from_str(&content).ok().and_then(|view| view_title(&view)),
            _ => None,
        };
        if let Some(label) = label {
            return Ok(Some(label));
        }
    }
    Ok(None)
}

fn view_title(view: &View) -> Option<String> {
    match view {
        View::Chart { series, .. } => {
            clean(&series.iter().map(|s| s.label.as_str()).collect::<Vec<_>>().join(", "))
        }
        View::Stack { items } => match items.as_slice() {
            [View::Text { text, size: Some(TextSize::Heading), .. }, rest @ ..]
                if rest.iter().any(|item| matches!(item, View::Chart { .. })) =>
            {
                clean(text)
            }
            _ => None,
        },
        _ => None,
    }
}

fn title(text: &str) -> Option<String> {
    if text.len() > 64_000 || !(text.contains("```") || text.contains("~~~")) {
        return None;
    }
    find_fenced_code(text, |language, source| {
        let language = language.to_ascii_lowercase();
        if source.len() > 48_000 {
            return None;
        }
        match language.as_str() {
            "html" => page_title(source),
            "poster" => poster_title(source),
            "chart" => chart_title(&language, source),
            kind if CHARTS.contains(&kind) => chart_title(kind, source),
            _ => None,
        }
    })
}

fn page_title(mut html: &str) -> Option<String> {
    // Accept document metadata at the start, stopping when the body begins. Consume whole
    // comments, quoted attributes and raw head elements before looking for a title tag.
    static HEAD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r#"(?is)^\s*(?:<!--.*?-->|<!doctype\s+html\s*>|"#,
            r#"<(?:html|head|meta|link|base)(?:\s+(?:[^<>"']|"[^"]*"|'[^']*')*)?/?>|"#,
            r#"<script(?:\s+(?:[^<>"']|"[^"]*"|'[^']*')*)?>.*?</script\s*>|"#,
            r#"<style(?:\s+(?:[^<>"']|"[^"]*"|'[^']*')*)?>.*?</style\s*>|"#,
            r#"<title(?:\s+(?:[^<>"']|"[^"]*"|'[^']*')*)?>([^<>]*)</title\s*>)"#,
        ))
        .expect("document head pattern")
    });
    while let Some(tag) = HEAD.captures(html) {
        if let Some(title) = tag.get(1) {
            return clean(&decode_html_entities(title.as_str()));
        }
        html = &html[tag.get(0)?.end()..];
    }
    None
}

fn chart_title(language: &str, source: &str) -> Option<String> {
    let mut title = None;
    let mut keys = Vec::new();
    for line in source.lines().map(str::trim).filter(|s| !s.is_empty()) {
        let Some((key, value)) = line.split_once(':') else { break };
        let key = key.trim().to_ascii_lowercase();
        if !matches!(key.as_str(), "type" | "title" | "unit" | "stacked" | "horizontal") {
            break;
        }
        let value = value.trim();
        if keys.contains(&key) || value.is_empty() || value.chars().count() > 140 {
            return None;
        }
        match key.as_str() {
            "title" => title = clean(value),
            "type" => {
                let kind = value.to_ascii_lowercase();
                if !CHARTS.contains(&kind.as_str()) || (language != "chart" && language != kind) {
                    return None;
                }
            }
            "stacked" | "horizontal" if !matches!(value, "true" | "false") => return None,
            _ => {}
        }
        keys.push(key);
    }
    title
}

fn poster_title(source: &str) -> Option<String> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Poster {
        headline: String,
        subline: Option<String>,
    }
    if source.len() > 3200 {
        return None;
    }
    let posters = serde_json::from_str::<Vec<Poster>>(source).ok()?;
    let valid = |s: &str, max| {
        !s.trim().is_empty() && s.encode_utf16().count() <= max && !s.chars().any(char::is_control)
    };
    if posters.len() > 3
        || posters
            .iter()
            .any(|p| !valid(&p.headline, 96) || p.subline.as_deref().is_some_and(|s| !valid(s, 160)))
    {
        return None;
    }
    clean(&posters.first()?.headline)
}

fn clean(text: &str) -> Option<String> {
    if text.chars().any(|c| {
        (c.is_control() && !c.is_whitespace())
            || matches!(c, '\u{061c}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    }) {
        return None;
    }
    let text = crate::types::brief(text, 140);
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_titles_from_finished_standalone_fences() {
        for (reply, expected) in [
            ("```html\n<title>फ़सल &amp; मौसम</title>\n```", "फ़सल & मौसम"),
            (
                "Before\n\n~~~line\r\nTitle:  Sales  by month\r\nMonth,Sales\r\nMay,3\r\n~~~~",
                "Sales by month",
            ),
            ("```chart\nTitle: Dispatch dates\n```", "Dispatch dates"),
            ("```poster\n[{\"headline\":\"Spring fair\"}]\n```", "Spring fair"),
        ] {
            assert_eq!(title(reply).as_deref(), Some(expected));
        }
        for reply in [
            "```html\n<title>Draft</title>",
            "> ```html\n> <title>Example</title>\n> ```",
            "````text\n```html\n<title>Example</title>\n```\n````",
            "```poster\n[{\"headline\":\"Draft\",\"image\":\"extra\"}]\n```",
            "```chart\nTitle: First\nTitle: Second\n```",
            "```chart\nTitle: Unknown chart\nType: unknown\n```",
            "Plain reply",
        ] {
            assert_eq!(title(reply), None, "{reply}");
        }
    }

    #[test]
    fn reads_page_metadata_as_text_and_ignores_active_or_hidden_content() {
        assert_eq!(
            page_title("<!-- <title>Comment</title> --><meta content=\"x > <title>Attribute</title>\"><script>const t = '<title>Script</title>'</script><style>x{}</style><TITLE>A &lt; B &amp; C</TITLE><body>private</body>").as_deref(),
            Some("A < B & C"),
        );
        for html in [
            "<svg><title>Icon</title></svg>",
            "<template><title>Hidden</title></template>",
            "<body><title>Not metadata</title></body>",
            "<title>Fake &#x202e; direction</title>",
            "<title> </title>",
        ] {
            assert_eq!(page_title(html), None, "{html}");
        }
        assert_eq!(page_title("<title>& मौसम</title>").as_deref(), Some("& मौसम"));
    }

    #[test]
    fn reads_the_visible_chart_heading_and_leaves_notes_out() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE message_parts(message_id TEXT, idx INTEGER, body TEXT);").unwrap();
        let parts = [
            serde_json::json!({"type":"note", "text":"```html\n<title>Note</title>\n```"}),
            serde_json::json!({"type":"view", "spec":{"type":"stack", "items":[
                {"type":"text", "size":"heading", "text":"Fixture totals"},
                {"type":"chart", "kind":"bar", "x":"day", "series":[{"key":"y", "label":"Orders"}],
                 "data":[{"day":"Friday", "y":5}]}
            ]}}),
        ];
        for (index, part) in parts.iter().enumerate() {
            db.execute("INSERT INTO message_parts VALUES ('fixture',?,?)", (index as i64, part.to_string()))
                .unwrap();
        }
        assert_eq!(message_title(&db, "fixture").unwrap().as_deref(), Some("Fixture totals"));
        db.execute("DELETE FROM message_parts WHERE idx=1", []).unwrap();
        assert_eq!(message_title(&db, "fixture").unwrap(), None);
    }
}
