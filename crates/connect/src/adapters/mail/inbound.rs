//! Reading new mail with a bound on everything the server sends. A message of ordinary size is read
//! whole. For a larger one only its headers, its structure and its text parts are asked for, so its
//! files stay in the mailbox. When some of the words may be missing, `meta.body_incomplete` says so.
//! `BODY.PEEK` leaves every message as unread as it was.

use super::structure::{self, Answer, Item, Leaf, Part, Row, Want};
use super::*;
use std::collections::BTreeMap;
use std::time::Duration;

/// Up to this size a message is read whole, files and all.
const WHOLE: usize = 2 * 1024 * 1024;
/// Whole messages asked for in one go.
const TOGETHER: u64 = 4 * 1024 * 1024;
const HEADERS: usize = 256 * 1024;
const STRUCTURE: usize = 512 * 1024;
/// All text of one large message, as sent.
const TEXT: usize = 512 * 1024;
const TEXT_PARTS: usize = 40;
const FILES: usize = 200;
/// What an answer says around the bytes that were asked for.
const AROUND: usize = 16 * 1024;
/// The most one command may bring, also what is thrown away.
const ANSWERS: usize = 32 * 1024 * 1024;

struct Reader<'a> {
    l: &'a mut Line,
    /// Bytes this command may still bring.
    left: usize,
    /// Bytes of one answer that are kept.
    keep: usize,
    data: Vec<u8>,
    over: bool,
    /// The end of the last line, where the size of a literal stands.
    tail: Vec<u8>,
}

impl Reader<'_> {
    /// Take exactly `n` bytes, or up to the end of the line.
    async fn take(&mut self, n: Option<usize>) -> Result<()> {
        let too_much = || net("IMAP", false, "far more was sent than was asked for");
        // Refused by its announced size, before waiting for any of it.
        if n.is_some_and(|n| n > self.left) {
            return Err(too_much());
        }
        let mut want = n;
        self.tail.clear();
        while want != Some(0) {
            let buf = tokio::time::timeout(Duration::from_secs(60), self.l.s.fill_buf())
                .await
                .map_err(|_| net("IMAP", false, "timed out"))?
                .map_err(|e| net("IMAP", false, e))?;
            if buf.is_empty() {
                return Err(net("IMAP", false, "closed"));
            }
            let (size, done) = match (want, buf.iter().position(|b| *b == b'\n')) {
                (Some(n), _) => (n.min(buf.len()), n <= buf.len()),
                (None, Some(end)) => (end + 1, true),
                (None, None) => (buf.len(), false),
            };
            if size > self.left {
                return Err(too_much());
            }
            let piece = &buf[..size];
            let room = self.keep.saturating_sub(self.data.len());
            self.data.extend_from_slice(&piece[..size.min(room)]);
            self.over |= size > room;
            if want.is_none() {
                self.tail.extend_from_slice(piece);
                self.tail.drain(..self.tail.len().saturating_sub(32));
            }
            self.l.s.consume(size);
            self.left -= size;
            want = want.map(|n| n - size);
            if done {
                break;
            }
        }
        Ok(())
    }

    /// One answer with its literals in place, and whether it was cut to `keep`.
    async fn answer(&mut self) -> Result<(Vec<u8>, bool)> {
        self.over = false;
        loop {
            self.take(None).await?;
            match literal(&self.tail) {
                Some(n) => self.take(Some(n)).await?,
                None => return Ok((std::mem::take(&mut self.data), self.over)),
            }
        }
    }
}

/// `{n}` at the end of a line: that many bytes follow.
fn literal(line: &[u8]) -> Option<usize> {
    let line = line.strip_suffix(b"\n")?;
    let line = line.strip_suffix(b"\r").unwrap_or(line).strip_suffix(b"}")?;
    let digits = &line[line.iter().rposition(|b| *b == b'{')? + 1..];
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    // A number that does not fit is refused as more than was asked for.
    Some(std::str::from_utf8(digits).ok()?.parse().unwrap_or(usize::MAX))
}

/// Login and mailbox selection need only short status lines, never literals.
pub(super) async fn control(m: &mut Imap, command: &str) -> Result<(Lines, String)> {
    m.n += 1;
    let tag = format!("a{} ", m.n);
    m.l.write("IMAP", false, format!("{tag}{command}\r\n").as_bytes()).await?;
    completion(m, &tag, None).await
}

// A synchronizing literal keeps the words on this computer until the
// selected server asks for them. Use the same bounds as other control replies.
pub(super) async fn append(
    m: &mut Imap,
    folder: &str,
    data: &[u8],
    check: &mut (dyn FnMut() -> Result<()> + Send),
) -> Result<String> {
    m.n += 1;
    let tag = format!("a{} ", m.n);
    let command = format!("{tag}APPEND {} (\\Draft \\Seen) {{{}}}\r\n", quote(folder), data.len());
    m.l.write("IMAP", false, command.as_bytes()).await?;
    let (rows, status) = completion(m, &tag, Some((data, check))).await?;
    if rows.iter().any(|(line, _)| line.to_ascii_uppercase().starts_with("* OK [UIDVALIDITY ")) {
        return Err(net("IMAP", true, "mailbox validity announced during APPEND"));
    }
    Ok(status)
}

type Literal<'a> = (&'a [u8], &'a mut (dyn FnMut() -> Result<()> + Send));

async fn completion(m: &mut Imap, tag: &str, mut pending: Option<Literal<'_>>) -> Result<(Lines, String)> {
    let appending = pending.is_some();
    let mut reader =
        Reader { l: &mut m.l, left: 64 * 1024, keep: 8192, data: vec![], over: false, tail: vec![] };
    let mut lines = vec![];
    loop {
        reader.take(None).await?;
        if reader.over || literal(&reader.tail).is_some() {
            return Err(net("IMAP", false, "an unexpected control reply"));
        }
        let line = std::str::from_utf8(&reader.data)
            .map_err(|_| net("IMAP", false, "an unreadable control reply"))?
            .trim_end_matches(['\r', '\n']);
        if status(line, "*", "BYE") {
            return Err(net("IMAP", false, "closed"));
        }
        if pending.is_some() && line.to_ascii_uppercase().starts_with("* OK [UIDVALIDITY ") {
            return Err(Error::invalid("The mail server refused the request."));
        }
        if let Some((bytes, check)) = pending.as_mut()
            && (line == "+" || line.starts_with("+ "))
        {
            check()?;
            reader.l.write("IMAP", true, bytes).await?;
            reader.l.write("IMAP", true, b"\r\n").await?;
            pending = None;
        } else if let Some(rest) = line.strip_prefix(tag) {
            return if pending.is_none()
                && rest.split_ascii_whitespace().next().is_some_and(|s| s.eq_ignore_ascii_case("OK"))
            {
                Ok((lines, rest.into()))
            } else if appending
                && pending.is_none()
                && !status(line, tag.trim(), "NO")
                && !status(line, tag.trim(), "BAD")
            {
                Err(net("IMAP", true, "an unexpected APPEND completion"))
            } else {
                Err(Error::invalid("The mail server refused the request."))
            };
        } else {
            lines.push((line.to_owned(), None));
        }
        reader.data.clear();
    }
}

fn status(line: &str, prefix: &str, code: &str) -> bool {
    let mut words = line.split_ascii_whitespace();
    words.next() == Some(prefix) && words.next().is_some_and(|word| word.eq_ignore_ascii_case(code))
}

pub(super) async fn greeting(l: &mut Line) -> Result<()> {
    let mut reader = Reader { l, left: 8192, keep: 8192, data: vec![], over: false, tail: vec![] };
    reader.take(None).await?;
    if std::str::from_utf8(&reader.data).ok().is_some_and(|line| status(line, "*", "OK")) {
        Ok(())
    } else {
        Err(net("IMAP", false, "an unexpected greeting"))
    }
}

// A mailbox list can have literal names. Bound the reply before keeping them in memory.
pub(super) async fn list(m: &mut Imap, pattern: &str) -> Result<Lines> {
    list_command(m, &format!("LIST \"\" {}", quote(pattern))).await
}

pub(super) async fn list_command(m: &mut Imap, command: &str) -> Result<Lines> {
    m.n += 1;
    let tag = format!("a{} ", m.n);
    m.l.write("IMAP", false, format!("{tag}{command}\r\n").as_bytes()).await?;
    let mut reader =
        Reader { l: &mut m.l, left: 2 * 1024 * 1024, keep: 4096, data: vec![], over: false, tail: vec![] };
    let mut rows = vec![];
    let invalid = || net("IMAP", false, "the folder list could not be read");
    loop {
        let (reply, over) = reader.answer().await?;
        if over {
            return Err(invalid());
        }
        if let Some(status) = reply.strip_prefix(tag.as_bytes()) {
            return if status.get(..3).is_some_and(|s| s.eq_ignore_ascii_case(b"OK ")) {
                Ok(rows)
            } else {
                Err(invalid())
            };
        }
        let end = reply.iter().position(|b| *b == b'\n').ok_or_else(invalid)? + 1;
        let line = std::str::from_utf8(&reply[..end]).map_err(|_| invalid())?.trim_end_matches(['\r', '\n']);
        let name =
            literal(&reply[..end]).and_then(|len| reply.get(end..end.checked_add(len)?)).map(<[u8]>::to_vec);
        rows.push((line.to_owned(), name));
    }
}

struct Fetched {
    rows: Vec<Row>,
    /// Some answer was too long or could not be understood.
    broken: bool,
    refused: Option<Error>,
}

impl Fetched {
    fn has(&self, uid: u64) -> bool {
        self.rows.iter().any(|r| r.number("UID") == Some(uid))
    }
    fn item(&self, uid: u64, name: &str) -> Option<&Item> {
        self.rows.iter().filter(|r| r.number("UID") == Some(uid)).find_map(|r| r.get(name))
    }
    fn bytes(&self, uid: u64, name: &str) -> Option<&[u8]> {
        match self.item(uid, name)? {
            Item::Text(b) => Some(b),
            _ => None,
        }
    }

    fn unique_body(&self, uid: u64, name: &str) -> Option<&Row> {
        if self.broken || self.refused.is_some() {
            return None;
        }
        let mut rows = self.rows.iter().filter(|r| r.number("UID") == Some(uid));
        let row = rows.next()?;
        if rows.next().is_some()
            || row.exact("UID").is_none()
            || (row.partial_from_start(name).is_none() && row.exact(name).is_none())
        {
            return None;
        }
        Some(row)
    }

    fn inbox_date(&self, uid: u64) -> Option<i64> {
        internal_date(self.unique_body(uid, "BODY[]")?)
    }
}

fn internal_date(row: &Row) -> Option<i64> {
    let Item::Text(raw) = row.unique("INTERNALDATE")? else { return None };
    let date = std::str::from_utf8(raw).ok()?;
    chrono::DateTime::parse_from_str(date.trim_start(), "%e-%b-%Y %H:%M:%S %z")
        .ok()
        .map(|at| at.timestamp_millis())
}

/// `UID FETCH`, keeping up to `keep` bytes of each answer. A refusal is an answer too.
async fn fetch(m: &mut Imap, uids: &str, items: &str, keep: usize) -> Result<Fetched> {
    fetch_with_limit(m, uids, items, keep, ANSWERS).await
}

pub(super) async fn fetch_one(m: &mut Imap, uid: u32, items: &str, limit: usize) -> Result<Row> {
    let mut answer = fetch_with_limit(m, &uid.to_string(), items, limit, limit + AROUND).await?;
    if answer.broken || answer.refused.is_some() || answer.rows.len() != 1 {
        return Err(organize::changed());
    }
    let row = answer.rows.pop().ok_or_else(organize::changed)?;
    if !matches!(row.exact("UID"), Some(Item::Atom(value)) if organize::number(value) == Some(uid)) {
        return Err(organize::changed());
    }
    Ok(row)
}

async fn fetch_with_limit(
    m: &mut Imap,
    uids: &str,
    items: &str,
    keep: usize,
    budget: usize,
) -> Result<Fetched> {
    m.n += 1;
    let tag = format!("a{} ", m.n);
    m.l.write("IMAP", false, format!("{tag}UID FETCH {uids} ({items})\r\n").as_bytes()).await?;
    let mut out = Fetched { rows: vec![], broken: false, refused: None };
    let mut r = Reader { l: &mut m.l, left: budget, keep, data: vec![], over: false, tail: vec![] };
    loop {
        let (data, over) = r.answer().await?;
        if let Some(status) = data.strip_prefix(tag.as_bytes()) {
            let code = status.split(u8::is_ascii_whitespace).next().unwrap_or_default();
            if over || !code.eq_ignore_ascii_case(b"OK") {
                let rest = String::from_utf8_lossy(status).trim().chars().take(200).collect::<String>();
                out.refused =
                    Some(Error::new(Code::InvalidInput, format!("The mail server refused: {rest}")));
            }
            return Ok(out);
        }
        // The selected mailbox must remain the same across the size, header and
        // body reads. Re-examine on the next poll before trusting any more UIDs.
        const VALIDITY: &[u8] = b"* OK [UIDVALIDITY ";
        if data.get(..VALIDITY.len()).is_some_and(|prefix| prefix.eq_ignore_ascii_case(VALIDITY)) {
            return Err(net("IMAP", false, "mailbox validity announced during FETCH"));
        }
        let mut words = data.split(u8::is_ascii_whitespace);
        if words.next() == Some(b"*") && words.next().is_some_and(|word| word.eq_ignore_ascii_case(b"BYE")) {
            return Err(net("IMAP", false, "closed"));
        }
        match structure::answer(&data) {
            _ if over => out.broken = true,
            Answer::Row(row) => out.rows.push(row),
            Answer::Broken => out.broken = true,
            Answer::Other => {}
        }
    }
}

/// The messages `from..=to` of the open folder, oldest first. An error leaves the caller's place
/// where it was, so nothing is passed over in silence.
pub(super) async fn read(
    m: &mut Imap,
    validity: u64,
    from: u64,
    to: u64,
    ours: &str,
) -> Result<Vec<Inbound>> {
    read_range(m, validity, from..=to, ours, None).await
}

pub(super) struct SelectedFolder<'a> {
    pub key: &'a str,
    pub enrolled_at: i64,
}

pub(super) async fn read_range(
    m: &mut Imap,
    validity: u64,
    range: std::ops::RangeInclusive<u64>,
    ours: &str,
    folder: Option<SelectedFolder<'_>>,
) -> Result<Vec<Inbound>> {
    let items = if folder.is_some() { "UID RFC822.SIZE FLAGS INTERNALDATE" } else { "UID RFC822.SIZE" };
    let list = fetch(m, &format!("{}:{}", range.start(), range.end()), items, AROUND).await?;
    if let Some(e) = list.refused {
        return Err(e);
    }
    if list.broken {
        return Err(net("IMAP", false, "the list of new messages could not be read"));
    }
    let mut sizes: BTreeMap<u64, Option<u64>> = BTreeMap::new();
    for row in &list.rows {
        if let Some(uid) = row.number("UID").filter(|u| range.contains(u)) {
            if let Some(folder) = &folder {
                // UIDNEXT establishes the starting point. INTERNALDATE also keeps an older
                // message copied or moved into a watched folder from looking newly delivered.
                let invalid = || net("IMAP", false, "new folder messages have incomplete metadata");
                let at = internal_date(row).ok_or_else(invalid)?;
                let Some(Item::List(flags)) = row.unique("FLAGS") else { return Err(invalid()) };
                if at < folder.enrolled_at.div_euclid(1000) * 1000
                    || flags.iter().any(|flag| {
                        matches!(flag, Item::Atom(word)
                        if word.eq_ignore_ascii_case("\\Draft") || word.eq_ignore_ascii_case("\\Deleted"))
                    })
                {
                    continue;
                }
            }
            let size = sizes.entry(uid).or_default();
            *size = size.or(row.number("RFC822.SIZE"));
        }
    }

    let mut groups: Vec<Vec<u64>> = vec![];
    let mut together = 0;
    for (uid, size) in &sizes {
        // A message of unknown size is treated as a large one.
        let Some(size) = size.filter(|s| *s <= WHOLE as u64) else { continue };
        match groups.last_mut() {
            Some(group) if together + size <= TOGETHER => group.push(*uid),
            _ => {
                groups.push(vec![*uid]);
                together = 0;
            }
        }
        together += size;
    }
    let id = |uid: u64| match &folder {
        Some(folder) => format!("folder:{}:{validity}:{uid}", folder.key),
        None => format!("{validity}:{uid}"),
    };
    let mut found: BTreeMap<u64, Option<Inbound>> = BTreeMap::new();
    for group in groups {
        let uids = group.iter().map(u64::to_string).collect::<Vec<_>>().join(",");
        // Some servers only estimate the size, so the answer is bounded as well.
        let want = format!("UID INTERNALDATE BODY.PEEK[]<0.{}>", WHOLE + 1);
        let got = fetch(m, &uids, &want, WHOLE + 1 + AROUND).await?;
        for uid in group {
            if let Some(raw) = got.bytes(uid, "BODY[]").filter(|raw| raw.len() <= WHOLE) {
                // A partial or ambiguous FETCH still belongs in the inbox, but
                // only a complete body and the server's timestamp may clear a watch.
                let complete = sizes[&uid] == Some(raw.len() as u64);
                let reply = if folder.is_none() && validity != 0 && complete {
                    got.inbox_date(uid).map_or(email::ReminderSource::None, email::ReminderSource::ImapInbox)
                } else {
                    email::ReminderSource::None
                };
                let mut item = email::read_message(raw, id(uid), None, ours, reply);
                if complete && let Some(msg) = &mut item {
                    use sha2::Digest;
                    if got.unique_body(uid, "BODY[]").is_some() {
                        keep_recipients(msg, raw);
                    }
                    msg.meta["imap_message_hash"] = json!(hex::encode(sha2::Sha256::digest(raw)));
                }
                found.insert(uid, item);
            }
        }
    }
    for uid in sizes.into_keys() {
        if let std::collections::btree_map::Entry::Vacant(place) = found.entry(uid) {
            place.insert(by_parts(m, uid, id(uid), ours).await?);
        }
    }
    Ok(found.into_values().flatten().collect())
}

// Only a complete, unambiguous IMAP header can supply a Reply all list.
// Never use body text, Bcc, Reply-To or the transport envelope.
fn keep_recipients(item: &mut Inbound, raw: &[u8]) {
    if let Some(message) = mail_parser::MessageParser::default().parse_headers(raw)
        && let Some(addresses) = crate::inbox::bot_mail::visible_addresses(&message)
    {
        item.meta["imap_visible"] = json!(addresses);
    }
}

/// One message without its files. `None` when it is no longer there.
async fn by_parts(m: &mut Imap, uid: u64, id: String, ours: &str) -> Result<Option<Inbound>> {
    let one = uid.to_string();
    let items = format!("UID BODY.PEEK[HEADER]<0.{}>", HEADERS + 1);
    let mut got = fetch(m, &one, &items, HEADERS + 1 + AROUND).await?;
    if let Some(e) = got.refused.take() {
        return Err(e);
    }
    let Some(head) = got.bytes(uid, "BODY[HEADER]") else {
        if got.broken || got.has(uid) {
            return Err(net("IMAP", false, "the headers of a message could not be read"));
        }
        return Ok(None);
    };
    let cut = head.len() > HEADERS;
    let Some(mut msg) = email::read(&head[..head.len().min(HEADERS)], id, None, ours) else {
        return Ok(None);
    };
    if cut {
        // What marks an automatic message may be in the rest: never answer it by itself.
        msg.meta["automatic"] = json!(true);
    } else if got.unique_body(uid, "BODY[HEADER]").is_some() {
        keep_recipients(&mut msg, head);
    }

    let got = fetch(m, &one, "UID BODYSTRUCTURE", STRUCTURE).await?;
    let tree = got.item(uid, "BODYSTRUCTURE").map_or(Part::Unknown, Part::read);
    msg.attachments = tree.files();
    let mut complete = !cut && !tree.doubtful() && msg.attachments.len() <= FILES;
    msg.attachments.truncate(FILES);

    let plain = tree.texts(Want::Plain);
    let (mut text, mut all) = words(m, uid, &plain).await?;
    if text.is_empty() {
        // An empty or unreadable plain version next to a real HTML one.
        let html = tree.texts(Want::Html);
        if html != plain {
            let (other, whole) = words(m, uid, &html).await?;
            all = whole && (all || !other.is_empty());
            text = other;
        }
    }
    complete &= all;
    msg.text = text;
    if !complete {
        msg.meta["body_incomplete"] = json!(true);
    }
    Ok(Some(msg))
}

/// The words of these parts, and whether they are all there.
async fn words(m: &mut Imap, uid: u64, parts: &[&Leaf]) -> Result<(String, bool)> {
    let mut out: Vec<String> = vec![];
    let mut left = TEXT;
    let mut all = parts.len() <= TEXT_PARTS;
    for part in parts.iter().take(TEXT_PARTS).filter(|p| p.size != Some(0)) {
        if left == 0 {
            all = false;
            break;
        }
        // One byte more than fits shows whether there is more.
        let items = format!("UID BODY.PEEK[{}]<0.{}>", part.path, left + 1);
        let got = fetch(m, &uid.to_string(), &items, left + 1 + AROUND).await?;
        let Some(raw) = got.bytes(uid, &format!("BODY[{}]", part.path)) else {
            all = false;
            continue;
        };
        let cut = raw.len() > left;
        let raw = &raw[..raw.len().min(left)];
        left -= raw.len();
        let short = part.size.is_some_and(|s| (raw.len() as u64) < s);
        let (text, clean) = decode(part, raw, cut || short);
        all &= clean && !cut && !short;
        if !text.trim().is_empty() {
            out.push(text.trim_end().to_string());
        }
    }
    Ok((out.join("\n\n"), all))
}

/// Text of one part, and whether every byte of it could be read. Decoding is the mail parser's, on
/// a message of our own with just this part. HTML becomes text; nothing it points to is opened.
fn decode(part: &Leaf, raw: &[u8], cut: bool) -> (String, bool) {
    if !matches!(part.encoding.as_str(), "7bit" | "8bit" | "binary" | "base64" | "quoted-printable") {
        return (String::new(), false);
    }
    let charset = part.charset.as_deref().map(|c| c.replace(|c: char| !c.is_ascii_graphic() || c == '"', ""));
    let mut message = format!("Content-Type: {}", part.mime);
    if let Some(charset) = charset {
        message.push_str(&format!("; charset=\"{}\"", charset.replace('\\', "")));
    }
    message.push_str(&format!("\r\nContent-Transfer-Encoding: {}\r\n\r\n", part.encoding));
    let mut message = message.into_bytes();
    message.extend_from_slice(raw);
    let parsed = mail_parser::MessageParser::default().parse(&message);
    let Some((text, problems)) = parsed.as_ref().and_then(|m| m.root_part().text_checked()) else {
        return (String::new(), false);
    };
    let mut text = text.as_ref();
    if cut {
        text = text.trim_end_matches('\u{fffd}');
        // A tag that lost its end is not a word.
        if part.is_html()
            && let Some(open) = text.rfind('<')
            && !text[open..].contains('>')
        {
            text = &text[..open];
        }
    }
    let text = if part.is_html() { mail_parser::html_to_text(text) } else { text.to_string() };
    (text, problems.is_empty())
}

#[cfg(test)]
mod tests;
