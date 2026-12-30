//! Local owner opt-in. Keep only selected note versions and opaque review
//! grants. No message, source excerpt or memory text travels with the link.
mod help;
use super::*;
use chausar_kernel::kernel::{MessagingScope, MessagingScopes};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default, Serialize, Deserialize)]
struct Selection {
    after: i64,
    notes: BTreeSet<String>,
    scopes: BTreeSet<String>,
}

type Links = BTreeMap<String, Selection>;

#[derive(Serialize, JsonSchema)]
struct MessagingNote {
    version: String,
    text: String,
}

#[derive(Serialize, JsonSchema)]
struct MessagingMemory {
    revision: String,
    notes: Vec<MessagingNote>,
    scopes: Vec<MessagingScope>,
    selected_notes: Vec<String>,
    selected_scopes: Vec<String>,
    needs_review: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SaveMessagingMemory {
    id: String,
    revision: String,
    notes: BTreeSet<String>,
    scopes: BTreeSet<String>,
}

fn key(ws: &str) -> String {
    format!("account:messaging_memory:{ws}")
}

fn links(db: &Connection, ws: &str) -> Result<Links> {
    Ok(base::setting(db, &key(ws))?.map(serde_json::from_value).transpose()?.unwrap_or_default())
}

fn notes(db: &Connection, ws: &str, room: &str, audience: &str) -> Result<Vec<MessagingNote>> {
    // Source-linked memories are deliberately ineligible, even for the owner.
    let mut q = db.prepare_cached(
        "SELECT revision,text FROM channel_memories WHERE workspace_id=? AND conversation_id=? AND audience=?
         AND source_id IS NULL AND source_updated_at IS NULL ORDER BY updated_at DESC,revision DESC LIMIT 32",
    )?;
    Ok(q.query_map(params![ws, room, audience], |r| {
        Ok(MessagingNote { version: r.get(0)?, text: r.get(1)? })
    })?
    .collect::<rusqlite::Result<_>>()?)
}

fn review(c: &Ctx, db: &Connection, room: &str, saved: &Links) -> Result<MessagingMemory> {
    if !c.is_host_owner() || c.approval().is_some() || c.model_request().is_some() {
        return Err(nothing_here());
    }
    let ws = c.workspace()?;
    let access = current(c, db, room, c.k.now(), Scope::Channel)?;
    let chat = in_workspace(db, ws, room)?;
    let notes = notes(db, ws, room, &access.audience)?;
    let lookup = c.k.ext::<MessagingScopes>().ok_or_else(nothing_here)?;
    let mut scopes = lookup.0(c, db, None)?;
    scopes.retain(|s| chat.agent_ids.contains(&s.agent_id));
    scopes.sort_by(|a, b| {
        (&a.channel, &a.account, &a.thread, &a.sender, &a.id)
            .cmp(&(&b.channel, &b.account, &b.thread, &b.sender, &b.id))
    });
    let selection = saved.get(room);
    // An old, empty editor cannot recreate a link that was later removed.
    let last_change: i64 = db.query_row(
        "SELECT coalesce(max(seq),0) FROM events WHERE workspace_id=? AND entity_id=?
         AND topic='conversations' AND data->>'$.messaging_memory_changed'=1",
        params![ws, room],
        |r| r.get(0),
    )?;
    let revision = digest((access.revision, &notes, &scopes, selection, last_change))?;
    let selected_notes: Vec<_> = notes
        .iter()
        .filter(|n| selection.is_some_and(|s| s.notes.contains(&n.version)))
        .map(|n| n.version.clone())
        .collect();
    let selected_scopes: Vec<_> = scopes
        .iter()
        .filter(|r| selection.is_some_and(|s| s.scopes.contains(&r.id)))
        .map(|r| r.id.clone())
        .collect();
    let needs_review = selection
        .is_some_and(|s| s.notes.len() != selected_notes.len() || s.scopes.len() != selected_scopes.len());
    Ok(MessagingMemory { revision, notes, scopes, selected_notes, selected_scopes, needs_review })
}

fn save(c: &Ctx, i: SaveMessagingMemory) -> Result<MessagingMemory> {
    let ws = c.workspace()?;
    c.write(|tx| {
        let mut saved = links(tx, ws)?;
        let before = review(c, tx, &i.id, &saved)?;
        if before.revision != i.revision
            || i.notes.is_empty() != i.scopes.is_empty()
            || i.notes.len() > 8
            || i.scopes.len() > 32
            || !i.notes.iter().all(|v| before.notes.iter().any(|n| &n.version == v))
            || !i.scopes.iter().all(|v| before.scopes.iter().any(|s| &s.id == v))
        {
            return Err(changed());
        }
        let businesses: BTreeSet<_> =
            before.scopes.iter().filter(|s| i.scopes.contains(&s.id)).map(|s| &s.business).collect();
        if businesses.len() > 1 {
            return Err(Error::invalid("Choose conversations for one business at a time."));
        }
        let after = tx.emit(NewEvent::new(
            ws,
            "conversations",
            "updated",
            &i.id,
            json!({"messaging_memory_changed":true}),
        ))?;
        if i.notes.is_empty() {
            saved.remove(&i.id);
        } else {
            saved.insert(i.id.clone(), Selection { after, notes: i.notes, scopes: i.scopes });
        }
        tx.execute(
            "INSERT INTO settings(key,value,updated_at) VALUES(?,?,?)
             ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_at=excluded.updated_at",
            params![key(ws), serde_json::to_string(&saved)?, tx.now],
        )?;
        review(c, tx, &i.id, &saved)
    })
}

pub(super) fn register(s: &mut Setup) {
    help::register(s);
    s.ops.add(
        Op::read("conversations.messaging_memory", "Review memories for messaging apps")
            .ui_only()
            .owner_only(),
        |c: Ctx, i: ById| async move {
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                review(&c, &snapshot, &i.id, &links(&snapshot, c.workspace()?)?)
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "conversations.save_messaging_memory", "Choose memories for messaging apps")
            .ui_only()
            .owner_only(),
        |c: Ctx, i: SaveMessagingMemory| async move { save(&c, i) },
    );
}

pub(super) fn recall(ctx: &Ctx, db: &Tx, run: &Run) -> Result<Vec<String>> {
    let ws = &run.workspace_id;
    if run.parent_run_id.is_some()
        || run.root_run_id != run.id
        || run.tools.as_deref() != Some(&[])
        || !matches!(&run.actor,Actor::Workflow { workflow_id,.. } if workflow_id.starts_with("inbox."))
        || ctx.workspace()? != ws
    {
        return Ok(vec![]);
    }
    let Some(lookup) = ctx.k.ext::<MessagingScopes>() else { return Ok(vec![]) };
    let saved = links(db, ws)?;
    let Some(key): Option<String> =
        db.query_row("SELECT key FROM runs WHERE workspace_id=? AND id=?", params![ws, run.id], |r| {
            r.get(0)
        })?
    else {
        return Ok(vec![]);
    };
    let mut routes = lookup.0(ctx, db, Some((&run.actor, &key)))?;
    if routes.len() != 1 {
        return Ok(vec![]);
    }
    let scope = routes.remove(0);
    if scope.agent_id != run.agent_id || !crate::memory::provider::allows_recall(ctx, db, &run.agent_id)? {
        return Ok(vec![]);
    }
    let agent = crate::agent::in_workspace(db, ws, &run.agent_id)?;
    if !crate::toolbox::profile_allows(&agent.profile.tools, "memory.search") {
        return Ok(vec![]);
    }
    let mut left = crate::memory::chat_recall_chars(db, ws)?.min(4096);
    let mut out = Vec::new();
    let mut include = |note: &str| {
        let text = crate::mark::untrusted("approved business facts for this review only", note);
        let size = text.chars().count() + 2;
        if size <= left && out.len() < 8 && !out.contains(&text) {
            left -= size;
            out.push(text);
        }
    };
    // Preserve the narrower team selections first. Both sources share the
    // same recall allowance and dispatch guard.
    for (room, selection) in saved {
        if scope.seq <= selection.after || !selection.scopes.contains(&scope.id) {
            continue;
        }
        let Ok(chat) = in_workspace(db, ws, &room) else { continue };
        if !chat.agent_ids.contains(&run.agent_id) {
            continue;
        }
        let Ok(access) = audience(db, &chat, db.now) else { continue };
        for n in notes(db, ws, &room, &access)? {
            if !selection.notes.contains(&n.version) {
                continue;
            }
            include(&n.text);
        }
    }
    for note in &scope.business_notes {
        include(note);
    }
    Ok(out)
}
