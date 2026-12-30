//! A linked sender can be discussed only in a human team post. No agent
//! turn, tool, memory text or automatic summary participates in this path.
use super::*;
use crate::message::{self, NewMessage};
use crate::types::{Part, Sender};
use chausar_kernel::team_help::{HelpAnswer, HelpPost, HelpReader, HelpRoom, TeamHelp};
use rusqlite::OptionalExtension;

pub(super) fn register(s: &mut Setup) {
    s.provide(Arc::new(TeamHelp { rooms, post, answer }));
}

fn rooms(c: &Ctx, db: &Connection, scope: &MessagingScope) -> Result<Vec<HelpRoom>> {
    let ws = c.workspace()?;
    if base::workspace(db, ws)?.kind != base::WorkspaceKind::Business {
        return Ok(vec![]);
    }
    let mut out = vec![];
    for (id, link) in links(db, ws)? {
        if scope.seq <= link.after || !link.scopes.contains(&scope.id) || link.notes.is_empty() {
            continue;
        }
        let Ok(chat) = in_workspace(db, ws, &id) else { continue };
        if !chat.agent_ids.contains(&scope.agent_id) {
            continue;
        }
        let Ok(access) = audience(db, &chat, c.k.now()) else { continue };
        let available = notes(db, ws, &id, &access)?;
        if !link.notes.iter().all(|v| available.iter().any(|n| &n.version == v)) {
            continue;
        }
        let Some(agents) = crate::access::chat_readers(db, ws, &id)? else { continue };
        let team = team_access(db, ws, &c.actor, c.k.now())?;
        let mut readers = vec![];
        let mut can_answer = false;
        for p in team.readers {
            let level = c.k.scope_in(db, &p.device_id, ws)?.map(|s| s.least(&agents));
            if level.is_some_and(|l| l < AgentLevel::View) {
                continue;
            }
            can_answer |= p.role == Role::Member
                && level.is_none_or(|l| l >= AgentLevel::Chat)
                && c.k.db().member_can_write_in(db, &p.device_id, ws)?;
            readers.push(HelpReader { device_id: p.device_id, name: p.name, role: p.role });
        }
        if !can_answer {
            continue;
        }
        readers.sort_by(|a, b| a.device_id.cmp(&b.device_id));
        let revision = digest((&id, &chat.title, access, team.revision, &readers, link))?;
        out.push(HelpRoom { id, title: chat.title, readers, pending_invite: team.pending_invite, revision });
    }
    Ok(out)
}

fn post(tx: &Tx, i: HelpPost<'_>) -> Result<()> {
    // The source fixes the post id across retries, including retries after a
    // restart. Neither a different room nor a deleted post can reuse it.
    if let Some(item) = tx
        .query_row("SELECT item FROM message_parts WHERE message_id=? AND idx=0", [i.id], |r| {
            r.get::<_, Option<String>>(0)
        })
        .optional()?
    {
        let m = message::in_workspace(tx, i.workspace, i.id)?;
        if m.conversation_id == i.room
            && item.as_deref() == Some(i.revision)
            && matches!(m.parts.as_slice(), [Part::TeamPost {text,attachments}] if text==i.text && attachments.is_empty())
        {
            return Ok(());
        }
        return Err(changed());
    }
    if tx.prepare_cached("SELECT 1 FROM events WHERE workspace_id=? AND topic='messages' AND kind='created' AND entity_id=?")?
        .exists([i.workspace,i.id])? {
        return Err(changed());
    }
    let part = Part::TeamPost { text: i.text.into(), attachments: vec![] };
    let mut post = NewMessage::new(i.workspace, i.room, &Sender::Owner, vec![part]);
    post.id = Some(i.id.into());
    message::insert(tx, post)?;
    tx.execute("UPDATE message_parts SET item=? WHERE message_id=? AND idx=0", [i.revision, i.id])?;
    Ok(())
}

fn answer(c: &Ctx, db: &Connection, id: &str) -> Result<HelpAnswer> {
    let ws = c.workspace()?;
    let m = message::in_workspace(db, ws, id)?;
    let parent = m.reply_to.as_deref().ok_or_else(changed)?;
    let source = parent.strip_prefix("msg_help_").ok_or_else(changed)?;
    let post = message::in_workspace(db, ws, parent)?;
    if post.sender != Sender::Owner
        || post.conversation_id != m.conversation_id
        || post.seq >= m.seq
        || post.reply_to.is_some()
        || m.run_id.is_some()
        || !message::shareable(db, ws, &m.conversation_id, id, m.updated_at)?
        || !message::shareable(db, ws, &m.conversation_id, parent, post.updated_at)?
    {
        return Err(changed());
    }
    match &m.sender {
        Sender::Owner => {}
        Sender::Person { device_id } if c.k.db().member_can_write_in(db, device_id, ws)? => {
            let actor = Actor::Person { device_id: device_id.clone(), role: Role::Member };
            c.k.check_agent_access(db, &actor, ws, &m.conversation_id, AgentLevel::Chat)?;
        }
        _ => return Err(changed()),
    }
    let [Part::TeamPost { text, attachments }] = m.parts.as_slice() else { return Err(changed()) };
    let [Part::TeamPost { text: original, attachments: files }] = post.parts.as_slice() else {
        return Err(changed());
    };
    if !attachments.is_empty() || !files.is_empty() || text.trim().is_empty() || text.contains("<!--") {
        return Err(changed());
    }
    let receipt: Option<String> =
        db.query_row("SELECT item FROM message_parts WHERE message_id=? AND idx=0", [parent], |r| r.get(0))?;
    let post_revision = digest((receipt.ok_or_else(changed)?, original))?;
    let revision = digest((ws, id, parent, &m.sender, m.updated_at, text, &post_revision))?;
    Ok(HelpAnswer {
        source: source.into(),
        room: m.conversation_id,
        post_revision,
        text: text.clone(),
        revision,
    })
}
