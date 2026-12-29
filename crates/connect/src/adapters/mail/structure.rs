//! What an email is made of, read from an IMAP FETCH answer, so that its words can be fetched
//! without its files. All of it is outside text: a piece that cannot be understood is `Unknown`,
//! never a guess, and nothing here fetches or opens anything.

use crate::connector::Attachment;

/// Lists inside lists. Real mail stays in single figures; this only keeps the stack safe.
const DEPTH: usize = 40;

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Item {
    Nil,
    Atom(String),
    Text(Vec<u8>),
    List(Vec<Item>),
}

impl Item {
    fn number(&self) -> Option<u64> {
        match self {
            Item::Atom(s) => s.parse().ok(),
            Item::Text(b) => std::str::from_utf8(b).ok()?.parse().ok(),
            _ => None,
        }
    }
    fn word(&self) -> Option<String> {
        match self {
            Item::Text(b) => Some(String::from_utf8_lossy(b).trim().to_ascii_lowercase()),
            _ => None,
        }
    }
}

struct Scan<'a> {
    b: &'a [u8],
    at: usize,
}

impl Scan<'_> {
    fn peek(&self) -> Option<u8> {
        self.b.get(self.at).copied()
    }
    fn item(&mut self, depth: usize) -> Option<Item> {
        match self.peek()? {
            b'(' => {
                let depth = depth.checked_sub(1)?;
                self.at += 1;
                let mut list = vec![];
                loop {
                    match self.peek()? {
                        b' ' => self.at += 1,
                        b')' => {
                            self.at += 1;
                            return Some(Item::List(list));
                        }
                        _ => list.push(self.item(depth)?),
                    }
                }
            }
            b'"' => self.quoted(),
            b'{' => self.literal(),
            _ => self.atom(),
        }
    }
    fn quoted(&mut self) -> Option<Item> {
        let mut out = vec![];
        loop {
            self.at += 1;
            match self.peek()? {
                b'"' => {
                    self.at += 1;
                    return Some(Item::Text(out));
                }
                b'\r' | b'\n' => return None,
                b'\\' => {
                    self.at += 1;
                    out.push(self.peek()?);
                }
                b => out.push(b),
            }
        }
    }
    fn literal(&mut self) -> Option<Item> {
        let rest = &self.b[self.at + 1..];
        let end = rest.iter().position(|b| *b == b'}')?;
        let size: usize = std::str::from_utf8(&rest[..end]).ok()?.parse().ok()?;
        let start = self.at + 1 + end + 1 + 2;
        if self.b.get(start - 2..start)? != b"\r\n" {
            return None;
        }
        let bytes = self.b.get(start..start.checked_add(size)?)?;
        self.at = start + size;
        Some(Item::Text(bytes.to_vec()))
    }
    fn atom(&mut self) -> Option<Item> {
        let from = self.at;
        while let Some(b) = self.peek() {
            match b {
                // `BODY[HEADER.FIELDS (DATE)]<0>` is one name.
                b'[' => self.at += self.b[self.at..].iter().position(|b| *b == b']')? + 1,
                b' ' | b'(' | b')' | b'"' | b'{' | 0..=31 | 127 => break,
                _ => self.at += 1,
            }
        }
        if from == self.at {
            return None;
        }
        let atom = String::from_utf8_lossy(&self.b[from..self.at]).to_string();
        Some(if atom.eq_ignore_ascii_case("NIL") { Item::Nil } else { Item::Atom(atom) })
    }
}

/// The attributes of one message in a FETCH answer.
#[derive(Debug)]
pub(super) struct Row(Vec<(String, Item)>);

impl Row {
    pub fn get(&self, name: &str) -> Option<&Item> {
        self.0.iter().find(|(n, _)| attr(n) == name).map(|(_, v)| v)
    }
    pub fn number(&self, name: &str) -> Option<u64> {
        self.get(name)?.number()
    }

    pub fn unique(&self, name: &str) -> Option<&Item> {
        let mut items = self.0.iter().filter(|(n, _)| attr(n) == name).map(|(_, v)| v);
        items.next().filter(|_| items.next().is_none())
    }

    pub fn exact(&self, name: &str) -> Option<&Item> {
        self.qualified(name, name)
    }

    pub fn partial_from_start(&self, name: &str) -> Option<&Item> {
        self.qualified(name, &format!("{name}<0>"))
    }

    fn qualified(&self, name: &str, expected: &str) -> Option<&Item> {
        let mut items = self.0.iter().filter(|(n, _)| attr(n) == name);
        let (key, value) = items.next()?;
        (key == expected && items.next().is_none()).then_some(value)
    }
}

fn attr(name: &str) -> &str {
    // Existing callers treat partial reads as the requested attribute. A download also checks the origin.
    name.split('<').next().unwrap_or_default()
}

#[derive(Debug)]
pub(super) enum Answer {
    Row(Row),
    /// A FETCH answer that cannot be read.
    Broken,
    /// Any other news from the server.
    Other,
}

pub(super) fn answer(data: &[u8]) -> Answer {
    let mut words = data.splitn(4, |b| *b == b' ');
    let (Some(b"*"), Some(_), Some(kind), Some(rest)) =
        (words.next(), words.next(), words.next(), words.next())
    else {
        return Answer::Other;
    };
    if !kind.eq_ignore_ascii_case(b"FETCH") {
        return Answer::Other;
    }
    let mut scan = Scan { b: rest, at: 0 };
    let Some(Item::List(list)) = scan.item(DEPTH) else { return Answer::Broken };
    if list.len() % 2 != 0 || !rest[scan.at..].iter().all(u8::is_ascii_whitespace) {
        return Answer::Broken;
    }
    let mut row = vec![];
    let mut items = list.into_iter();
    while let (Some(name), Some(value)) = (items.next(), items.next()) {
        let Item::Atom(name) = name else { return Answer::Broken };
        row.push((name.to_ascii_uppercase(), value));
    }
    Answer::Row(Row(row))
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Leaf {
    /// The section number the server knows this part by, such as `1.2`.
    pub path: String,
    /// Such as `text/plain`.
    pub mime: String,
    pub charset: Option<String>,
    pub content_id: Option<String>,
    pub encoding: String,
    /// Bytes as sent, before decoding.
    pub size: Option<u64>,
    pub attached: bool,
    name: Option<String>,
}

#[derive(Debug, PartialEq)]
pub(super) enum Part {
    Many { kind: String, parts: Vec<Part> },
    One(Leaf),
    Unknown,
}

/// Which version to read when an email offers the same words more than once.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Want {
    Plain,
    Html,
}

impl Part {
    pub fn read(item: &Item) -> Part {
        Part::at(item, "")
    }

    fn at(item: &Item, path: &str) -> Part {
        let Item::List(list) = item else { return Part::Unknown };
        if !matches!(list.first(), Some(Item::List(_))) {
            return leaf(list, if path.is_empty() { "1" } else { path }).map_or(Part::Unknown, Part::One);
        }
        // The parts, then the kind. A part in between that is not a list keeps its number.
        let Some((n, kind)) = list.iter().enumerate().find_map(|(i, v)| Some((i, v.word()?))) else {
            return Part::Unknown;
        };
        let parts = list[..n].iter().enumerate().map(|(i, child)| {
            let n = i + 1;
            Part::at(child, &if path.is_empty() { n.to_string() } else { format!("{path}.{n}") })
        });
        Part::Many { kind, parts: parts.collect() }
    }

    /// Something in it may be words that cannot be read here.
    pub fn doubtful(&self) -> bool {
        match self {
            Part::Many { kind, parts } => kind == "encrypted" || parts.iter().any(Part::doubtful),
            Part::One(_) => false,
            Part::Unknown => true,
        }
    }

    /// The parts that make up the message, in order, from both sides of any attachment.
    pub fn texts(&self, want: Want) -> Vec<&Leaf> {
        self.words(want, true, false)
    }

    fn words(&self, want: Want, first: bool, related: bool) -> Vec<&Leaf> {
        let (kind, parts) = match self {
            Part::Many { kind, parts } => (kind.as_str(), parts),
            Part::One(l) if l.is_body(first, related) => return vec![l],
            _ => return vec![],
        };
        let each = parts.iter().enumerate().map(|(i, p)| p.words(want, i == 0, kind == "related"));
        if kind != "alternative" {
            return each.flatten().collect();
        }
        let mut options: Vec<Vec<&Leaf>> = each.filter(|o| !o.is_empty()).collect();
        let filled = |o: &Vec<&Leaf>| o.iter().any(|l| l.size != Some(0));
        if options.iter().any(filled) {
            options.retain(filled);
        }
        let pick = match want {
            Want::Plain => options.iter().position(|o| o.iter().all(|l| !l.is_html())),
            Want::Html => options.iter().rposition(|o| o.iter().any(|l| l.is_html())),
        };
        // The last version is the fullest one.
        pick.or(options.len().checked_sub(1)).map(|i| options.swap_remove(i)).unwrap_or_default()
    }

    /// Everything that is not the message itself: name, type and size only.
    pub fn files(&self) -> Vec<Attachment> {
        self.attachment_leaves().into_iter().map(Leaf::metadata).collect()
    }

    pub fn attachment_leaves(&self) -> Vec<&Leaf> {
        let mut out = vec![];
        self.list_files(true, false, &mut out);
        out
    }

    fn list_files<'a>(&'a self, first: bool, related: bool, out: &mut Vec<&'a Leaf>) {
        match self {
            Part::Many { kind, parts } => {
                for (i, p) in parts.iter().enumerate() {
                    p.list_files(i == 0, kind == "related", out);
                }
            }
            Part::One(l) if !l.is_body(first, related) => out.push(l),
            _ => {}
        }
    }
}

impl Leaf {
    pub fn metadata(&self) -> Attachment {
        Attachment {
            name: self.name.clone().unwrap_or_else(|| "attachment".into()),
            mime: self.mime.clone(),
            size: self.size.unwrap_or(0),
            reference: None,
        }
    }

    pub fn is_html(&self) -> bool {
        self.mime == "text/html"
    }
    /// The same rule as for a message read whole (mail-parser, after RFC 8621): a text with a file
    /// name is a file, unless it is what its container starts with.
    fn is_body(&self, first: bool, related: bool) -> bool {
        matches!(self.mime.as_str(), "text/plain" | "text/html")
            && !self.attached
            && (first || (!related && self.name.is_none()))
    }
}

type Params = Vec<(String, Vec<u8>)>;

fn params(item: &Item) -> Params {
    let Item::List(list) = item else { return vec![] };
    let (pairs, _) = list.as_chunks::<2>();
    pairs
        .iter()
        .filter_map(|pair| match pair {
            [name, Item::Text(value)] => Some((name.word()?, value.clone())),
            _ => None,
        })
        .collect()
}

/// A word that is safe to put back into a header of our own.
fn token(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 80
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'+' | b':'))
}

fn leaf(list: &[Item], path: &str) -> Option<Leaf> {
    let [kind, sub, about, id, _description, encoding, size, more @ ..] = list else { return None };
    let (kind, sub) = (kind.word()?, sub.word()?);
    let mime =
        if token(&kind) && token(&sub) { format!("{kind}/{sub}") } else { "application/octet-stream".into() };
    let about = params(about);
    // Where the disposition stands depends on the type, and servers leave fields out. It is the only
    // field shaped `(word (..))` or `(word NIL)`.
    let disposition = more.iter().find_map(|v| match v {
        Item::List(l) => match l.as_slice() {
            [how, with @ (Item::List(_) | Item::Nil)] => Some((how.word()?, params(with))),
            _ => None,
        },
        _ => None,
    });
    let (how, with) = disposition.unwrap_or_default();
    Some(Leaf {
        path: path.into(),
        mime,
        content_id: match id {
            Item::Text(raw) => std::str::from_utf8(raw).ok().map(|s| s.trim().to_owned()),
            _ => None,
        },
        charset: about
            .iter()
            .find(|(k, _)| k == "charset")
            .map(|(_, v)| String::from_utf8_lossy(v).trim().to_string())
            .filter(|s| !s.is_empty()),
        encoding: encoding.word().unwrap_or_default(),
        size: size.number(),
        attached: how == "attachment",
        name: file_name(&about, &with),
    })
}

/// The file name as the mail parser reads it (split, percent-encoded and encoded-word names), by
/// putting the parameters back into a header.
fn file_name(about: &Params, with: &Params) -> Option<String> {
    let mut raw = b"Content-Type: application/octet-stream".to_vec();
    add_name(&mut raw, about, "name");
    raw.extend_from_slice(b"\r\nContent-Disposition: attachment");
    add_name(&mut raw, with, "filename");
    raw.extend_from_slice(b"\r\n\r\n");
    let m = mail_parser::MessageParser::default().parse(&raw)?;
    // Marks that reorder text could make a program look like a picture.
    let shown = |c: &char| {
        !c.is_control()
            && !matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    let name: String = m.attachment_name()?.chars().filter(shown).take(255).collect();
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_string())
}

fn add_name(raw: &mut Vec<u8>, given: &Params, key: &str) {
    for (name, value) in given {
        let ours = name.strip_prefix(key).is_some_and(|rest| {
            rest.is_empty()
                || (rest.starts_with('*') && rest.bytes().all(|b| b.is_ascii_digit() || b == b'*'))
        });
        if !ours {
            continue;
        }
        raw.extend_from_slice(format!("; {name}=").as_bytes());
        // Percent-encoded values are only read without quotes.
        if !value.is_empty() && value.iter().all(|b| b.is_ascii_alphanumeric() || b"%'-._".contains(b)) {
            raw.extend_from_slice(value);
            continue;
        }
        raw.push(b'"');
        for b in value.iter().filter(|b| !b.is_ascii_control()) {
            if matches!(b, b'"' | b'\\') {
                raw.push(b'\\');
            }
            raw.push(*b);
        }
        raw.push(b'"');
    }
}
