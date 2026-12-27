//! Who a message goes to and from, in words the owner recognises before saying yes.
//!
//! The recipient's name comes only from the business records, and only when the address matches
//! exactly one record. A name the sender chose for themselves (a chat profile) is never shown as
//! who they are. No match or several matches are said plainly, never guessed.

use chausar_kernel::{Actor, Ctx, Facts};
use serde_json::{Value, json};

use crate::connection::{self, Connection};

/// Who the record search found for one address.
#[derive(Debug, Clone, PartialEq)]
pub enum Match {
    One {
        name: String,
        object_id: String,
    },
    None,
    Several(usize),
    /// No business records to look in.
    NoRecords,
}

/// What the owner is asked to approve.
pub struct Sending<'a> {
    /// Channel or connector id: whatsapp, gmail, telegram, ...
    pub channel: &'a str,
    pub address: Option<&'a str>,
    /// The account it leaves from; `None` when one has not been chosen yet.
    pub account: Option<&'a Connection>,
    /// The thing being sent, such as "a WhatsApp" or "an invitation".
    pub what: Option<&'a str>,
}

/// "a WhatsApp", "an email", ... for a channel or connector id.
pub fn noun(channel: &str) -> &'static str {
    match channel {
        "whatsapp" => "a WhatsApp",
        "gmail" | "outlook" | "mail" | "email" => "an email",
        "telegram" => "a Telegram message",
        "slack" => "a Slack message",
        "discord" => "a Discord message",
        _ => "a message",
    }
}

/// The account in words: its label and, when different, the address it sends as.
pub fn account_name(c: &Connection) -> String {
    let addr = c.account.as_ref().and_then(|a| a.email.clone().or(a.handle.clone()));
    match addr {
        Some(a) if a != c.label => format!("{} ({a})", c.label),
        _ => c.label.clone(),
    }
}

fn digits(s: &str) -> String {
    s.chars().filter(char::is_ascii_digit).collect()
}

/// Look an address up in the business records: email exactly (ignoring case), phone by its digits.
/// Chat ids (Telegram, Slack, Discord) are not looked up: records do not hold them.
pub async fn lookup(ctx: &Ctx, channel: &str, address: &str) -> Match {
    if ctx.k.ops().get("objects.query").is_none() {
        return Match::NoRecords;
    }
    let Ok(ws) = ctx.workspace() else { return Match::NoRecords };
    let sys = ctx.k.ctx(Actor::system("inbox"), Some(ws));
    let email = address.contains('@');
    let d = digits(address);
    let phone = address.trim_start().starts_with('+') || matches!(channel, "whatsapp" | "sms");
    if !email && (!phone || d.len() < 6) {
        return Match::None;
    }
    let (field, value) = if email {
        ("email", address.trim().to_lowercase())
    } else {
        // Narrow by the last digits, then compare every digit below.
        ("phone", d[d.len().saturating_sub(8)..].to_string())
    };
    let q = json!({ "type": "person", "where": [{ "field": field, "op": "contains", "value": value }], "limit": 20 });
    let Ok(v) = sys.call("objects.query", q).await else { return Match::NoRecords };
    let rows = v.get("rows").and_then(Value::as_array).cloned().unwrap_or_default();
    let hits: Vec<&Value> = rows
        .iter()
        .filter(|r| {
            let got = r.pointer(&format!("/fields/{field}")).and_then(Value::as_str).unwrap_or("");
            if email { got.trim().eq_ignore_ascii_case(address.trim()) } else { digits(got) == d }
        })
        .collect();
    match hits.as_slice() {
        [] => Match::None,
        [r] => Match::One {
            name: r
                .get("title")
                .or_else(|| r.pointer("/fields/name"))
                .and_then(Value::as_str)
                .unwrap_or(address)
                .to_string(),
            object_id: r.get("id").and_then(Value::as_str).unwrap_or_default().to_string(),
        },
        many => Match::Several(many.len()),
    }
}

/// Everything the owner is shown, kept apart: the address alone is what permission rules match.
#[derive(Debug, Clone, Default)]
pub struct Who {
    /// The bare address, or `None` when it cannot be told who it goes to.
    pub recipient: Option<String>,
    /// Everyone else it reaches (cc, guests), bare addresses.
    pub recipients: Vec<String>,
    /// From the records, only when exactly one matches.
    pub name: Option<String>,
    /// "Not in your records", "Matches 3 records".
    pub note: Option<String>,
    /// The sending account in words.
    pub account: Option<String>,
    pub object_id: Option<String>,
    pub summary: String,
}

impl Who {
    pub fn into_facts(self, channel: &str) -> Facts {
        Facts {
            recipient: self.recipient,
            recipients: self.recipients,
            recipient_name: self.name,
            recipient_note: self.note,
            account: self.account,
            object_id: self.object_id,
            connector: Some(channel.to_string()),
            summary: Some(self.summary),
            ..Default::default()
        }
    }
}

pub fn note(m: &Match) -> Option<String> {
    match m {
        Match::None => Some("Not in your records".into()),
        Match::Several(n) => Some(format!("Matches {n} records")),
        _ => None,
    }
}

/// Who one message to one address goes to and from.
pub async fn who(ctx: &Ctx, s: Sending<'_>) -> Who {
    let what = s.what.unwrap_or_else(|| noun(s.channel));
    let found = match s.address {
        Some(a) => lookup(ctx, s.channel, a).await,
        None => Match::None,
    };
    let account = s.account.map(account_name);
    let (name, object_id) = match &found {
        Match::One { name, object_id } => (Some(name.clone()), Some(object_id.clone())),
        _ => (None, None),
    };
    let to = match (&name, s.address) {
        (Some(n), _) => n.clone(),
        (None, Some(a)) => a.to_string(),
        (None, None) => "someone not yet known".into(),
    };
    // An account that is a client's says so wherever it is named: "Meera Textiles' mailbox".
    let whose = s
        .account
        .and_then(|c| c.belongs_to.as_ref())
        .map(|b| {
            let kind = if matches!(s.channel, "gmail" | "mail" | "outlook") { "mailbox" } else { "account" };
            let owner =
                if b.title.ends_with('s') { format!("{}'", b.title) } else { format!("{}'s", b.title) };
            format!(", {owner} {kind}")
        })
        .unwrap_or_default();
    let from = match &account {
        Some(a) => format!(" from {a}{whose}"),
        None => " (account not chosen yet)".into(),
    };
    Who {
        recipient: s.address.map(str::to_string),
        recipients: vec![],
        note: if s.address.is_none() { Some("Cannot tell who it goes to yet".into()) } else { note(&found) },
        name,
        account,
        object_id,
        summary: format!("Send {what} to {to}{from}"),
    }
}

/// Facts for one message to one address.
pub async fn facts(ctx: &Ctx, s: Sending<'_>) -> Facts {
    let channel = s.channel.to_string();
    who(ctx, s).await.into_facts(&channel)
}

/// The one account a new message could leave from, if exactly one.
pub fn only_account(ctx: &Ctx, connector: &str) -> Option<Connection> {
    let ws = ctx.workspace().ok()?;
    let rows = ctx.read(|db| connection::list(db, ws, Some(connector))).ok()?;
    let mut ok = rows.into_iter().filter(|c| connection::works(c) && connection::free(c));
    match (ok.next(), ok.next()) {
        (Some(c), None) => Some(c),
        _ => None,
    }
}

pub fn account(ctx: &Ctx, id: &str) -> Option<Connection> {
    let ws = ctx.workspace().ok()?;
    ctx.read(|db| connection::get(db, ws, id)).ok()
}
