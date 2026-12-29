//! Shared business copy, bound to one verified sender. Web and desktop editors
//! work on a snapshot. No implicit recipients, commands, variables or delivery.
use super::*;
use chausar_kernel::{Actor, Code, Ctx, NewEvent, Op, Role};
use serde_json::json;

mod proposal;

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReplySnippet {
    title: String,
    body: String,
}

#[derive(Serialize, JsonSchema)]
struct InboxLibrary {
    account: String,
    revision: String,
    replies: Vec<ReplySnippet>,
    signature: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct LibraryFor {
    thread_id: String,
    route: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SaveLibrary {
    conversation: LibraryFor,
    expected: String,
    replies: Vec<ReplySnippet>,
    signature: String,
}

fn stale() -> Error {
    Error::conflict("The sending account or saved replies changed. Open saved replies again.")
}

fn open(db: &rusqlite::Connection, ws: &str, i: &LibraryFor) -> Result<(facts::Sender, InboxLibrary)> {
    let t = thread(db, ws, &i.thread_id)?;
    routing::check(db, &t, Some(&i.route))?;
    let sender = facts::sender(db, &t).map_err(|_| stale())?;
    let row:Option<(String,String)>=db.query_row(
        "SELECT replies,signature FROM inbox_reply_library WHERE id=? AND workspace_id=? AND account_key=?",
        params![sender.id,ws,sender.key],|r|Ok((r.get(0)?,r.get(1)?))
    ).optional()?;
    let (replies, signature) = match row {
        Some((body, signature)) => (
            serde_json::from_str::<Vec<[String; 2]>>(&body)?
                .into_iter()
                .map(|[title, body]| ReplySnippet { title, body })
                .collect(),
            signature,
        ),
        None => (vec![], String::new()),
    };
    // A deletion and recreation with identical wording is still a new review,
    // including when the last entry was removed and no library row remains.
    let last_edit: Option<i64> = db.query_row(
        "SELECT max(seq) FROM events WHERE entity_id=? AND workspace_id=?
         AND topic='inbox' AND kind='reply_library_changed'",
        params![sender.id, ws],
        |r| r.get(0),
    )?;
    let revision = crate::content_hash(&json!([sender.key, replies, signature, last_edit]));
    let library = InboxLibrary { account: sender.account.clone(), revision, replies, signature };
    Ok((sender, library))
}

fn copy(text: &str, limit: usize, required: bool) -> Result<String> {
    let text = text.trim().replace("\r\n", "\n");
    if (required && text.is_empty())
        || text.chars().count() > limit
        || text.chars().any(|c| {
            (c.is_control() && c != '\n') || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        })
    {
        return Err(Error::invalid(
            "Use a short title, up to 2,000 characters per reply and up to 500 for the signature.",
        ));
    }
    if facts::credential(&text) {
        return Err(Error::invalid("Remove passwords, codes and keys from saved replies and signatures."));
    }
    Ok(text)
}

fn reply_title(title: &str) -> Result<String> {
    let title = copy(title, 80, true)?;
    if title.contains('\n') {
        return Err(Error::invalid("Give each reply a different one-line title."));
    }
    Ok(title)
}

impl ReplySnippet {
    fn normalize(&mut self) -> Result<()> {
        self.title = reply_title(&self.title)?;
        self.body = copy(&self.body, 2000, true)?;
        Ok(())
    }
}

fn save(c: &Ctx, mut i: SaveLibrary) -> Result<InboxLibrary> {
    if c.actor != Actor::Owner {
        return Err(Error::new(Code::Denied, "Only the owner can edit shared replies and signatures."));
    }
    let ws = c.workspace()?;
    let mut titles = std::collections::HashSet::new();
    if i.replies.len() > 40 {
        return Err(Error::invalid("Keep up to 40 replies for each account."));
    }
    for item in &mut i.replies {
        item.normalize()?;
        if !titles.insert(item.title.to_lowercase()) {
            return Err(Error::invalid("Give each reply a different one-line title."));
        }
    }
    let signature = copy(&i.signature, 500, false)?;
    c.write(|tx| {
        let (sender, old) = open(tx, ws, &i.conversation)?;
        if old.revision != i.expected {
            return Err(stale());
        }
        store(tx, ws, &sender, &i.replies, &signature)?;
        Ok(open(tx, ws, &i.conversation)?.1)
    })
}

fn store(
    tx: &chausar_kernel::Tx,
    ws: &str,
    sender: &facts::Sender,
    replies: &[ReplySnippet],
    signature: &str,
) -> Result<()> {
    // Positional pairs survive a privacy scrub even if the forgotten person's
    // name matches a field name such as "Title".
    let rows = serde_json::to_string(&replies.iter().map(|r| [&r.title, &r.body]).collect::<Vec<_>>())?;
    if replies.is_empty() && signature.is_empty() {
        tx.execute(
            "DELETE FROM inbox_reply_library WHERE workspace_id=? AND id=? AND account_key=?",
            params![ws, sender.id, sender.key],
        )?;
    } else {
        tx.execute(
            "INSERT INTO inbox_reply_library(id,workspace_id,account_key,replies,signature) VALUES(?,?,?,?,?)
             ON CONFLICT(id) DO UPDATE SET account_key=excluded.account_key,replies=excluded.replies,signature=excluded.signature
             WHERE workspace_id=excluded.workspace_id",
            params![sender.id, ws, sender.key, rows, signature],
        )?;
    }
    tx.emit(NewEvent::new(ws, "inbox", "reply_library_changed", &sender.id, json!({})))?;
    Ok(())
}

pub(super) fn register(s: &mut Setup) {
    proposal::register(s);
    s.ops.add(
        Op::read("inbox.reply_library", "Read saved replies for this sending account").ui_only(),
        |c: Ctx, i: LibraryFor| async move {
            if !matches!(c.actor, Actor::Owner | Actor::Person { role: Role::Member | Role::Owner, .. }) {
                return Err(Error::new(
                    Code::Denied,
                    "Only teammates who can draft replies can see this library.",
                ));
            }
            let ws = c.workspace()?;
            c.read(|db| Ok(open(db, ws, &i)?.1))
        },
    );
    s.ops.add(
        Op::write("inbox.save_reply_library", "Save shared replies for this sending account").ui_only(),
        |c: Ctx, i: SaveLibrary| async move { save(&c, i) },
    );
}
