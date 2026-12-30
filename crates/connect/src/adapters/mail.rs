//! Any mailbox over IMAP (reading) and SMTP (sending), with a small client of our own so that a
//! send knows exactly whether it got past the point of no return (the end of DATA).
//! TLS by default (implicit on 993 and 465, STARTTLS on every other port); plain text only to this computer.

use super::email::{self, FindSent};
use super::*;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

pub(crate) mod attachment;
pub(crate) mod drafts;
pub(crate) mod filing;
pub(crate) mod folder_management;
pub(crate) mod folders;
mod inbound;
mod mark;
mod move_inbox;
pub(crate) mod organize;
mod references;
mod structure;

pub struct Mail(Manifest);

impl Mail {
    pub fn new() -> Self {
        Mail(Manifest {
            id: "mail".into(),
            name: "Email (IMAP and SMTP)".into(),
            enables: "Read and send email from any mailbox, such as Zoho, Fastmail, your web host or a company server.".into(),
            category: "messaging".into(),
            sign_in: vec![key_sign_in(
                SignInKind::Password,
                "Mail server details",
                vec![
                    Field::text("address", "Email address", "The address people write to."),
                    Field::text("imap_host", "IMAP server", "Such as imap.zoho.in. Your provider's help pages list it."),
                    Field::text("imap_port", "IMAP port", "Usually 993.").default("993"),
                    Field::text("smtp_host", "SMTP server", "Such as smtp.zoho.in."),
                    Field::text("smtp_port", "SMTP port", "Usually 465 or 587.").default("465"),
                    Field::text("username", "User name", "Often the full email address.").optional(),
                    Field::secret("password", "App password", "Create an app password in your mail account's security settings. Your normal password may be refused."),
                ],
            )],
            scopes: vec![],
            cost: "Free; uses your existing mailbox.".into(),
            setup: strings(&[
                "Find your provider's IMAP and SMTP server names in its help pages.",
                "Turn on IMAP access in the mailbox settings if it is off.",
                "Create an app password (needed when two-step sign-in is on) and paste it here.",
            ]),
            capabilities: strings(&["send email", "read email", "reply to email"]),
            triggers: strings(&["email received"]),
            alternatives: strings(&["gmail", "outlook"]),
            keywords: strings(&["email", "imap", "smtp", "mail", "zoho", "fastmail", "mailbox"]),
            verification: Verification::Documented,
            verification_note: None,
            docs_url: "https://www.rfc-editor.org/rfc/rfc9051".into(),
            base_url: String::new(),
            verbs: vec![
                verb::<email::Send>("send", "Send an email", Effect::Send, "Send an email through the SMTP server.").recipient("to").words("text").subject("subject"),
                verb::<organize::Folders>("folders", "List mail folders", Effect::Fetch, "List selectable move destinations for one connected IMAP account. Use a returned folder ID exactly as written."),
                verb::<references::Location>("location", "Find the current folder of a filed email", Effect::Read, "Find the last verified mailbox reference for a received email by its Chausar message ID."),
                verb::<mark::Mark>("mark_read", "Change an email's read status", Effect::Act, "Mark one received IMAP email read or unread by its Chausar message ID. This changes the message in the mailbox."),
                verb::<move_inbox::Move>("move", "Move emails from Inbox", Effect::Delete, "Move received messages from the connected Inbox to an existing folder. Requires IMAP MOVE. Check both folders if the result is uncertain."),
                verb::<FindSent>("find_sent", "Find a sent email", Effect::Fetch, "Look in the Sent folder for a message by its Message-ID."),
            ],
        })
    }
}

trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

struct Line {
    s: BufReader<Box<dyn Io>>,
}

fn net(what: &str, sent: bool, e: impl std::fmt::Display) -> Error {
    Error::new(Code::Unavailable, format!("The connection to the {what} server dropped."))
        .recovery("Check the server name and port, then try again.")
        .data(json!({ "sent": if sent { json!("unknown") } else { json!(false) } }))
        .detail(e.to_string())
}

fn local(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "::1")
}

async fn tls(host: &str, io: Box<dyn Io>) -> Result<Box<dyn Io>> {
    use rustls_platform_verifier::ConfigVerifierExt;
    let cfg = rustls::ClientConfig::with_platform_verifier()
        .map_err(|e| Error::internal("TLS is not available.").detail(e))?;
    let name = rustls::pki_types::ServerName::try_from(host.to_string())
        .map_err(|_| Error::invalid("That server name is not valid."))?;
    let s = tokio_rustls::TlsConnector::from(Arc::new(cfg))
        .connect(name, io)
        .await
        .map_err(|e| net("mail", false, e))?;
    Ok(Box::new(s))
}

/// Ports on which the connection is encrypted from the first byte. On every other the caller has to
/// ask for encryption (STARTTLS) before it says anything secret.
fn wrapped(port: u16) -> bool {
    port == 993 || port == 465
}

/// Connect: implicit TLS on 993/465, STARTTLS elsewhere (done by the caller), plain only locally.
async fn open(host: &str, port: u16, what: &str, plain: bool) -> Result<Box<dyn Io>> {
    if plain && !local(host) {
        return Err(Error::invalid("Plain connections are only allowed to this computer."));
    }
    let tcp = tokio::time::timeout(
        std::time::Duration::from_secs(20),
        tokio::net::TcpStream::connect((host, port)),
    )
    .await
    .map_err(|_| net(what, false, "timed out"))?
    .map_err(|e| net(what, false, e))?;
    if plain {
        return Ok(Box::new(tcp));
    }
    if wrapped(port) { tls(host, Box::new(tcp)).await } else { Ok(Box::new(tcp)) }
}

impl Line {
    async fn read(&mut self, what: &str, sent: bool) -> Result<String> {
        let mut l = String::new();
        let n = tokio::time::timeout(std::time::Duration::from_secs(60), self.s.read_line(&mut l))
            .await
            .map_err(|_| {
                Error::new(Code::Timeout, format!("The {what} server did not answer in time."))
                    .data(json!({ "sent": if sent { "unknown" } else { "false" } }))
            })?
            .map_err(|e| net(what, sent, e))?;
        if n == 0 {
            return Err(net(what, sent, "closed"));
        }
        Ok(l.trim_end_matches(['\r', '\n']).to_string())
    }
    async fn write(&mut self, what: &str, sent: bool, data: &[u8]) -> Result<()> {
        let w = self.s.get_mut();
        w.write_all(data).await.map_err(|e| net(what, sent, e))?;
        w.flush().await.map_err(|e| net(what, sent, e))
    }
}

mod smtp;
pub use smtp::smtp_send;

// ---------- IMAP ----------

struct Imap {
    l: Line,
    n: u32,
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

impl Imap {
    async fn connect(host: &str, port: u16, plain: bool, user: &str, pass: &str) -> Result<Imap> {
        if [user, pass].iter().any(|value| value.bytes().any(|b| matches!(b, 0 | b'\r' | b'\n'))) {
            return Err(Error::invalid("Check the mail server sign-in details."));
        }
        let io = open(host, port, "IMAP", plain).await?;
        let mut me = Imap { l: Line { s: BufReader::new(io) }, n: 0 };
        inbound::greeting(&mut me.l).await?;
        if !plain && !wrapped(port) {
            me = me.encrypted(host).await?;
        }
        inbound::control(&mut me, &format!("LOGIN {} {}", quote(user), quote(pass))).await.map_err(|e| {
            if e.code == Code::InvalidInput {
                Error::new(Code::AuthRequired, "The mail server refused the user name or password.")
                    .recovery("Check the app password, then repair the connection.")
                    .data(json!({ "connector": "mail" }))
            } else {
                e
            }
        })?;
        Ok(me)
    }
    /// STARTTLS, before the password is said. A server that does not offer it, or somebody in between
    /// who hides it or greets as already signed in, ends the connection. What arrived in clear text
    /// before the encryption is thrown away with the old reader.
    async fn encrypted(mut self, host: &str) -> Result<Imap> {
        let offered = inbound::control(&mut self, "CAPABILITY").await.is_ok_and(|(lines, _)| {
            lines.iter().any(|(l, _)| l.to_uppercase().split_whitespace().any(|w| w == "STARTTLS"))
        });
        if !offered || inbound::control(&mut self, "STARTTLS").await.is_err() {
            return Err(Error::invalid(
                "The mail server does not offer encryption on that port, so the password was not sent.",
            )
            .recovery("Use port 993 for reading mail."));
        }
        let io = tls(host, self.l.s.into_inner()).await?;
        Ok(Imap { l: Line { s: BufReader::new(io) }, n: self.n })
    }
    /// Run a command; return untagged lines, with literal bodies appended.
    async fn cmd(&mut self, c: &str) -> Result<Lines> {
        self.command(c).await.map(|(lines, _)| lines)
    }
    // MOVE evidence can be in the tagged completion as well as in an untagged OK.
    async fn command(&mut self, c: &str) -> Result<(Lines, String)> {
        self.n += 1;
        let tag = format!("a{}", self.n);
        self.l.write("IMAP", false, format!("{tag} {c}\r\n").as_bytes()).await?;
        let mut out = vec![];
        loop {
            let line = self.l.read("IMAP", false).await?;
            if let Some(rest) = line.strip_prefix(&format!("{tag} ")) {
                if rest.split_whitespace().next().is_some_and(|s| s.eq_ignore_ascii_case("OK")) {
                    return Ok((out, rest.to_string()));
                }
                return Err(Error::new(Code::InvalidInput, format!("The mail server refused: {rest}")));
            }
            // A literal: {n}
            let lit = line
                .strip_suffix('}')
                .and_then(|s| s.rsplit_once('{'))
                .and_then(|(_, n)| n.parse::<usize>().ok());
            match lit {
                Some(n) => {
                    use tokio::io::AsyncReadExt;
                    if c.contains("HEADER.FIELDS (MESSAGE-ID)") && n > 8192 {
                        return Err(email::no_match());
                    }
                    let mut buf = vec![0; n];
                    tokio::time::timeout(std::time::Duration::from_secs(60), self.l.s.read_exact(&mut buf))
                        .await
                        .map_err(|_| net("IMAP", false, "timed out"))?
                        .map_err(|e| net("IMAP", false, e))?;
                    out.push((line, Some(buf)));
                }
                None => out.push((line, None)),
            }
        }
    }
    async fn logout(mut self) {
        let _ = self.cmd("LOGOUT").await;
    }
}

struct Cfg {
    address: String,
    user: String,
    pass: String,
    imap: (String, u16),
    smtp: (String, u16),
    plain: bool,
}

fn cfg(c: &Conn) -> Result<Cfg> {
    let need =
        |k: &str| c.config_str(k).ok_or_else(|| Error::invalid(format!("Fill in {}.", k.replace('_', " "))));
    let port = |k: &str, default: u16| -> Result<u16> {
        let Some(value) = c.row.config.get(k) else { return Ok(default) };
        value
            .as_u64()
            .and_then(|n| u16::try_from(n).ok())
            .or_else(|| value.as_str()?.parse().ok())
            .filter(|p| *p > 0)
            .ok_or_else(|| Error::invalid("Use a mail server port from 1 to 65535."))
    };
    let address = need("address")?;
    email::mailbox(&address)?;
    let plain = c.row.config.get("plain").and_then(Value::as_bool).unwrap_or(false);
    let host = |field| -> Result<String> {
        let host = need(field)?;
        if plain && !local(&host) {
            return Err(Error::invalid("Plain connections are only allowed to this computer."));
        }
        rustls::pki_types::ServerName::try_from(host.as_str())
            .map_err(|_| Error::invalid("That server name is not valid."))?;
        Ok(host)
    };
    let cfg = Cfg {
        user: c.config_str("username").unwrap_or(address.clone()),
        address,
        pass: c.secret("password")?.expose().to_string(),
        imap: (host("imap_host")?, port("imap_port", 993)?),
        smtp: (host("smtp_host")?, port("smtp_port", 465)?),
        plain,
    };
    // UIDs and external message references belong to one IMAP login. The
    // password and SMTP service can rotate without changing that identity.
    let cursor = c.ctx.read(|db| crate::connection::cursor(db, &c.row.id))?;
    if cursor.as_ref().and_then(|v| v.get("imap_account")).is_some_and(|saved| saved != &cfg.incoming()) {
        return Err(Error::new(
            Code::AuthRequired,
            "This IMAP login changed. Restore the original server and user name or connect a separate mailbox.",
        ));
    }
    Ok(cfg)
}

impl Cfg {
    fn incoming(&self) -> String {
        crate::content_hash(&json!([
            self.address.to_lowercase(),
            self.user,
            self.imap.0.to_ascii_lowercase(),
            self.imap.1,
            self.plain
        ]))
    }
}

/// A LIST response ends in an atom, an IMAP quoted string or a literal.
/// Do not guess a partial name if the response is malformed or extended.
fn mailbox_name(after_flags: &str, literal: Option<Vec<u8>>) -> Option<String> {
    let (_, name) = after_flags.trim().split_once(' ')?;
    let name = name.trim();
    if let Some(bytes) = literal {
        return String::from_utf8(bytes).ok();
    }
    if let Some(quoted) = name.strip_prefix('"') {
        let mut chars = quoted.strip_suffix('"')?.chars();
        let mut decoded = String::new();
        while let Some(ch) = chars.next() {
            decoded.push(match ch {
                '\\' => chars.next().filter(|c| matches!(c, '"' | '\\'))?,
                '"' => return None,
                _ => ch,
            });
        }
        Some(decoded)
    } else {
        (!name.chars().any(char::is_whitespace)).then(|| name.into())
    }
}

/// Prefer the service's own \Sent role, including localised folder names.
/// With no recognised folder or more than one candidate, ask the owner.
async fn sent_folder(m: &mut Imap, configured: Option<String>) -> Result<String> {
    if let Some(f) = configured {
        return Ok(f);
    }
    let list = m.cmd("LIST \"\" \"*\"").await?;
    let mut special = vec![];
    let mut conventional = vec![];
    for (line, literal) in list {
        if !line.to_ascii_uppercase().starts_with("* LIST (") {
            continue;
        }
        let Some((flags, rest)) = line.split_once(')') else { return Err(email::no_match()) };
        let has = |flag: &str| flags[8..].split_whitespace().any(|f| f.eq_ignore_ascii_case(flag));
        if has("\\NoSelect") {
            continue;
        }
        let name = mailbox_name(rest, literal);
        if has("\\Sent") {
            let folder = name.ok_or_else(email::no_match)?;
            special.push(folder);
        } else if let Some(folder) = name
            && !["\\Inbox", "\\Drafts", "\\Junk", "\\Trash", "\\Archive", "\\All"].iter().any(|f| has(f))
            && matches!(folder.to_ascii_lowercase().as_str(), "sent" | "sent mail" | "sent items")
        {
            conventional.push(folder);
        }
    }
    let mut candidates = if special.is_empty() { conventional } else { special };
    if candidates.len() != 1 {
        return Err(email::no_match());
    }
    candidates.pop().ok_or_else(email::no_match)
}

type Lines = Vec<(String, Option<Vec<u8>>)>;
fn one_uid(rows: Lines) -> Option<u32> {
    let mut uid = None;
    for (line, _) in rows {
        let upper = line.to_ascii_uppercase();
        if upper.starts_with("* ESEARCH") {
            return None;
        }
        if let Some(row) = upper.strip_prefix("* SEARCH") {
            let mut fields = row.strip_prefix(' ')?.split_ascii_whitespace();
            let n = fields.next()?.parse::<u32>().ok()?;
            if n == 0 || uid.is_some() || fields.next().is_some() {
                return None;
            }
            uid = Some(n);
        }
    }
    uid
}

// Read full attributes, never a substring of a flag or another ID.
fn seen_flag(attrs: &str, expected: u32) -> Option<bool> {
    let mut rest = attrs.trim();
    let (mut uid, mut seen) = (false, None);
    while !rest.is_empty() {
        if let Some(value) = rest.strip_prefix("UID ") {
            let (n, tail) = value.split_once(' ').unwrap_or((value, ""));
            if uid || n.parse::<u32>().ok() != Some(expected) {
                return None;
            }
            uid = true;
            rest = tail.trim_start();
        } else {
            let value = rest.strip_prefix("FLAGS (")?;
            let (list, tail) = value.split_once(')')?;
            if seen.is_some()
                || (!tail.is_empty() && !tail.starts_with(' '))
                || list.split_ascii_whitespace().any(|f| matches!(f, "\\DRAFT" | "\\DELETED"))
            {
                return None;
            }
            seen = Some(list.split_ascii_whitespace().any(|flag| flag == "\\SEEN"));
            rest = tail.trim_start();
        }
    }
    seen.filter(|_| uid)
}

// A UID may occur before or after the literal. Require it on that very
// FETCH reply. HEADER search by itself is only a substring match.
fn exact_header(rows: &Lines, uid: u32, rfc: &str) -> bool {
    exact_seen(rows, uid, rfc).is_some()
}

fn exact_seen(rows: &Lines, uid: u32, rfc: &str) -> Option<bool> {
    let mut matched = None;
    for (index, (start, bytes)) in rows.iter().enumerate() {
        let Some(bytes) = bytes else {
            continue;
        };
        let Some((end, None)) = rows.get(index + 1) else {
            return None;
        };
        let (prefix, _) = start.rsplit_once('{')?;
        let prefix = prefix.to_ascii_uppercase();
        let (num, before) = prefix.strip_prefix("* ").and_then(|s| s.split_once(" FETCH ("))?;
        let before = before.trim_end().strip_suffix("BODY[HEADER.FIELDS (MESSAGE-ID)]")?;
        let after = end.strip_suffix(')')?;
        if matched.is_some() || num.parse::<u32>().ok().is_none_or(|n| n == 0) {
            return None;
        }
        let seen = seen_flag(&format!("{before} {after}").to_ascii_uppercase(), uid)?;
        let header = std::str::from_utf8(bytes).ok()?;
        let (name, value) = header.trim_end_matches(['\n', '\r']).split_once(':')?;
        if !name.eq_ignore_ascii_case("Message-ID") || value.trim() != rfc {
            return None;
        }
        matched = Some(seen);
    }
    matched
}

pub(crate) async fn find_sent(c: &Conn, rfc: &str, verify: impl Fn() -> Result<()>) -> Result<Value> {
    let k = cfg(c)?;
    if !c.row.account.as_ref().is_some_and(|a| {
        a.id.eq_ignore_ascii_case(&k.address)
            && a.email.as_deref().is_some_and(|s| s.eq_ignore_ascii_case(&k.address))
    }) {
        return Err(Error::conflict("Check the original email account."));
    }
    let mut m = Imap::connect(&k.imap.0, k.imap.1, k.plain, &k.user, &k.pass).await?;
    verify()?;
    let folder = sent_folder(&mut m, c.config_str("sent_folder")).await?;
    if folder.trim().is_empty()
        || folder.chars().any(char::is_control)
        || folder.eq_ignore_ascii_case("INBOX")
    {
        return Err(email::no_match());
    }
    verify()?;
    m.cmd(&format!("EXAMINE {}", quote(&folder))).await?;
    verify()?;
    let rows = m.cmd(&format!("UID SEARCH HEADER Message-ID {}", quote(rfc))).await?;
    let uid = one_uid(rows).ok_or_else(email::no_match)?;
    verify()?;
    let rows = m.cmd(&format!("UID FETCH {uid} (UID FLAGS BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)])")).await?;
    m.logout().await;
    if !exact_header(&rows, uid, rfc) {
        return Err(email::no_match());
    }
    Ok(json!({"id":rfc,"thread":rfc}))
}

#[async_trait::async_trait]
impl Connector for Mail {
    fn manifest(&self) -> &Manifest {
        &self.0
    }
    async fn identify(&self, c: &Conn) -> Result<Identity> {
        let k = cfg(c)?;
        let m = Imap::connect(&k.imap.0, k.imap.1, k.plain, &k.user, &k.pass).await?;
        m.logout().await;
        // First connection only checks incoming mail. An explicit check on an
        // existing account also verifies SMTP without submitting an envelope.
        if crate::connection::works(&c.row) && matches!(c.ctx.actor, chausar_kernel::Actor::Owner) {
            organize::current_account(c)?;
            smtp::check(&k).await?;
            organize::current_account(c)?;
        }
        Ok(Identity {
            id: k.address.to_lowercase(),
            name: k.address.clone(),
            email: Some(k.address),
            handle: None,
        })
    }
    async fn call(&self, c: &Conn, verb: &str, input: Value) -> Result<Value> {
        if verb == "location" {
            return references::locate(c, parse(input)?);
        }
        let k = cfg(c)?;
        match verb {
            "folders" => folders::destinations(c, k).await,
            "mark_read" => mark::run(c, k, parse(input)?).await,
            "move" => move_inbox::run(c, k, parse(input)?).await,
            "send" => {
                let mut s: email::Send = parse(input)?;
                // Always carry our own Message-ID: it is how an unclear send is found later.
                let mid = s
                    .message_id
                    .clone()
                    .unwrap_or_else(|| format!("<{}@chausar.local>", chausar_kernel::new_id("m")));
                s.message_id = Some(mid.clone());
                let (raw, rcpts) = email::smtp(&k.address, &s)?;
                smtp_send(&k.smtp.0, k.smtp.1, k.plain, &k.user, &k.pass, &k.address, &rcpts, &raw).await?;
                let first_ref = s.reference_list().into_iter().next();
                let thread = s.thread.filter(|t| !t.starts_with("new:")).or(first_ref).unwrap_or(mid.clone());
                Ok(json!({ "id": mid, "thread": thread }))
            }
            "find_sent" => {
                let f: FindSent = parse(input)?;
                find_sent(c, &email::search_id(&f.message_id)?, || Ok(())).await
            }
            v => Err(unknown_verb(&self.0.name, v)),
        }
    }
    /// New messages in INBOX by UID; the first run only records where to start.
    async fn poll(&self, c: &Conn, cursor: Option<Value>) -> Result<Option<Batch>> {
        let k = cfg(c)?;
        let mut m = Imap::connect(&k.imap.0, k.imap.1, k.plain, &k.user, &k.pass).await?;
        let (sel, completion) = inbound::control(&mut m, "EXAMINE INBOX").await?;
        let validity = u64::from(folders::examined(&sel, &completion, "UIDVALIDITY")?);
        let next_uid = u64::from(folders::examined(&sel, &completion, "UIDNEXT")?);
        let checkpoint = |last| json!({ "validity":validity, "last":last, "imap_account":k.incoming() });
        let last = cursor
            .as_ref()
            .filter(|c| c["validity"].as_u64() == Some(validity))
            .and_then(|c| c["last"].as_u64());
        let Some(last) = last else {
            m.logout().await;
            return Ok(Some(Batch { items: vec![], cursor: Some(checkpoint(next_uid - 1)), more: false }));
        };
        if last >= next_uid {
            return Err(net("IMAP", false, "UIDNEXT moved backwards"));
        }
        let mut items = vec![];
        let mut high = last;
        if next_uid > last + 1 {
            let upto = (last + 50).min(next_uid - 1);
            items = inbound::read(&mut m, validity, last + 1, upto, &k.address).await?;
            for msg in &mut items {
                // These UIDs were fetched from EXAMINE INBOX above.
                msg.meta["folder_ids"] = json!(["INBOX"]);
            }
            high = upto;
        }
        m.logout().await;
        Ok(Some(Batch { more: high + 1 < next_uid, items, cursor: Some(checkpoint(high)) }))
    }
}
