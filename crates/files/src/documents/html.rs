//! A complete, printable web page from blocks: the HTML output and the source for PDF.

use super::Style;
use super::blocks::{Align, Block, Span, plain};

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\n' => o.push_str("<br>"),
            c => o.push(c),
        }
    }
    o
}
fn safe_link(u: &str) -> Option<&str> {
    let l = u.trim().to_ascii_lowercase();
    (l.starts_with("http://")
        || l.starts_with("https://")
        || l.starts_with("mailto:")
        || l.starts_with("tel:")
        || l.starts_with('#'))
    .then_some(u.trim())
}

fn spans(v: &[Span]) -> String {
    v.iter()
        .map(|s| {
            let mut t = esc(&s.text);
            if s.code {
                t = format!("<code>{t}</code>");
            }
            if s.italic {
                t = format!("<em>{t}</em>");
            }
            if s.bold {
                t = format!("<strong>{t}</strong>");
            }
            if let Some(u) = s.link.as_deref().and_then(safe_link) {
                t = format!("<a href=\"{}\">{t}</a>", esc(u));
            }
            t
        })
        .collect()
}

fn blocks(v: &[Block], out: &mut String) {
    for b in v {
        match b {
            Block::Heading(n, s) => out.push_str(&format!("<h{n}>{}</h{n}>\n", spans(s))),
            Block::Para(s) => out.push_str(&format!("<p>{}</p>\n", spans(s))),
            Block::List { ordered, start, items } => {
                let tag = if *ordered { "ol" } else { "ul" };
                let st = if *ordered && *start != 1 { format!(" start=\"{start}\"") } else { String::new() };
                out.push_str(&format!("<{tag}{st}>\n"));
                for it in items {
                    out.push_str("<li>");
                    // A single paragraph in an item reads better without its margins.
                    if let [Block::Para(s)] = it.as_slice() {
                        out.push_str(&spans(s));
                    } else {
                        blocks(it, out);
                    }
                    out.push_str("</li>\n");
                }
                out.push_str(&format!("</{tag}>\n"));
            }
            Block::Table { align, head, rows } => {
                let a = |i: usize| match align.get(i) {
                    Some(Align::Right) => " class=\"r\"",
                    Some(Align::Center) => " class=\"c\"",
                    _ => "",
                };
                out.push_str("<table>\n<thead><tr>");
                for (i, h) in head.iter().enumerate() {
                    out.push_str(&format!("<th{}>{}</th>", a(i), spans(h)));
                }
                out.push_str("</tr></thead>\n<tbody>\n");
                for r in rows {
                    out.push_str("<tr>");
                    for (i, c) in r.iter().enumerate() {
                        out.push_str(&format!("<td{}>{}</td>", a(i), spans(c)));
                    }
                    out.push_str("</tr>\n");
                }
                out.push_str("</tbody></table>\n");
            }
            Block::Quote(v) => {
                out.push_str("<blockquote>");
                blocks(v, out);
                out.push_str("</blockquote>\n");
            }
            Block::Code(c) => {
                out.push_str(&format!("<pre><code>{}</code></pre>\n", esc(c).replace("<br>", "\n")))
            }
            Block::Rule => out.push_str("<hr>\n"),
        }
    }
}

const FONTS: &str = "\"Inter\", \"Segoe UI\", \"Helvetica Neue\", Arial, \"Noto Sans\", \"Noto Sans Devanagari\", \"Kohinoor Devanagari\", \"Devanagari Sangam MN\", \"Nirmala UI\", \"Mangal\", sans-serif";

fn css(style: Style) -> String {
    let base = format!(
        "@page {{ size: A4; margin: 18mm 18mm 20mm 18mm; }}
*{{ box-sizing: border-box; }}
html {{ -webkit-print-color-adjust: exact; print-color-adjust: exact; }}
body {{ font-family: {FONTS}; color: #1d2433; font-size: 10.5pt; line-height: 1.5; margin: 0 auto; max-width: 800px; padding: 24px; }}
@media print {{ body {{ padding: 0; max-width: none; }} }}
h1 {{ font-size: 22pt; line-height: 1.2; margin: 0 0 6pt; color: #111827; letter-spacing: -0.01em; }}
h2 {{ font-size: 13pt; margin: 18pt 0 6pt; color: #1e3a8a; break-after: avoid; }}
h3 {{ font-size: 11pt; margin: 12pt 0 4pt; break-after: avoid; }}
h4 {{ font-size: 10.5pt; margin: 10pt 0 2pt; }}
p {{ margin: 0 0 7pt; }}
ul, ol {{ margin: 0 0 8pt; padding-left: 18pt; }}
li {{ margin: 0 0 3pt; }}
a {{ color: #1d4ed8; text-decoration: none; }}
table {{ width: 100%; border-collapse: collapse; margin: 6pt 0 12pt; font-size: 10pt; break-inside: auto; }}
tr {{ break-inside: avoid; }}
th {{ text-align: left; background: #eef2ff; color: #1e3a8a; font-weight: 600; border-bottom: 1.5px solid #c7d2fe; padding: 6pt 8pt; }}
td {{ border-bottom: 1px solid #e5e7eb; padding: 6pt 8pt; vertical-align: top; }}
.r {{ text-align: right; font-variant-numeric: tabular-nums; }} .c {{ text-align: center; }}
tbody tr:last-child td {{ border-bottom: 1.5px solid #c7d2fe; }}
blockquote {{ margin: 8pt 0; padding: 6pt 12pt; border-left: 3px solid #c7d2fe; background: #f8fafc; color: #374151; }}
code {{ font-family: \"SF Mono\", Menlo, Consolas, monospace; font-size: 9pt; background: #f3f4f6; padding: 1px 4px; border-radius: 3px; }}
pre {{ background: #f3f4f6; padding: 8pt; border-radius: 4px; white-space: pre-wrap; }}
pre code {{ background: none; padding: 0; }}
hr {{ border: 0; border-top: 1px solid #e5e7eb; margin: 14pt 0; }}
"
    );
    let extra = match style {
        Style::Resume => "
body { font-size: 10pt; line-height: 1.4; }
h1 { font-size: 24pt; text-align: center; margin-bottom: 2pt; }
h1 + p { text-align: center; color: #4b5563; font-size: 9.5pt; margin-bottom: 10pt; }
h2 { font-size: 10.5pt; text-transform: uppercase; letter-spacing: 0.08em; color: #111827; border-bottom: 1.2px solid #111827; padding-bottom: 2pt; margin-top: 12pt; }
h3 { margin-top: 8pt; }
h3 + p { color: #4b5563; font-style: italic; margin-bottom: 3pt; }
ul { margin-bottom: 4pt; } li { margin-bottom: 1.5pt; }
",
        Style::Proposal => "
h1 { font-size: 26pt; color: #1e3a8a; border-bottom: 3px solid #1e3a8a; padding-bottom: 8pt; margin-bottom: 10pt; }
h1 + p { color: #4b5563; font-size: 11pt; margin-bottom: 18pt; }
h2 { font-size: 14pt; border-left: 4px solid #1e3a8a; padding-left: 8pt; }
",
        Style::Letter => "
body { font-size: 11pt; line-height: 1.6; }
h1 { font-size: 16pt; }
p { margin-bottom: 10pt; }
",
        Style::Document => "",
    };
    base + extra
}

/// A whole page. `lang` sets hyphenation and font choice; Devanagari text is detected per page.
pub fn render(title: &str, body: &[Block], style: Style) -> String {
    let mut inner = String::new();
    blocks(body, &mut inner);
    let lang =
        if plain_all(body).chars().any(|c| ('\u{0900}'..='\u{097F}').contains(&c)) { "hi" } else { "en" };
    format!(
        "<!DOCTYPE html>\n<html lang=\"{lang}\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>{}</title>\n<style>\n{}</style>\n</head>\n<body>\n{inner}</body>\n</html>\n",
        esc(title),
        css(style)
    )
}

fn plain_all(v: &[Block]) -> String {
    let mut s = String::new();
    for b in v {
        match b {
            Block::Heading(_, x) | Block::Para(x) => s += &plain(x),
            Block::List { items, .. } => items.iter().for_each(|i| s += &plain_all(i)),
            Block::Quote(i) => s += &plain_all(i),
            Block::Table { head, rows, .. } => {
                head.iter().for_each(|c| s += &plain(c));
                rows.iter().flatten().for_each(|c| s += &plain(c));
            }
            Block::Code(c) => s += c,
            Block::Rule => {}
        }
    }
    s
}
