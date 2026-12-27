//! The preview and static export use one serializer. Only fixed element
//! names and escaped text survive. No original attributes or HTML pass through.
use crate::render::esc;
use chausar_kernel::{Error, Result};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd, html};
use scraper::{ElementRef, Html, Node};
use std::{borrow::Cow, collections::BTreeMap};

const MAX_BYTES: usize = 64 * 1024;
const MAX_NODES: usize = 4096;
const MAX_DEPTH: usize = 32;
const CSS: &str = include_str!("report_html/report.css");

/// The enclosing iframe must also have an empty sandbox attribute.
pub(crate) fn document(format: &str, body: &str) -> Result<String> {
    let content = fragment(format, body)?;
    Ok(format!(
        r#"<!doctype html><html><head><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'">
<meta name="referrer" content="no-referrer"><meta name="viewport" content="width=device-width, initial-scale=1">
<style>{CSS}</style></head><body>{content}</body></html>"#
    ))
}

fn complex() -> Error {
    Error::invalid("Split this report into smaller sections with fewer nested lists or tables.")
}
fn unsupported() -> Error {
    Error::invalid(
        "Use static text, headings, lists and tables. Remove links, media, styles, forms and scripts.",
    )
}
fn empty() -> Error {
    Error::invalid("Add some text to the report body.")
}

pub(crate) fn fragment(format: &str, body: &str) -> Result<String> {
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
    let mut report =
        Report { text: false, out: String::from("<article class=\"report-body\" dir=\"auto\">") };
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
    Ok(report.out)
}

struct Report {
    text: bool,
    out: String,
}

impl Report {
    fn write(&mut self, node: ElementRef<'_>, depth: usize) -> Result<()> {
        if depth > MAX_DEPTH {
            return Err(complex());
        }
        let elem = node.value();
        if &*elem.name.ns != "http://www.w3.org/1999/xhtml" {
            return Err(unsupported());
        }
        let tag = match elem.name() {
            "html" | "head" | "body" => "",
            // Never render a supplied window title or any metadata. Refresh,
            // external links and unusual head elements are refused.
            "title" => return Ok(()),
            "meta"
                if elem.attr("http-equiv").is_none()
                    && (elem.attr("charset").is_some()
                        || elem.attr("name").is_some_and(|v| v.eq_ignore_ascii_case("viewport"))) =>
            {
                return Ok(());
            }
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
