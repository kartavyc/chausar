//! Any mailbox over IMAP (reading) and SMTP (sending), with a small client of our own so that a
//! send knows exactly whether it got past the point of no return (the end of DATA).
//! TLS by default (implicit on 993 and 465, STARTTLS on every other port); plain text only to this computer.

use super::email::{self, FindSent};
use super::*;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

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
    let tcp = tokio::time::timeout(
        std::time::Duration::from_secs(20),
        tokio::net::TcpStream::connect((host, port)),
    )
    .await
    .map_err(|_| net(what, false, "timed out"))?
    .map_err(|e| net(what, false, e))?;
    if plain {
        if !local(host) {
            return Err(Error::invalid("Plain connections are only allowed to this computer."));
        }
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

// ---------- SMTP ----------

async fn smtp_reply(l: &mut Line, sent: bool) -> Result<(u16, String)> {
    let mut text = String::new();
    loop {
        let line = l.read("SMTP", sent).await?;
        let code: u16 =
            line.get(..3).and_then(|c| c.parse().ok()).ok_or_else(|| net("SMTP", sent, "bad reply"))?;
        text.push_str(line.get(4..).unwrap_or_default());
        text.push('\n');
        if line.as_bytes().get(3) != Some(&b'-') {
            return Ok((code, text));
        }
    }
}

async fn smtp_cmd(l: &mut Line, cmd: &str, want: u16, sent: bool) -> Result<String> {
    l.write("SMTP", sent, format!("{cmd}\r\n").as_bytes()).await?;
    let (code, text) = smtp_reply(l, sent).await?;
    if code / 100 != want / 100 {
        let msg = text.lines().next().unwrap_or_default().to_string();
        return Err(match code {
            535 | 534 | 530 => {
                Error::new(Code::AuthRequired, "The mail server refused the user name or password.")
                    .recovery("Check the app password, then repair the connection.")
                    .data(json!({ "connector": "mail" }))
            }
            421 | 450 | 451 | 452 => Error::new(Code::Unavailable, format!("The mail server is busy: {msg}"))
                .data(json!({ "sent": false })),
            _ => Error::new(Code::InvalidInput, format!("The mail server refused: {msg}")),
        });
    }
    Ok(text)
}

/// Send a raw message. Errors before the final "." are "not sent"; after it, "unknown".
#[allow(clippy::too_many_arguments)]
pub async fn smtp_send(
    host: &str,
    port: u16,
    plain: bool,
    user: &str,
    pass: &str,
    from: &str,
    to: &[String],
    raw: &[u8],
) -> Result<()> {
    let mut io = open(host, port, "SMTP", plain).await?;
    let mut l = Line { s: BufReader::new(io) };
    smtp_reply(&mut l, false).await?;
    let mut ext = smtp_cmd(&mut l, "EHLO chausar.local", 250, false).await?;
    if !plain && !wrapped(port) {
        if !ext.to_uppercase().contains("STARTTLS") {
            return Err(Error::invalid(
                "The mail server does not offer encryption on that port. Try port 465.",
            ));
        }
        smtp_cmd(&mut l, "STARTTLS", 220, false).await?;
        io = tls(host, l.s.into_inner()).await?;
        l = Line { s: BufReader::new(io) };
        ext = smtp_cmd(&mut l, "EHLO chausar.local", 250, false).await?;
    }
    if !pass.is_empty() {
        use base64::Engine;
        let _ = ext;
        let token = base64::engine::general_purpose::STANDARD.encode(format!("\0{user}\0{pass}"));
        smtp_cmd(&mut l, &format!("AUTH PLAIN {token}"), 235, false).await?;
    }
    smtp_cmd(&mut l, &format!("MAIL FROM:<{from}>"), 250, false).await?;
    for r in to {
        smtp_cmd(&mut l, &format!("RCPT TO:<{r}>"), 250, false).await?;
    }
    smtp_cmd(&mut l, "DATA", 354, false).await?;
    // Dot-stuff and normalise line endings.
    let text = String::from_utf8_lossy(raw).replace("\r\n", "\n");
    let mut body = String::with_capacity(text.len() + 64);
    for line in text.split('\n') {
        if line.starts_with('.') {
            body.push('.');
        }
        body.push_str(line);
        body.push_str("\r\n");
    }
    l.write("SMTP", false, body.as_bytes()).await?;
    // From here the server may have accepted it.
    smtp_cmd(&mut l, ".", 250, true).await?;
    let _ = smtp_cmd(&mut l, "QUIT", 221, true).await;
    Ok(())
}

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
        let io = open(host, port, "IMAP", plain).await?;
        let mut me = Imap { l: Line { s: BufReader::new(io) }, n: 0 };
        me.l.read("IMAP", false).await?;
        if !plain && !wrapped(port) {
            me = me.encrypted(host).await?;
        }
        me.cmd(&format!("LOGIN {} {}", quote(user), quote(pass))).await.map_err(|e| {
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
        let offered = self.cmd("CAPABILITY").await.is_ok_and(|lines| {
            lines.iter().any(|(l, _)| l.to_uppercase().split_whitespace().any(|w| w == "STARTTLS"))
        });
        if !offered || self.cmd("STARTTLS").await.is_err() {
            return Err(Error::invalid(
                "The mail server does not offer encryption on that port, so the password was not sent.",
            )
            .recovery("Use port 993 for reading mail."));
        }
        let io = tls(host, self.l.s.into_inner()).await?;
        Ok(Imap { l: Line { s: BufReader::new(io) }, n: self.n })
    }
    /// Run a command; return untagged lines, with literal bodies appended.
    async fn cmd(&mut self, c: &str) -> Result<Vec<(String, Option<Vec<u8>>)>> {
        self.n += 1;
        let tag = format!("a{}", self.n);
        self.l.write("IMAP", false, format!("{tag} {c}\r\n").as_bytes()).await?;
        let mut out = vec![];
        loop {
            let line = self.l.read("IMAP", false).await?;
            if let Some(rest) = line.strip_prefix(&format!("{tag} ")) {
                if rest.starts_with("OK") {
                    return Ok(out);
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
                    let mut buf = vec![0; n];
                    self.l.s.read_exact(&mut buf).await.map_err(|e| net("IMAP", false, e))?;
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
    let port = |k: &str, d: u16| {
        c.row
            .config
            .get(k)
            .and_then(|v| v.as_u64().map(|n| n as u16).or_else(|| v.as_str()?.parse().ok()))
            .unwrap_or(d)
    };
    let address = need("address")?;
    Ok(Cfg {
        user: c.config_str("username").unwrap_or(address.clone()),
        address,
        pass: c.secret("password")?.expose().to_string(),
        imap: (need("imap_host")?, port("imap_port", 993)),
        smtp: (need("smtp_host")?, port("smtp_port", 465)),
        plain: c.row.config.get("plain").and_then(Value::as_bool).unwrap_or(false),
    })
}

/// The mailbox name at the end of a LIST line: quoted (it may hold spaces) or a bare atom.
fn mailbox_name(line: &str) -> String {
    let l = line.trim_end();
    match l.strip_suffix('"').and_then(|x| x.rsplit_once('"')) {
        Some((_, name)) => name.replace("\\\"", "\"").replace("\\\\", "\\"),
        None => l.rsplit(' ').next().unwrap_or_default().to_string(),
    }
}

async fn sent_folder(m: &mut Imap, configured: Option<String>) -> Result<String> {
    if let Some(f) = configured {
        return Ok(f);
    }
    let list = m.cmd("LIST \"\" \"*\"").await?;
    let special = list.iter().find(|(l, _)| l.contains("\\Sent")).map(|(l, _)| mailbox_name(l));
    Ok(special.unwrap_or_else(|| "Sent".into()))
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
        Ok(Identity {
            id: k.address.to_lowercase(),
            name: k.address.clone(),
            email: Some(k.address),
            handle: None,
        })
    }
    async fn call(&self, c: &Conn, verb: &str, input: Value) -> Result<Value> {
        let k = cfg(c)?;
        match verb {
            "send" => {
                let mut s: email::Send = parse(input)?;
                // Always carry our own Message-ID: it is how an unclear send is found later.
                let mid = s
                    .message_id
                    .clone()
                    .unwrap_or_else(|| format!("<{}@chausar.local>", chausar_kernel::new_id("m")));
                s.message_id = Some(mid.clone());
                let raw = email::build(&k.address, None, &s)?;
                let rcpts: Vec<String> =
                    s.to.split([',', ';'])
                        .chain(s.cc.as_deref().unwrap_or_default().split([',', ';']))
                        .map(str::trim)
                        .filter(|a| !a.is_empty())
                        .map(str::to_string)
                        .collect();
                smtp_send(&k.smtp.0, k.smtp.1, k.plain, &k.user, &k.pass, &k.address, &rcpts, &raw).await?;
                let first_ref = s.reference_list().into_iter().next();
                let thread = s.thread.filter(|t| !t.starts_with("new:")).or(first_ref).unwrap_or(mid.clone());
                Ok(json!({ "id": mid, "thread": thread }))
            }
            "find_sent" => {
                let f: FindSent = parse(input)?;
                let mut m = Imap::connect(&k.imap.0, k.imap.1, k.plain, &k.user, &k.pass).await?;
                let folder = sent_folder(&mut m, c.config_str("sent_folder")).await?;
                m.cmd(&format!("EXAMINE {}", quote(&folder))).await?;
                let r = m
                    .cmd(&format!("UID SEARCH HEADER Message-ID {}", quote(&email::bare_id(&f.message_id))))
                    .await?;
                m.logout().await;
                let uid = r.iter().find_map(|(l, _)| {
                    l.strip_prefix("* SEARCH").and_then(|s| s.split_whitespace().next().map(str::to_string))
                });
                Ok(json!({ "id": uid.map(|_| format!("<{}>", email::bare_id(&f.message_id))) }))
            }
            v => Err(unknown_verb(&self.0.name, v)),
        }
    }
    /// New messages in INBOX by UID; the first run only records where to start.
    async fn poll(&self, c: &Conn, cursor: Option<Value>) -> Result<Option<Batch>> {
        let k = cfg(c)?;
        let mut m = Imap::connect(&k.imap.0, k.imap.1, k.plain, &k.user, &k.pass).await?;
        let sel = m.cmd("EXAMINE INBOX").await?;
        let num = |key: &str| {
            sel.iter().find_map(|(l, _)| {
                l.split_once(&format!("[{key} ")).and_then(|(_, r)| r.split(']').next()?.parse::<u64>().ok())
            })
        };
        let validity = num("UIDVALIDITY").unwrap_or(0);
        let next_uid = num("UIDNEXT").unwrap_or(1);
        let last = cursor
            .as_ref()
            .filter(|c| c["validity"].as_u64() == Some(validity))
            .and_then(|c| c["last"].as_u64());
        let Some(last) = last else {
            m.logout().await;
            return Ok(Some(Batch {
                items: vec![],
                cursor: Some(json!({ "validity": validity, "last": next_uid.saturating_sub(1) })),
                more: false,
            }));
        };
        let mut items = vec![];
        let mut high = last;
        if next_uid > last + 1 {
            let upto = (last + 50).min(next_uid - 1);
            let r = m.cmd(&format!("UID FETCH {}:{} (UID BODY.PEEK[])", last + 1, upto)).await?;
            for (line, body) in r {
                let uid =
                    line.split("UID ").nth(1).and_then(|s| s.split([' ', ')']).next()?.parse::<u64>().ok());
                if let (Some(uid), Some(body)) = (uid, body) {
                    if uid <= last {
                        continue;
                    }
                    high = high.max(uid);
                    if let Some(msg) = email::read(&body, format!("{validity}:{uid}"), None, &k.address) {
                        items.push(msg);
                    }
                }
            }
            high = high.max(upto);
        }
        m.logout().await;
        Ok(Some(Batch {
            more: high + 1 < next_uid,
            items,
            cursor: Some(json!({ "validity": validity, "last": high })),
        }))
    }
}
