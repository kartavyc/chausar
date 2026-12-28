//! Markdown read into a small block model that every output format renders from.

use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub link: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Heading(u8, Vec<Span>),
    Para(Vec<Span>),
    List { ordered: bool, start: u64, items: Vec<Vec<Block>> },
    Table { align: Vec<Align>, head: Vec<Vec<Span>>, rows: Vec<Vec<Vec<Span>>> },
    Quote(Vec<Block>),
    Code(String),
    Rule,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}

pub fn plain(spans: &[Span]) -> String {
    spans.iter().map(|s| s.text.as_str()).collect()
}

/// Find a complete, top-level fenced block without treating quoted examples as replies.
pub fn find_fenced_code<T>(md: &str, mut read: impl FnMut(&str, &str) -> Option<T>) -> Option<T> {
    let mut depth = 0;
    Parser::new(md).into_offset_iter().find_map(|(event, range)| match event {
        Event::Start(tag) => {
            depth += 1;
            let Tag::CodeBlock(CodeBlockKind::Fenced(language)) = tag else { return None };
            if depth != 1 {
                return None;
            }
            let (opening, body) = md[range].split_once('\n')?;
            let (body, closing) = body.rsplit_once('\n')?;
            let marker = opening.as_bytes().first().copied()?;
            let length = opening.bytes().take_while(|b| *b == marker).count();
            let closing = closing.trim();
            (closing.len() >= length && closing.bytes().all(|b| b == marker))
                .then(|| read(&language, body))
                .flatten()
        }
        Event::End(_) => {
            depth -= 1;
            None
        }
        _ => None,
    })
}

pub fn parse(md: &str) -> Vec<Block> {
    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_SMART_PUNCTUATION;
    let mut p = Builder::default();
    for ev in Parser::new_ext(md, opts) {
        p.event(ev);
    }
    p.finish()
}

/// Alignment, head cells, body rows, the row being read, and whether it is the head.
type TableParts = (Vec<Align>, Vec<Vec<Span>>, Vec<Vec<Vec<Span>>>, Vec<Vec<Span>>, bool);

#[derive(Default)]
struct Builder {
    /// Open containers: each collects blocks.
    stack: Vec<Frame>,
    out: Vec<Block>,
    spans: Vec<Span>,
    style: Span,
    code: Option<String>,
    table: Option<TableParts>,
}
enum Frame {
    Quote(Vec<Block>),
    List { ordered: bool, start: u64, items: Vec<Vec<Block>> },
    Item(Vec<Block>),
}

impl Builder {
    fn push(&mut self, b: Block) {
        match self.stack.last_mut() {
            Some(Frame::Quote(v)) | Some(Frame::Item(v)) => v.push(b),
            Some(Frame::List { items, .. }) => items.push(vec![b]),
            None => self.out.push(b),
        }
    }
    fn take_spans(&mut self) -> Vec<Span> {
        std::mem::take(&mut self.spans)
    }
    fn text(&mut self, t: &str) {
        if let Some(c) = self.code.as_mut() {
            c.push_str(t);
            return;
        }
        let mut s = self.style.clone();
        s.text = t.to_string();
        match self.spans.last_mut() {
            Some(last)
                if Span { text: String::new(), ..last.clone() }
                    == Span { text: String::new(), ..s.clone() } =>
            {
                last.text.push_str(t)
            }
            _ => self.spans.push(s),
        }
    }
    fn event(&mut self, ev: Event) {
        match ev {
            Event::Start(Tag::Paragraph) | Event::Start(Tag::Heading { .. }) => self.spans.clear(),
            Event::End(TagEnd::Paragraph) => {
                let s = self.take_spans();
                if !s.is_empty() {
                    self.push(Block::Para(s));
                }
            }
            Event::End(TagEnd::Heading(level)) => {
                let n = match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    HeadingLevel::H3 => 3,
                    _ => 4,
                };
                let s = self.take_spans();
                self.push(Block::Heading(n, s));
            }
            Event::Start(Tag::BlockQuote(_)) => self.stack.push(Frame::Quote(vec![])),
            Event::End(TagEnd::BlockQuote(_)) => {
                if let Some(Frame::Quote(v)) = self.stack.pop() {
                    self.push(Block::Quote(v));
                }
            }
            Event::Start(Tag::List(start)) => {
                let pending = self.take_spans();
                if !pending.is_empty() {
                    self.push(Block::Para(pending));
                }
                self.stack.push(Frame::List {
                    ordered: start.is_some(),
                    start: start.unwrap_or(1),
                    items: vec![],
                });
            }
            Event::End(TagEnd::List(_)) => {
                if let Some(Frame::List { ordered, start, items }) = self.stack.pop() {
                    self.push(Block::List { ordered, start, items });
                }
            }
            Event::Start(Tag::Item) => self.stack.push(Frame::Item(vec![])),
            Event::End(TagEnd::Item) => {
                // Tight lists give text without a paragraph.
                let loose = self.take_spans();
                if let Some(Frame::Item(mut v)) = self.stack.pop() {
                    if !loose.is_empty() {
                        v.push(Block::Para(loose));
                    }
                    if let Some(Frame::List { items, .. }) = self.stack.last_mut() {
                        items.push(v);
                    }
                }
            }
            Event::Start(Tag::CodeBlock(_)) => self.code = Some(String::new()),
            Event::End(TagEnd::CodeBlock) => {
                if let Some(c) = self.code.take() {
                    self.push(Block::Code(c.trim_end().to_string()));
                }
            }
            Event::Start(Tag::Table(al)) => {
                let align = al
                    .iter()
                    .map(|a| match a {
                        Alignment::Center => Align::Center,
                        Alignment::Right => Align::Right,
                        _ => Align::Left,
                    })
                    .collect();
                self.table = Some((align, vec![], vec![], vec![], false));
            }
            Event::Start(Tag::TableHead) => {
                if let Some(t) = self.table.as_mut() {
                    t.4 = true;
                }
            }
            Event::End(TagEnd::TableHead) => {
                if let Some(t) = self.table.as_mut() {
                    t.1 = std::mem::take(&mut t.3);
                    t.4 = false;
                }
            }
            Event::Start(Tag::TableCell) => self.spans.clear(),
            Event::End(TagEnd::TableCell) => {
                let s = self.take_spans();
                if let Some(t) = self.table.as_mut() {
                    t.3.push(s);
                }
            }
            Event::End(TagEnd::TableRow) => {
                if let Some(t) = self.table.as_mut() {
                    let row = std::mem::take(&mut t.3);
                    t.2.push(row);
                }
            }
            Event::End(TagEnd::Table) => {
                if let Some((align, head, rows, _, _)) = self.table.take() {
                    self.push(Block::Table { align, head, rows });
                }
            }
            Event::Start(Tag::Strong) => self.style.bold = true,
            Event::End(TagEnd::Strong) => self.style.bold = false,
            Event::Start(Tag::Emphasis) => self.style.italic = true,
            Event::End(TagEnd::Emphasis) => self.style.italic = false,
            Event::Start(Tag::Link { dest_url, .. }) => self.style.link = Some(dest_url.to_string()),
            Event::End(TagEnd::Link) => self.style.link = None,
            Event::Code(c) => {
                let mut s = self.style.clone();
                s.code = true;
                s.text = c.to_string();
                self.spans.push(s);
            }
            // Raw HTML is shown as text, never rendered: documents must not carry scripts.
            Event::Text(t) | Event::Html(t) | Event::InlineHtml(t) => self.text(&t),
            Event::SoftBreak => self.text(" "),
            Event::HardBreak => self.text("\n"),
            Event::Rule => self.push(Block::Rule),
            _ => {}
        }
    }
    fn finish(mut self) -> Vec<Block> {
        let s = self.take_spans();
        if !s.is_empty() {
            self.out.push(Block::Para(s));
        }
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_the_common_shapes() {
        let b = parse(
            "# Asha Rao\n\nPune · asha@example.com\n\n## Skills\n\n- **Rust**, SQL\n- Hindi: नमस्ते\n\n| Item | Fee |\n|---|--:|\n| Design | ₹40,000 |\n",
        );
        assert!(matches!(&b[0], Block::Heading(1, s) if plain(s) == "Asha Rao"));
        assert!(matches!(&b[3], Block::List { ordered: false, items, .. } if items.len() == 2));
        match &b[4] {
            Block::Table { head, rows, align } => {
                assert_eq!(plain(&head[1]), "Fee");
                assert_eq!(plain(&rows[0][1]), "₹40,000");
                assert_eq!(align[1], Align::Right);
            }
            other => panic!("{other:?}"),
        }
    }
}
