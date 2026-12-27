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

fn addrs(s: &str) -> Vec<String> {
    s.split([',', ';']).map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect()
}

pub fn bare_id(id: &str) -> String {
    id.trim().trim_start_matches('<').trim_end_matches('>').to_string()
}

/// The raw message to hand to Gmail, Graph (MIME send) or SMTP.
pub fn build(from: &str, from_name: Option<&str>, s: &Send) -> Result<Vec<u8>> {
    use base64::Engine;
    use mail_builder::MessageBuilder;
    use mail_builder::headers::address::Address;
    let to: Vec<Address> =
        addrs(&s.to).into_iter().map(|a| Address::new_address(None::<String>, a)).collect();
    if to.is_empty() {
        return Err(Error::invalid("Give at least one address to send to."));
    }
    let mut m = MessageBuilder::new()
        .from(Address::new_address(from_name.map(str::to_string), from.to_string()))
        .to(Address::new_list(to))
        .subject(s.subject.clone().unwrap_or_default())
        .text_body(s.text.clone());
    if let Some(cc) = &s.cc {
        m = m.cc(Address::new_list(
            addrs(cc).into_iter().map(|a| Address::new_address(None::<String>, a)).collect(),
        ));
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
    Some(Inbound {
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
            "auto_submitted": header("Auto-Submitted"),
            "precedence": header("Precedence"),
            "x_autoreply": header("X-Autoreply").or(header("X-Autorespond")),
            "list_unsubscribe": header("List-Unsubscribe"),
        }),
        ..Default::default()
    })
}
