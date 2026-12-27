//! Building and reading RFC 5322 messages, shared by Gmail, Outlook and IMAP/SMTP.

use super::*;
use crate::connector::Attachment;

#[derive(Deserialize, JsonSchema, Clone)]
pub struct OutFile {
    pub name: String,
    pub mime: String,
    /// File contents, base64.
    pub base64: String,
}

/// What every mail connector's `send` accepts.
#[derive(Deserialize, JsonSchema, Clone)]
pub struct Send {
    /// One address, or several separated by commas.
    pub to: String,
    #[serde(default)]
    pub subject: Option<String>,
    pub text: String,
    #[serde(default)]
    pub cc: Option<String>,
    /// Blind copies, separated by commas. These addresses must not also appear in To or Cc.
    #[serde(default)]
    pub bcc: Option<String>,
    /// The provider's thread id when replying.
    #[serde(default)]
    pub thread: Option<String>,
    /// Our own Message-ID, so an unclear send can be found in Sent instead of repeated.
    #[serde(default)]
    pub message_id: Option<String>,
    #[serde(default)]
    pub in_reply_to: Option<String>,
    /// Earlier Message-IDs in the conversation: a list, or one string separated by spaces.
    #[serde(default)]
    pub references: Option<Value>,
    #[serde(default)]
    pub attachments: Vec<OutFile>,
    #[serde(default)]
    pub key: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
pub struct FindSent {
    /// The Message-ID set when sending, with or without angle brackets.
    pub message_id: String,
}

// The search is a locator. Only a single, exact header proves a match.
pub(super) fn search_id(input: &str) -> Result<String> {
    let raw = input.trim();
    let id = raw.strip_prefix('<').and_then(|s| s.strip_suffix('>')).unwrap_or(raw);
    if id.len() > 998
        || !id.split_once('@').is_some_and(|(a, b)| !a.is_empty() && !b.is_empty() && !b.contains('@'))
        || !id.bytes().all(|b| b.is_ascii_graphic() && !matches!(b, b'<' | b'>' | b'"' | b'\\'))
    {
        return Err(Error::invalid("Check the original Message-ID."));
    }
    Ok(format!("<{id}>"))
}

pub(crate) fn one_header(list: &Value, expected: &str) -> bool {
    let Some(list) = list.as_array() else { return false };
    let mut headers =
        list.iter().filter(|h| h["name"].as_str().is_some_and(|s| s.eq_ignore_ascii_case("Message-ID")));
    headers.next().and_then(|h| h["value"].as_str()).map(str::trim) == Some(expected)
        && headers.next().is_none()
}

pub(super) fn no_match() -> Error {
    Error::new(Code::Uncertain, "No exact match yet. Wait and check Sent again. Nothing was resent.")
}

impl Send {
    pub fn reference_list(&self) -> Vec<String> {
        match &self.references {
            Some(Value::String(s)) => s.split_whitespace().map(str::to_string).collect(),
            Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(str::to_string).collect(),
            _ => vec![],
        }
    }
}

pub(crate) fn direct(connector: &str, verb: &str) -> bool {
    verb == "send" && matches!(connector, "gmail" | "outlook" | "mail")
}

/// A connection label can stay the same when the actual mailbox changes.
pub(crate) fn binding(row: &crate::connection::Connection) -> String {
    let config = &row.config;
    crate::content_hash(&json!([
        row.id,
        row.connector,
        row.account,
        row.belongs_to,
        row.method,
        config["base_url"],
        config["address"],
        config["username"],
        config["smtp_host"],
        config["smtp_port"],
        config["imap_host"],
        config["imap_port"],
        config["plain"]
    ]))
}

pub(crate) fn sender(row: &crate::connection::Connection) -> Result<()> {
    let changed = || Error::conflict("Check the original email account.");
    let who = row.account.as_ref().ok_or_else(changed)?;
    let from = who.email.as_deref().ok_or_else(changed)?;
    if who.id.trim().is_empty()
        || mailbox(from).is_err()
        || (row.connector == "mail"
            && (!who.id.eq_ignore_ascii_case(from)
                || !row.config["address"].as_str().is_some_and(|a| a.eq_ignore_ascii_case(from))))
    {
        return Err(changed());
    }
    Ok(())
}

pub(crate) fn content(row: &crate::connection::Connection, input: &Value) -> String {
    crate::content_hash(&json!([binding(row), input]))
}

/// A policy address must be exactly one mailbox, including when it came from an
/// existing conversation. Do not let a provider reinterpret names, groups or URLs.
pub(crate) fn mailbox(value: &str) -> Result<()> {
    if !chausar_kernel::address::Address::parse(value, Some("email"))
        .is_ok_and(|a| a.text().eq_ignore_ascii_case(value))
    {
        return Err(Error::invalid("Use a single email address without a display name."));
    }
    Ok(())
}

struct Recipients {
    to: Vec<String>,
    cc: Vec<String>,
    bcc: Vec<String>,
}

impl Send {
    fn recipients(&self) -> Result<Recipients> {
        self.check_headers()?;
        let addresses = |s: &str| -> Result<Vec<String>> {
            if s.chars().any(char::is_control) {
                return Err(Error::invalid("Keep email addresses on one line."));
            }
            let list = crate::tools::split_addresses(s);
            if !s.trim().is_empty() && s.split([',', ';']).any(|part| part.trim().is_empty()) {
                return Err(Error::invalid("Fill in each email address between separators."));
            }
            for a in &list {
                mailbox(a)?;
            }
            Ok(list)
        };
        let to = addresses(&self.to)?;
        if to.is_empty() {
            return Err(Error::invalid("Give at least one address to send to."));
        }
        let cc = addresses(self.cc.as_deref().unwrap_or_default())?;
        let bcc = addresses(self.bcc.as_deref().unwrap_or_default())?;
        let mut seen = std::collections::HashSet::new();
        if to.iter().chain(&cc).chain(&bcc).any(|a| !seen.insert(a.to_lowercase())) {
            return Err(Error::invalid("List each email address only once across To, Cc and Bcc."));
        }
        Ok(Recipients { to, cc, bcc })
    }

    pub(crate) fn check(&self) -> Result<()> {
        self.recipients().map(|_| ())
    }

    fn check_headers(&self) -> Result<()> {
        let bad = |s: &str| s.contains(['\r', '\n', '\0']);
        if self.subject.iter().chain(&self.message_id).chain(&self.in_reply_to).any(|s| bad(s))
            || self.reference_list().iter().any(|s| bad(s))
            || self.attachments.iter().any(|a| bad(&a.mime) || bad(&a.name))
        {
            return Err(Error::invalid("Keep each email header and attachment name on one line."));
        }
        Ok(())
    }
}

pub fn bare_id(id: &str) -> String {
    id.trim().trim_start_matches('<').trim_end_matches('>').to_string()
}

/// Gmail and Graph take one provider submission. Their delivery service
/// reads Bcc from this header and removes it from recipient copies.
pub fn build(from: &str, from_name: Option<&str>, s: &Send) -> Result<Vec<u8>> {
    let recipients = s.recipients()?;
    mime(from, from_name, s, &recipients, true)
}

/// SMTP has a separate envelope. Never include a blind address in DATA.
pub(super) fn smtp(from: &str, s: &Send) -> Result<(Vec<u8>, Vec<String>)> {
    let r = s.recipients()?;
    let raw = mime(from, None, s, &r, false)?;
    Ok((raw, r.to.into_iter().chain(r.cc).chain(r.bcc).collect()))
}

fn mime(from: &str, from_name: Option<&str>, s: &Send, r: &Recipients, provider: bool) -> Result<Vec<u8>> {
    use base64::Engine;
    use mail_builder::MessageBuilder;
    use mail_builder::headers::address::Address;
    mailbox(from)?;
    let mut m = MessageBuilder::new()
        .from(Address::new_address(from_name.map(str::to_string), from.to_string()))
        .to(r.to.clone())
        .subject(s.subject.clone().unwrap_or_default())
        .text_body(s.text.clone());
    if !r.cc.is_empty() {
        m = m.cc(r.cc.clone());
    }
    if provider && !r.bcc.is_empty() {
        m = m.bcc(r.bcc.clone());
    }
    if let Some(id) = &s.message_id {
        m = m.message_id(bare_id(id));
    }
    if let Some(r) = &s.in_reply_to {
        m = m.in_reply_to(bare_id(r));
    }
    let refs = s.reference_list();
    if !refs.is_empty() {
        m = m.references(refs.iter().map(|r| bare_id(r)).collect::<Vec<_>>());
    }
    for f in &s.attachments {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(&f.base64)
            .map_err(|_| Error::invalid(format!("The attachment {} is not valid base64.", f.name)))?;
        m = m.attachment(f.mime.clone(), f.name.clone(), bytes);
    }
    m.write_to_vec().map_err(|e| Error::internal("Could not build the email.").detail(e))
}

/// Read a raw message into what the inbox files, with the headers reply matching needs.
pub fn read(raw: &[u8], external_id: String, thread: Option<String>, ours: &str) -> Option<Inbound> {
    read_message(raw, external_id, thread, ours, ReplySource::None)
}

pub(super) enum ReplySource {
    None,
    GmailInbox,
    ImapInbox(i64),
    OutlookInbox(i64),
}

// Check every occurrence. A benign first header must not mask a second one.
fn automatic(m: &mail_parser::Message<'_>) -> bool {
    m.headers().iter().any(|h| {
        let value = || String::from_utf8_lossy(h.raw_value()).trim().to_ascii_lowercase();
        match h.raw_name().to_ascii_lowercase().as_str() {
            "auto-submitted" => value() != "no",
            "precedence" => matches!(
                value().split([';', ' ', '\t']).next(),
                Some("bulk" | "junk" | "list" | "auto_reply" | "auto-reply" | "autoreply")
            ),
            "x-autoreply"
            | "x-auto-reply"
            | "x-autorespond"
            | "x-autoresponder"
            | "x-autogenerated"
            | "x-loop"
            | "list-id"
            | "x-failed-recipients" => true,
            "x-auto-response-suppress" => {
                value().split(',').any(|s| matches!(s.trim(), "all" | "oof" | "autoreply"))
            }
            "return-path" => value() == "<>",
            "content-type" => matches!(
                value().split(';').next().unwrap_or_default().trim(),
                "multipart/report" | "message/delivery-status" | "message/disposition-notification"
            ),
            _ => false,
        }
    })
}

pub(super) fn read_message(
    raw: &[u8],
    external_id: String,
    thread: Option<String>,
    ours: &str,
    reply: ReplySource,
) -> Option<Inbound> {
    let m = mail_parser::MessageParser::default().parse(raw)?;
    let from = m.from().and_then(|a| a.first());
    let from_addr = from.and_then(|a| a.address()).unwrap_or_default().to_lowercase();
    let hs = m.headers();
    let header = |name: &str| hs.value(name).and_then(|v| v.as_text().map(|t| t.trim().to_string()));
    let message_id = m.message_id().map(|s| format!("<{s}>"));
    let refs: Vec<String> =
        m.references().map(|l| l.iter().map(|t| format!("<{t}>")).collect()).unwrap_or_default();
    let in_reply_to = m.in_reply_to().and_then(|l| l.first().map(|t| format!("<{t}>")));
    let text = m
        .body_text(0)
        .map(|t| t.to_string())
        .or_else(|| m.body_html(0).map(|h| super::web::readable(&h).1))
        .unwrap_or_default();
    let attachments = m
        .attachments()
        .map(|a| Attachment {
            name: a.attachment_name().unwrap_or("attachment").to_string(),
            mime: a
                .content_type()
                .map(|c| format!("{}/{}", c.ctype(), c.subtype().unwrap_or("octet-stream")))
                .unwrap_or_else(|| "application/octet-stream".into()),
            size: a.raw_body().len() as u64,
            reference: None,
        })
        .collect();
    let automatic = automatic(&m);
    let mut item = Inbound {
        external_id,
        thread: thread.or_else(|| refs.first().cloned()).or_else(|| message_id.clone()).unwrap_or_default(),
        subject: m.subject().map(str::to_string),
        from: from_addr.clone(),
        from_name: from.and_then(|a| a.name()).map(str::to_string),
        text,
        sent_at: m.date().map(|d| d.to_timestamp() * 1000).unwrap_or(0),
        attachments,
        ours: !ours.is_empty() && from_addr == ours.to_lowercase(),
        meta: json!({
            "message_id": message_id,
            "in_reply_to": in_reply_to,
            "references": refs,
            "automatic": automatic,
            "auto_submitted": header("Auto-Submitted"),
            "precedence": header("Precedence"),
            "x_autoreply": header("X-Autoreply").or(header("X-Autorespond")),
            "list_unsubscribe": header("List-Unsubscribe"),
        }),
        ..Default::default()
    };
    let direct = match reply {
        ReplySource::GmailInbox if super::email_reply::gmail(&m, &from_addr, ours) => {
            item.meta["gmail_direct"] = json!(true);
            true
        }
        ReplySource::ImapInbox(at) if !automatic && super::email_reply::imap(&m, &from_addr, ours) => {
            item.meta["imap_received_at"] = json!(at);
            true
        }
        ReplySource::OutlookInbox(at) if !automatic && super::email_reply::imap(&m, &from_addr, ours) => {
            item.meta["outlook_received_at"] = json!(at);
            true
        }
        _ => false,
    };
    if direct {
        item.meta["written_at"] = json!(item.sent_at);
        item.meta["plain_only"] = json!(m.parts().len() == 1);
    }
    Some(item)
}
