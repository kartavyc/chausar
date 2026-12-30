//! Public facts for one signed-in business account. The host reviews each
//! sentence separately. A suggestion has no audience and is never recalled.
use super::*;
use crate::connection::{self, Connection as Account, ConnectionState};
use chausar_kernel::{
    ById, Ctx, DONE, Done, Effect, Facts, NewEvent, Op, Tx, base,
    kernel::{BusinessNoteOrigin, CheckBusinessNote, PROPOSE_BUSINESS_NOTE},
    new_id,
    people::nothing_here,
    policy,
    shown::Shown,
};
use rusqlite::Connection as Db;
use serde_json::json;

#[derive(Serialize, JsonSchema)]
struct BusinessNote {
    id: String,
    text: String,
    proposed_by: Option<String>,
    shared: bool,
}

#[derive(Serialize, JsonSchema)]
struct BusinessNotes {
    connection_id: String,
    channel: String,
    account: String,
    business: Option<String>,
    revision: String,
    available: bool,
    notes: Vec<BusinessNote>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ShareBusinessNote {
    connection_id: String,
    revision: String,
    note_id: Option<String>,
    text: String,
    share_with_all_approved_chats: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ForgetBusinessNote {
    connection_id: String,
    revision: String,
    note_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ProposeBusinessNote {
    /// The connection the owner named, from inbox.threads.
    connection_id: String,
    /// Quote the public fact from the owner's current request exactly.
    text: String,
}

fn changed() -> Error {
    Error::conflict("The account or its reply facts changed. Review them again.")
}

fn account(c: &Ctx, db: &Db, id: &str) -> Result<Account> {
    let ws = c.workspace()?;
    let a = connection::get(db, ws, id).map_err(|_| nothing_here())?;
    if !matches!(a.connector.as_str(), "slack" | "discord" | "telegram")
        || a.state == ConnectionState::Removed
        || chausar_kernel::hold::is_held(db, ws)?
        || base::workspace(db, ws)?.state != base::WorkspaceState::Active
    {
        return Err(nothing_here());
    }
    Ok(a)
}

fn binding(c: &Ctx, db: &Db, a: &Account) -> Result<Option<String>> {
    if a.state != ConnectionState::Ready
        || a.orphaned
        || a.expires_at.is_some_and(|t| t <= c.k.now())
        || a.account.as_ref().is_none_or(|x| matches!(x.id.trim(), "" | "null" | ":"))
        || (a.connector == "discord" && a.config[crate::adapters::chat::discord::MODE] != "scoped")
    {
        return Ok(None);
    }
    let credential = |name| c.k.vault().revision_in(db, &connection::secret_name(&a.id, name));
    let Some(token) = credential("token")? else { return Ok(None) };
    let app = credential("app_token")?;
    let epoch: i64 = db.query_row(
        "SELECT coalesce(max(seq),0) FROM events WHERE workspace_id=? AND entity_id=?
         AND topic='connections' AND kind IN ('state','belongs','updated')",
        params![a.workspace_id, a.id],
        |r| r.get(0),
    )?;
    Ok(Some(crate::content_hash(&json!([
        a.workspace_id,
        a.connector,
        a.id,
        a.account,
        a.belongs_to,
        a.config,
        a.scopes,
        epoch,
        token,
        app
    ]))))
}

pub(super) fn recall(c: &Ctx, db: &Db, a: &Account, arrived: i64) -> Result<Vec<String>> {
    let Some(key) = binding(c, db, a)? else { return Ok(vec![]) };
    let mut q = db.prepare_cached(
        "SELECT text FROM inbox_business_notes WHERE workspace_id=? AND connection_id=? AND binding=?
         AND proposed_by IS NULL AND after_seq<? ORDER BY after_seq DESC LIMIT 8",
    )?;
    Ok(q.query_map(params![a.workspace_id, a.id, key, arrived], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

fn review(c: &Ctx, db: &Db, id: &str) -> Result<(BusinessNotes, Option<String>)> {
    if !c.is_host_owner() || c.is_local_script() || c.approval().is_some() || c.model_request().is_some() {
        return Err(nothing_here());
    }
    let a = account(c, db, id)?;
    let key = binding(c, db, &a)?;
    let ws = c.workspace()?;
    let mut q = db.prepare_cached(
        "SELECT id,text,proposed_by,proposed_by IS NULL AND binding=? FROM inbox_business_notes
         WHERE workspace_id=? AND connection_id=? ORDER BY proposed_by IS NULL,after_seq DESC",
    )?;
    let notes = q
        .query_map(params![key.as_deref().unwrap_or("-"), ws, id], |r| {
            Ok(BusinessNote { id: r.get(0)?, text: r.get(1)?, proposed_by: r.get(2)?, shared: r.get(3)? })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let last: i64 = db.query_row(
        "SELECT coalesce(max(seq),0) FROM events WHERE workspace_id=? AND entity_id=?
         AND topic='inbox' AND kind='business_notes_changed'",
        params![ws, id],
        |r| r.get(0),
    )?;
    let account = a.account.map_or(a.label.clone(), |who| format!("{} ({})", a.label, who.id));
    let business = a.belongs_to.map(|b| format!("{} ({}/{})", b.title, b.type_, b.id));
    let revision = crate::content_hash(&json!([ws, id, a.connector, account, business, key, notes, last]));
    Ok((
        BusinessNotes {
            connection_id: id.into(),
            channel: a.connector,
            account,
            business,
            revision,
            available: key.is_some(),
            notes,
        },
        key,
    ))
}

fn emit(tx: &Tx, ws: &str, id: &str) -> Result<i64> {
    tx.emit(NewEvent::new(ws, "inbox", "business_notes_changed", id, json!({})))
}

pub(crate) fn forget(tx: &Tx, ws: &str, who: &chausar_kernel::forget::Who) -> Result<()> {
    let mut q = tx.prepare("SELECT id,connection_id,text FROM inbox_business_notes WHERE workspace_id=?")?;
    let all = q
        .query_map([ws], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, connection, text) in all {
        if who.is_in(&text) {
            tx.execute("DELETE FROM inbox_business_notes WHERE workspace_id=? AND id=?", params![ws, id])?;
            emit(tx, ws, &connection)?;
        }
    }
    Ok(())
}

fn check(c: &Ctx, db: &Db, text: &str, previous: Option<&str>) -> Result<()> {
    if facts::credential(text) {
        return Err(Error::invalid("Keep passwords, codes and keys out of reply facts."));
    }
    c.k.ext::<CheckBusinessNote>().ok_or_else(nothing_here)?.0(db, c.workspace()?, text, previous)
}

fn change(
    c: &Ctx,
    id: &str,
    revision: &str,
    target: Option<&str>,
    text: Option<&str>,
) -> Result<BusinessNotes> {
    let ws = c.workspace()?;
    c.write(|tx| {
        let (before, key) = review(c, tx, id)?;
        if revision != before.revision {
            return Err(changed());
        }
        let prior =
            target.map(|v| before.notes.iter().find(|n| n.id == v).ok_or_else(changed)).transpose()?;
        if let Some(note) = prior {
            tx.execute(
                "DELETE FROM inbox_business_notes WHERE workspace_id=? AND connection_id=? AND id=?",
                params![ws, id, note.id],
            )?;
        }
        let seq = emit(tx, ws, id)?;
        if let Some(text) = text {
            let key = key.ok_or_else(changed)?;
            let text = text.trim();
            check(c, tx, text, prior.filter(|n| n.shared).map(|n| n.text.as_str()))?;
            if before
                .notes
                .iter()
                .filter(|n| n.proposed_by.is_none() && Some(n.id.as_str()) != target)
                .count()
                >= 8
            {
                return Err(Error::invalid("Forget a business note before sharing another."));
            }
            tx.execute(
                "INSERT INTO inbox_business_notes(id,workspace_id,connection_id,binding,text,after_seq)
                VALUES(?,?,?,?,?,?)",
                params![new_id("bnote"), ws, id, key, text, seq],
            )?;
        }
        Ok(review(c, tx, id)?.0)
    })
}

fn origin(c: &Ctx, db: &Db, text: Option<&str>) -> Result<()> {
    let agent = c.actor.agent_id().ok_or_else(nothing_here)?;
    c.k.ext::<BusinessNoteOrigin>().ok_or_else(nothing_here)?.0(c, db, text)?;
    if c.hands(db)? != [agent] || !policy::unrestricted_read(c, db, "inbox.thread")? {
        return Err(nothing_here());
    }
    Ok(())
}

// The tool supplies no route or conversation text. Only an agent already
// reviewing this account can leave a draft, and it cannot read any notes.
fn proposal(c: &Ctx, db: &Db, i: &ProposeBusinessNote) -> Result<(Account, String)> {
    origin(c, db, Some(i.text.trim()))?;
    let a = account(c, db, &i.connection_id)?;
    let key = binding(c, db, &a)?.ok_or_else(changed)?;
    check(c, db, i.text.trim(), None)?;
    let agent = c.actor.agent_id().ok_or_else(nothing_here)?;
    if !messaging::reviews_account(c, db, &a.id, agent)? {
        return Err(nothing_here());
    }
    Ok((a, key))
}

fn propose(c: &Ctx, i: ProposeBusinessNote) -> Result<Done> {
    let ws = c.workspace()?;
    c.write_with_approval_result(PROPOSE_BUSINESS_NOTE, |tx| {
        if c.approval().is_none() {
            origin(c, tx, None)?;
        }
        let (a, key) = proposal(c, tx, &i)?;
        let agent = c.actor.agent_id().ok_or_else(nothing_here)?;
        if let Some(id) = c.approval() {
            let grant = chausar_kernel::approval::get(tx, id)?;
            if grant.tool != PROPOSE_BUSINESS_NOTE
                || grant.actor != c.actor
                || grant.workspace_id != ws
                || grant.facts.content.as_ref() != Some(&key)
            {
                return Err(changed());
            }
            if let Some(error) = chausar_kernel::approval::policy_denial(
                c,
                tx,
                PROPOSE_BUSINESS_NOTE,
                &grant.facts,
                &grant.agents,
            )? {
                return Err(error);
            }
        }
        let count: i64 = tx.query_row(
            "SELECT count(*) FROM inbox_business_notes WHERE workspace_id=?
             AND connection_id=? AND proposed_by IS NOT NULL",
            params![ws, a.id],
            |r| r.get(0),
        )?;
        if count >= 8 {
            return Err(Error::invalid("Review the suggested business notes first."));
        }
        let seq = emit(tx, ws, &a.id)?;
        tx.execute(
            "INSERT INTO inbox_business_notes
             (id,workspace_id,connection_id,binding,text,proposed_by,after_seq) VALUES(?,?,?,?,?,?,?)",
            params![new_id("bnote"), ws, a.id, key, i.text.trim(), agent, seq],
        )?;
        Ok(DONE)
    })
}

fn preview(c: &Ctx, input: Value) -> Result<(Account, String)> {
    let i = chausar_kernel::op::parse(input)?;
    c.read(|db| proposal(c, db, &i))
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("inbox.business_notes", "Review shared business notes").ui_only().owner_only(),
        |c: Ctx, i: ById| async move {
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                Ok(review(&c, &snapshot, &i.id)?.0)
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "inbox.share_business_note", "Share a business note with all approved chats")
            .ui_only()
            .owner_only(),
        |c: Ctx, i: ShareBusinessNote| async move {
            if !i.share_with_all_approved_chats {
                return Err(changed());
            }
            change(&c, &i.connection_id, &i.revision, i.note_id.as_deref(), Some(&i.text))
        },
    );
    s.ops.add(
        Op::new(Effect::Delete, "inbox.forget_business_note", "Forget a business note")
            .ui_only()
            .owner_only(),
        |c: Ctx, i: ForgetBusinessNote| async move {
            change(&c, &i.connection_id, &i.revision, Some(&i.note_id), None)
        },
    );
    s.ops.add(
        Op::write(PROPOSE_BUSINESS_NOTE, "Suggest a business note for owner review")
            .describe(
                "In a direct chat with the owner, suggest one public business fact for a Slack, Discord \
                or Telegram connection you already review. Quote the fact exactly from the owner's latest \
                request. Use connection_id from inbox.threads. This only leaves a draft in Shared business \
                notes for the owner to check. It never shares the note or sends a message.",
            )
            .discover_when(|c| c.read(|db| origin(c, db, None)).is_ok())
            .ready(|c, _| async move { c.read(|db| origin(&c, db, None)) })
            .facts_in(|c, v| async move {
                match preview(&c, v) {
                    Ok((a, key)) => Facts {
                        content: Some(key),
                        object_id: Some(a.id),
                        connector: Some(a.connector),
                        account: a.account.map(|x| x.id),
                        ..Default::default()
                    },
                    Err(e) => Facts { unread: Some(e), ..Default::default() },
                }
            })
            .shows_or(|c, v| async move {
                let i: ProposeBusinessNote = chausar_kernel::op::parse(v)?;
                let (a, _) = c.read(|db| proposal(&c, db, &i))?;
                let account = a.account.ok_or_else(changed)?;
                Ok(vec![
                    Shown::new("Account", format!("{} · {} ({})", a.connector, a.label, account.id)),
                    Shown::new("Suggested business note", i.text),
                    Shown::new(
                        "After your yes",
                        "Only a suggestion is saved. Review it in Shared business notes before sharing it.",
                    ),
                ])
            }),
        |c: Ctx, i: ProposeBusinessNote| async move { propose(&c, i) },
    );
}
