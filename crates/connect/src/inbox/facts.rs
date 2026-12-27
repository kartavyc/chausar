//! Facts approved by the owner for replies from one account. Never learned from
//! senders, added to general memory or attached to an AI request by default.
use super::*;
use crate::connection::{self, ConnectionState};
use chausar_kernel::{Actor, ById, Code, Ctx, NewEvent, Op, Role};
use serde_json::json;

#[derive(Serialize, JsonSchema)]
#[schemars(rename = "AccountReplyFacts")]
struct ReplyFacts {
    account: String,
    revision: String,
    facts: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SaveReplyFacts {
    thread_id: String,
    expected: String,
    facts: Vec<String>,
}

struct Account {
    id: String,
    key: String,
    view: ReplyFacts,
}

fn stale() -> Error {
    Error::conflict("The account or its reply facts changed. Review them again.")
}

pub(super) struct Sender {
    pub id: String,
    pub key: String,
    pub account: String,
}

pub(super) fn sender(db: &rusqlite::Connection, t: &Thread) -> Result<Sender> {
    let id = t.connection_id.as_deref().ok_or_else(stale)?;
    let c = connection::get(db, &t.workspace_id, id)?;
    let a = c.account.ok_or_else(stale)?;
    if c.connector != t.channel
        || c.state != ConnectionState::Ready
        || matches!(a.id.trim(), "" | "null" | ":")
    {
        return Err(stale());
    }
    // A label can be reused. Never carry instructions over to a new account,
    // including a replacement under an old local connection id.
    let key = crate::content_hash(&json!([c.workspace_id, c.connector, id, a.id, a.email, a.handle]));
    let account = [a.email.as_deref(), a.handle.as_deref(), Some(a.name.as_str())]
        .into_iter()
        .flatten()
        .find(|s| !s.trim().is_empty())
        .unwrap_or(&a.id)
        .to_owned();
    Ok(Sender { id: id.to_owned(), key, account })
}

fn read(db: &rusqlite::Connection, t: &Thread) -> Result<Account> {
    let Sender { id, key, account } = sender(db, t)?;
    let body: Option<String> = db
        .query_row(
            "SELECT facts FROM inbox_reply_facts WHERE workspace_id=? AND id=? AND account_key=?",
            params![t.workspace_id, id, key],
            |r| r.get(0),
        )
        .optional()?;
    let facts: Vec<_> = body.unwrap_or_default().lines().map(String::from).collect();
    let revision = crate::content_hash(&json!([key, facts]));
    Ok(Account { id, key, view: ReplyFacts { account, revision, facts } })
}

pub(super) fn reviewed(db: &rusqlite::Connection, t: &Thread, expected: &str) -> Result<Vec<String>> {
    let a = read(db, t)?;
    if a.view.revision != expected || a.view.facts.is_empty() {
        return Err(stale());
    }
    Ok(a.view.facts)
}

pub(super) fn credential(text: &str) -> bool {
    let lower = text.to_lowercase();
    [
        "password",
        "passcode",
        "access token",
        "secret key",
        "private key",
        "api key",
        "api_key",
        "bearer ",
        "otp is",
        "cvv",
        "pin is",
    ]
    .iter()
    .any(|key| lower.contains(key))
        || lower.split_whitespace().any(|word| word.starts_with("sk-") || word.starts_with("ghp_"))
}

fn checked(items: &[String]) -> Result<Vec<String>> {
    let mut facts = Vec::new();
    for item in items {
        let text = item.trim();
        if text.is_empty() {
            continue;
        }
        if text.chars().count() > 500 || text.chars().any(char::is_control) || facts.len() >= 32 {
            return Err(Error::invalid("Use up to 32 facts, one per line, with up to 500 characters each."));
        }
        if credential(text) {
            return Err(Error::invalid("Keep passwords, codes and keys out of reply facts."));
        }
        if !facts.iter().any(|s: &String| s.eq_ignore_ascii_case(text)) {
            facts.push(text.to_string());
        }
    }
    Ok(facts)
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("inbox.reply_facts", "Review facts for replies from this account").ui_only(),
        |c: Ctx, i: ById| async move {
            if !matches!(c.actor, Actor::Owner | Actor::Person { role: Role::Owner | Role::Member, .. }) {
                return Err(Error::new(
                    Code::Denied,
                    "Only people who can ask for a draft can review these facts.",
                ));
            }
            let ws = c.workspace()?;
            c.read(|db| Ok(read(db, &thread(db, ws, &i.id)?)?.view))
        },
    );
    s.ops
        .add(Op::write("inbox.save_reply_facts", "Save facts for replies from this account").ui_only(), save);
}

async fn save(c: Ctx, i: SaveReplyFacts) -> Result<ReplyFacts> {
    if c.actor != Actor::Owner {
        return Err(Error::new(Code::Denied, "Only the owner can change reply facts."));
    }
    let ws = c.workspace()?;
    let facts = checked(&i.facts)?;
    c.write(|tx| {
        let t = thread(tx, ws, &i.thread_id)?;
        let a = read(tx, &t)?;
        if a.view.revision != i.expected {
            return Err(stale());
        }
        if facts.is_empty() {
            tx.execute(
                "DELETE FROM inbox_reply_facts WHERE workspace_id=? AND id=? AND account_key=?",
                params![ws, a.id, a.key],
            )?;
        } else {
            tx.execute(
                "INSERT INTO inbox_reply_facts(id,workspace_id,account_key,facts) VALUES(?,?,?,?)
                 ON CONFLICT(id) DO UPDATE SET account_key=excluded.account_key,facts=excluded.facts
                 WHERE workspace_id=excluded.workspace_id",
                params![a.id, ws, a.key, facts.join("\n")],
            )?;
        }
        tx.emit(NewEvent::new(ws, "inbox", "reply_facts_changed", &a.id, json!({})))?;
        Ok(read(tx, &t)?.view)
    })
}
