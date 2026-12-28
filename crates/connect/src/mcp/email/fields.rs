//! A name identifies one action, never an account. A provider hint can only
//! disambiguate a bare verb. Descriptions, model input and URL paths cannot.
use super::super::{McpServer, McpTool, Transport, output_schema::Schema};
use chausar_kernel::shown::{Shown, input_in_words, mark};
use serde_json::{Map, Value};

const TO: &[&str] =
    &["to", "to_email", "toEmail", "recipient_email", "recipientEmail", "recipient", "recipients"];
const CHANNEL: &[&str] = &["channel", "channel_id", "channelId"];
const BODY: &[&str] = &["body", "text", "message_body", "messageBody", "content", "message"];

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Mail,
    Chat,
}

fn action(name: &str, title: &str, host: &str) -> Option<Kind> {
    use Kind::*;
    let mut normalized = String::new();
    let mut lower = false;
    for c in name.chars() {
        if lower && c.is_ascii_uppercase() {
            normalized.push('_');
        }
        normalized.push(if c == '-' { '_' } else { c.to_ascii_lowercase() });
        lower = c.is_ascii_lowercase() || c.is_ascii_digit();
    }
    let mail = ["gmail", "outlook", "mail", "email", "resend", "fastmail", "postmark", "microsoft_outlook"];
    let chat = ["slack", "discord", "teams", "microsoft_teams"];
    let n = normalized.as_str();
    let matches = |prefixes: &[&str], verbs: &[&str]| {
        prefixes
            .iter()
            .any(|&p| n.strip_prefix(p).and_then(|s| s.strip_prefix('_')).is_some_and(|v| verbs.contains(&v)))
    };
    let send = [
        "send_email",
        "send_mail",
        "send_gmail_message",
        "reply_email",
        "reply_mail",
        "reply_to_email",
        "reply_to_mail",
        "reply_gmail_message",
        "reply_to_gmail_message",
    ];
    if send.contains(&n) || matches(&mail, &send) || matches(&mail, &["send_message"]) {
        return Some(Mail);
    }
    if matches(&chat, &["send_message", "post_message"]) || n == "slack_chat_post_message" {
        return Some(Chat);
    }
    let hints = format!("{title} {host}").to_ascii_lowercase();
    let has = |names: &[&str]| hints.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| names.contains(&w));
    match (has(&mail) || host == "gmailmcp.googleapis.com", has(&chat), n) {
        (true, false, "send" | "send_message") => Some(Mail),
        (false, true, "send_message" | "post_message" | "chat_post_message") => Some(Chat),
        _ => None,
    }
}

// Only explicit text and text-list declarations, including nullable and
// scalar-or-list alternatives. The full schema also has to accept the value.
fn declared(prop: &Value, list: bool) -> bool {
    fn types(prop: &Value, list: bool, seen: &mut Vec<&'static str>) -> Option<()> {
        if ["$ref", "allOf", "not", "prefixItems", "x-mcp-header", "contentMediaType", "contentEncoding"]
            .iter()
            .any(|k| prop.get(k).is_some())
            || prop["readOnly"] == true
            || prop["writeOnly"] == true
        {
            return None;
        }
        let mut add = |ty: &str| {
            let kind = match ty {
                "string" => "string",
                "null" => "null",
                "array" if list && prop["items"]["type"] == "string" && declared(&prop["items"], false) => {
                    "array"
                }
                _ => return None,
            };
            if seen.contains(&kind) {
                return None;
            }
            seen.push(kind);
            Some(())
        };
        match (prop.get("type"), prop.get("oneOf"), prop.get("anyOf")) {
            (Some(Value::String(t)), None, None) => add(t),
            (Some(Value::Array(ts)), None, None) => ts.iter().try_for_each(|t| add(t.as_str()?)),
            (None, Some(Value::Array(v)), None) | (None, None, Some(Value::Array(v))) => {
                v.iter().try_for_each(|p| types(p, list, seen))
            }
            _ => None,
        }
    }
    let mut seen = Vec::new();
    types(prop, list, &mut seen).is_some() && seen.iter().any(|t| *t != "null")
}

fn one(props: &Map<String, Value>, names: &'static [&'static str]) -> Option<&'static str> {
    let mut keys = names.iter().copied().filter(|k| props.contains_key(*k));
    let key = keys.next()?;
    keys.next().is_none().then_some(key)
}

fn option(kind: Kind, key: &str, v: &Value) -> bool {
    match (kind, key) {
        (Kind::Chat, "thread_ts" | "threadTs")
        | (
            Kind::Mail,
            "replyThreadId" | "replyToMessageId" | "thread_id" | "threadId" | "in_reply_to" | "inReplyTo",
        ) => v.as_str().is_some_and(|s| !s.trim().is_empty()),
        (Kind::Mail, "includeSignature" | "include_signature") => v.is_boolean(),
        (Kind::Mail, "is_html" | "isHtml") => v == false,
        (Kind::Mail, "user_id" | "userId") => v == "me",
        (Kind::Mail, "attachments" | "cc" | "bcc") => v.as_array().is_some_and(Vec::is_empty),
        _ => false,
    }
}

pub(super) fn review(s: &McpServer, t: &McpTool, input: &Value) -> Option<Vec<Shown>> {
    let host = match &s.transport {
        Transport::Http { url, .. } => url::Url::parse(url).ok()?.host_str()?.to_owned(),
        _ => String::new(),
    };
    let kind = action(&t.name, &s.title, &host)?;
    let mail = kind == Kind::Mail;
    let schema = &t.input_schema;
    if schema["type"] != "object"
        || ["$ref", "allOf", "anyOf", "oneOf", "not"].iter().any(|k| schema.get(k).is_some())
        || !Schema::new(schema)?.accepts(input)
    {
        return None;
    }
    let props = schema["properties"].as_object()?;
    let to = one(props, if mail { TO } else { CHANNEL })?;
    let body = one(props, BODY)?;
    let mut rest = input.as_object()?.clone();
    if (if mail { CHANNEL } else { TO }).iter().any(|k| props.contains_key(*k))
        || (!mail && ["subject", "cc", "bcc"].iter().any(|k| props.contains_key(*k)))
        || (mail && (body == "message" || !declared(props.get("subject")?, false)))
        || (!mail && matches!(body, "messageBody" | "message_body"))
        || rest.keys().any(|key| !props.contains_key(key))
    {
        return None;
    }
    // Never infer an empty copy list or plain text when the provider has
    // declared a different default. No defaults are inserted into the call.
    for (key, prop) in props {
        if !rest.contains_key(key)
            && let Some(default) = prop.get("default")
            && !default.is_null()
            && !option(kind, key, default)
        {
            return None;
        }
    }
    let mut rows = vec![Shown::new("Server", &s.title)];
    let mut keys = Vec::new();
    let mut field = |key: &str, addresses: bool| -> Option<String> {
        let value = rest.remove(key)?;
        if !declared(props.get(key)?, addresses) {
            return None;
        }
        let text = if addresses {
            super::addresses(&value)?
        } else {
            let text = value.as_str()?;
            if (key != "subject" && text.trim().is_empty())
                || (key == "subject" && text.chars().any(char::is_control))
                || (key == to
                    && (text.contains([',', ';'])
                        || text.contains(char::is_whitespace)
                        || mark(text).is_some()))
            {
                return None;
            }
            text.to_owned()
        };
        keys.push(key.to_owned());
        Some(text)
    };
    if mail {
        rows.push(Shown::new("To", field(to, true)?));
        for (key, label) in [("cc", "Cc"), ("bcc", "Bcc")] {
            if let Some(value) = input.get(key) {
                if value.as_array().is_some_and(Vec::is_empty) {
                    if !declared(props.get(key)?, true) {
                        return None;
                    }
                } else {
                    rows.push(Shown::new(label, field(key, true)?));
                }
            }
        }
        if input.get("subject").is_some() {
            rows.push(Shown::new("Subject", field("subject", false)?));
        }
    } else {
        rows.push(Shown::new("Chat channel", field(to, false)?));
    }
    rows.push(Shown::new("Message", field(body, false)?));
    if !rest.iter().all(|(key, value)| option(kind, key, value)) {
        return None;
    }
    // The editor follows these exact top-level keys in display order. Never
    // guess a key by value: the subject, body and thread can all be identical.
    rows.push(Shown::new("Message fields", keys.join(", ")));
    rows.extend(input_in_words(&Value::Object(rest)));
    Some(rows)
}
