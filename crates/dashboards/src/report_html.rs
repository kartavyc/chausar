//! The preview and static export use one serializer. Only fixed element
//! names, checked values and escaped text survive. Author styles are only
//! emitted in the sandboxed frame, never in a larger dashboard document.
mod chart;
mod style;
use crate::render::esc;
use chausar_kernel::{Error, Result};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd, html};
use scraper::{ElementRef, Html, Node};
use std::{borrow::Cow, collections::BTreeMap};

const MAX_BYTES: usize = 64 * 1024;
const MAX_NODES: usize = 4096;
const MAX_DEPTH: usize = 32;
const CSS: &str = include_str!("report_html/report.css");

// Diagnostics stay outside the document. A source-only change must not reload
// a reader's frame, or echo discarded code or addresses into a download.
#[derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub(crate) struct ReportPreview {
    html: String,
    omitted_styles: usize,
    omitted_actions: usize,
}

/// The enclosing iframe must also have an empty sandbox attribute.
pub(crate) fn preview(format: &str, body: &str) -> Result<ReportPreview> {
    let report = render(format, body, true)?;
    let content = report.out;
    let styles = report.styles;
    let attributes = report.body;
    let lang = report.lang;
    let html = format!(
        r#"<!doctype html><html{lang}><head><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'">
<meta name="referrer" content="no-referrer"><meta name="viewport" content="width=device-width, initial-scale=1">
<style>{CSS}</style><style>{styles}</style></head><body{attributes}>{content}</body></html>"#
    );
    Ok(ReportPreview { html, omitted_styles: report.omitted_styles, omitted_actions: report.omitted_actions })
}

fn complex() -> Error {
    Error::invalid("Split this report into smaller sections with fewer nested lists or tables.")
}
fn unsupported() -> Error {
    Error::invalid("Remove links, media, forms and scripts. Use headings, lists, tables or static charts.")
}
fn empty() -> Error {
    Error::invalid("Add some text to the report body.")
}

pub(crate) fn fragment(format: &str, body: &str) -> Result<String> {
    Ok(render(format, body, false)?.out)
}

fn render(format: &str, body: &str, frame: bool) -> Result<Report> {
    if body.len() > MAX_BYTES {
        return Err(Error::invalid("Keep each report under 64 KB or split it across pages."));
    }
    let source = body.trim_start_matches('\u{feff}');
    if source.trim().is_empty() {
        return Err(empty());
    }
    if source.contains('\0') {
        return Err(Error::invalid("Remove unreadable characters from the report."));
    }
    let markup = match format {
        "html" => Cow::Borrowed(source.trim()),
        "markdown" => Cow::Owned(markdown(source)?),
        _ => return Err(Error::invalid("Choose HTML or Markdown for the report.")),
    };
    // Limit the parser's input too. A tiny file can contain thousands of
    // unclosed elements. Do not walk the result beyond the depth bound.
    if markup.matches('<').count() > MAX_NODES * 2 {
        return Err(complex());
    }
    // Supply a doctype to snippets so real parse errors are distinguishable
    // from the expected "missing doctype" of otherwise valid report bodies.
    let html = if markup.get(..9).is_some_and(|s| s.eq_ignore_ascii_case("<!doctype")) {
        Html::parse_document(&markup)
    } else {
        Html::parse_document(&format!("<!doctype html>{markup}"))
    };
    if html.tree.nodes().take(MAX_NODES + 1).count() > MAX_NODES {
        return Err(complex());
    }
    let mut report = Report {
        frame,
        omitted_styles: 0,
        omitted_actions: 0,
        text: false,
        out: String::from("<article class=\"report-body\" dir=\"auto\">"),
        styles: String::new(),
        body: String::new(),
        lang: String::new(),
    };
    for node in html.tree.root().children() {
        if let Some(root) = ElementRef::wrap(node) {
            report.write(root, 0)?;
        }
    }
    if !html.errors.is_empty() {
        return Err(Error::invalid("Check the report for missing or mismatched HTML tags."));
    }
    if !report.text {
        return Err(empty());
    }
    report.out.push_str("</article>");
    Ok(report)
}

struct Report {
    frame: bool,
    omitted_styles: usize,
    omitted_actions: usize,
    styles: String,
    body: String,
    lang: String,
    text: bool,
    out: String,
}

fn attributes(node: ElementRef<'_>, styled: bool, omitted: &mut usize) -> Result<String> {
    let mut out = String::new();
    if styled {
        let mut classes: Vec<_> =
            node.value().classes().filter(|v| style::name(v)).map(|v| format!("r-{v}")).collect();
        if let Some(id) = node.attr("id").filter(|v| style::name(v)) {
            classes.push(format!("i-{id}"));
        }
        if !classes.is_empty() {
            out.push_str(&format!(" class=\"{}\"", classes.join(" ")));
        }
    }
    if let Some(raw) = node.attr("style") {
        let (css, skipped) = style::declarations(raw, false)?;
        *omitted += skipped;
        if !css.is_empty() {
            out.push_str(&format!(" style=\"{}\"", esc(&css)));
        }
    }
    if let Some(lang) = node.attr("lang").filter(|v| style::name(v)) {
        out.push_str(&format!(" lang=\"{lang}\""));
    }
    Ok(out)
}

impl Report {
    fn write(&mut self, node: ElementRef<'_>, depth: usize) -> Result<()> {
        if depth > MAX_DEPTH {
            return Err(complex());
        }
        let elem = node.value();
        if elem.name() == "svg" {
            return chart::write(node, &mut self.out, depth, true);
        }
        if &*elem.name.ns != "http://www.w3.org/1999/xhtml" {
            return Err(unsupported());
        }
        self.omitted_actions += elem.attrs().filter(|(name, _)| name.starts_with("on")).count();
        let tag = match elem.name() {
            "html" => {
                if let Some(lang) = node.attr("lang").filter(|v| style::name(v)) {
                    self.lang = format!(" lang=\"{lang}\"");
                }
                ""
            }
            "head" => "",
            "body" => {
                if self.frame {
                    self.body = attributes(node, !self.styles.is_empty(), &mut self.omitted_styles)?;
                }
                ""
            }
            "style"
                if node.parent().and_then(ElementRef::wrap).is_some_and(|n| n.value().name() == "head") =>
            {
                self.styles.push_str(&style::stylesheet(&node.text().collect::<String>())?);
                return Ok(());
            }
            "script" => {
                return Err(Error::invalid(
                    "Remove scripts from the report. Use a static chart or table for the figures.",
                ));
            }
            "link" => {
                return Err(Error::invalid(
                    "Remove links to other files. Put simple styles in the report itself.",
                ));
            }
            // Never render a supplied window title or any metadata. Refresh,
            // external links and unusual head elements are refused.
            "title" => return Ok(()),
            "meta"
                if elem.attr("http-equiv").is_none()
                    && (elem.attr("charset").is_some()
                        || elem.attr("name").is_some_and(|v| {
                            matches!(
                                v.to_ascii_lowercase().as_str(),
                                "viewport" | "description" | "author" | "color-scheme"
                            )
                        })) =>
            {
                return Ok(());
            }
            "main" if self.frame => "main",
            "main" => "div",
            "br" | "hr" | "wbr" | "col" => {
                self.out.push_str(&format!("<{}>", elem.name()));
                return Ok(());
            }
            t @ ("section" | "article" | "header" | "footer" | "aside" | "div" | "span" | "p" | "h1"
            | "h2" | "h3" | "h4" | "h5" | "h6" | "figure" | "figcaption" | "blockquote" | "pre"
            | "strong" | "b" | "em" | "i" | "code" | "kbd" | "samp" | "var" | "mark" | "del" | "ins"
            | "u" | "s" | "small" | "sub" | "sup" | "abbr" | "cite" | "q" | "time" | "bdi" | "ol"
            | "ul" | "li" | "dl" | "dt" | "dd" | "table" | "thead" | "tbody" | "tfoot" | "tr" | "th"
            | "td" | "caption" | "colgroup") => t,
            _ => return Err(unsupported()),
        };
        if tag == "table" {
            self.out.push_str("<div class=\"report-scroll\" tabindex=\"0\">");
        }
        if !tag.is_empty() {
            self.out.push('<');
            self.out.push_str(tag);
            if self.frame {
                self.out.push_str(&attributes(node, !self.styles.is_empty(), &mut self.omitted_styles)?);
            }
            if matches!(tag, "th" | "td") {
                for key in ["rowspan", "colspan"] {
                    if let Some(n) =
                        elem.attr(key).and_then(|s| s.parse::<u8>().ok()).filter(|n| (2..=64).contains(n))
                    {
                        self.out.push_str(&format!(" {key}=\"{n}\""));
                    }
                }
                if tag == "th"
                    && let Some(scope @ ("row" | "col" | "rowgroup" | "colgroup")) = elem.attr("scope")
                {
                    self.out.push_str(&format!(" scope=\"{scope}\""));
                }
            }
            if tag == "ol"
                && let Some(n) = elem.attr("start").and_then(|s| s.parse::<i32>().ok())
            {
                self.out.push_str(&format!(" start=\"{n}\""));
            }
            self.out.push('>');
        }
        for child in node.children() {
            if let Some(next) = ElementRef::wrap(child) {
                self.write(next, depth + 1)?;
            } else if let Node::Text(text) = child.value() {
                self.text |= !text.trim().is_empty();
                self.out.push_str(&esc(text));
            }
        }
        if !tag.is_empty() {
            self.out.push_str("</");
            self.out.push_str(tag);
            self.out.push('>');
        }
        if tag == "table" {
            self.out.push_str("</div>");
        }
        Ok(())
    }
}

/// Markdown is parsed as Markdown first. Numbered notes use text alone,
/// never a generated link, attribute or user-supplied identifier.
fn markdown(body: &str) -> Result<String> {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_DEFINITION_LIST;
    let mut events = Vec::new();
    let mut depth = 0usize;
    let mut notes = BTreeMap::new();
    for e in Parser::new_ext(body, options) {
        if events.len() >= MAX_NODES * 2 {
            return Err(complex());
        }
        if let Event::Start(_) = &e {
            depth += 1;
            if depth > MAX_DEPTH {
                return Err(complex());
            }
        } else if let Event::End(_) = &e {
            depth = depth.saturating_sub(1);
        }
        let next = notes.len() + 1;
        let e = match e {
            Event::Html(_) | Event::InlineHtml(_) | Event::Start(Tag::HtmlBlock) => {
                return Err(Error::invalid(
                    "Use Markdown without embedded HTML, or choose HTML for the whole report.",
                ));
            }
            Event::Start(Tag::Link { .. } | Tag::Image { .. }) => return Err(unsupported()),
            Event::TaskListMarker(done) => Event::Text(if done { "☑ " } else { "☐ " }.into()),
            Event::FootnoteReference(name) => {
                let n = notes.entry(name.to_string()).or_insert(next);
                Event::InlineHtml(format!("<sup>[{n}]</sup>").into())
            }
            Event::Start(Tag::FootnoteDefinition(name)) => {
                let n = notes.entry(name.to_string()).or_insert(next);
                Event::Html(format!("<aside><strong>[{n}]</strong> ").into())
            }
            Event::End(TagEnd::FootnoteDefinition) => Event::Html("</aside>".into()),
            other => other,
        };
        events.push(e);
    }
    let mut markup = String::new();
    html::push_html(&mut markup, events.into_iter());
    Ok(markup)
}

#[cfg(test)]
mod tests;
