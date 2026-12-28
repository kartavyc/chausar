//! Resolve a follow-up from the channel's own assignments and transcript.
use super::*;

pub(in crate::queue) fn target(
    tx: &Tx,
    chat: &Conversation,
    m: &QueuedMessage,
    actor: &Actor,
    mode: SendMode,
) -> Result<Option<Run>> {
    if conversation::limits::channel(chat).is_none()
        || !matches!(actor, Actor::Owner | Actor::Person { .. })
        || !m.to.is_empty()
        || !mentioned(tx, chat, &m.text)?.is_empty()
    {
        return Ok(None);
    }
    if let Some(reply) = &m.reply_to {
        return referenced(tx, chat, reply);
    }
    if mode == SendMode::Queue {
        return Ok(None);
    }
    implicit(tx, chat, &m.text, actor)
}

fn referenced(db: &Connection, chat: &Conversation, id: &str) -> Result<Option<Run>> {
    let m = message::in_workspace(db, &chat.workspace_id, id)?;
    if m.conversation_id != chat.id {
        return Err(Error::not_found("message", id));
    }
    let mut runs = if let Some(agent) = m.sender.agent_id()
        && let Some(run) = &m.run_id
    {
        run::many(
            db,
            "workspace_id=? AND conversation_id=? AND id=? AND agent_id=? AND kind='chat'
             AND parent_run_id IS NULL AND automatic_handoff=0",
            params![chat.workspace_id, chat.id, run, agent],
        )?
    } else {
        let request = match &m.sender {
            Sender::Owner | Sender::Person { .. } => id,
            Sender::Chausar
                if db
                    .prepare_cached("SELECT 1 FROM message_parts WHERE message_id=? AND idx=0 AND item=?")?
                    .exists([id, MARK])? =>
            {
                let Some(original) = m.reply_to.as_deref() else { return Ok(None) };
                original
            }
            _ => return Ok(None),
        };
        let runs = run::many(
            db,
            "workspace_id=?1 AND conversation_id=?2 AND channel_request_id=?3 AND kind='chat'
             AND parent_run_id IS NULL AND automatic_handoff=0 AND EXISTS (
                SELECT 1 FROM run_inputs i WHERE i.run_id=runs.id AND i.kind=?4 AND i.ref=?3
             ) LIMIT 2",
            params![chat.workspace_id, chat.id, request, kind::MESSAGE],
        )?;
        if runs.is_empty() && db.prepare_cached(
            "SELECT 1 FROM channel_route_requests WHERE id=?1 AND workspace_id=?2 AND conversation_id=?3
             UNION ALL SELECT 1 FROM messages m JOIN message_parts p ON p.message_id=m.id
             WHERE m.reply_to=?1 AND m.workspace_id=?2 AND m.conversation_id=?3 AND p.idx=0 AND p.item=?4
             LIMIT 1",
        )?.exists(params![request, chat.workspace_id, chat.id, MARK])? {
            return Err(choose_recipient());
        }
        runs
    };
    if runs.len() > 1 {
        return Err(choose_recipient());
    }
    let Some(run) = runs.pop() else { return Ok(None) };
    if !available(db, chat, std::slice::from_ref(&run.agent_id), None)? || !current_task(db, &run)? {
        return Err(choose_recipient());
    }
    Ok(Some(run))
}

fn choose_recipient() -> Error {
    Error::conflict("Choose a recipient with an @mention.")
}

// If a task has since been reassigned or replaced, its old answer cannot
// silently redirect the follow-up to a different attempt or agent.
fn current_task(db: &Connection, run: &Run) -> Result<bool> {
    let Some(task) = &run.task_id else { return Ok(true) };
    Ok(db
        .prepare_cached("SELECT 1 FROM tasks WHERE id=? AND workspace_id=? AND run_id=? AND agent_id=?")?
        .exists([task, &run.workspace_id, &run.id, &run.agent_id])?)
}

pub(in crate::queue) fn still_current(
    db: &Connection,
    chat: &Conversation,
    m: &QueuedMessage,
) -> Result<bool> {
    let Some(id) = &m.follow_up else { return Ok(true) };
    match run::in_workspace(db, &chat.workspace_id, id) {
        Ok(run) if run.conversation_id == chat.id => current_task(db, &run),
        Ok(_) => Ok(false),
        Err(e) if e.code == Code::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

pub(super) fn implicit(
    db: &Connection,
    chat: &Conversation,
    text: &str,
    actor: &Actor,
) -> Result<Option<Run>> {
    if !continues(text) {
        return Ok(None);
    }
    let mut open = run::many(
        db,
        &format!("workspace_id=? AND conversation_id=? AND state IN {} LIMIT 2", run::OPEN),
        params![chat.workspace_id, chat.id],
    )?;
    if open.len() != 1 {
        return Ok(None);
    }
    let Some(run) = open.pop() else { return Ok(None) };
    if run.kind != RunKind::Chat
        || run.parent_run_id.is_some()
        || !matches!(run.actor, Actor::Owner | Actor::Person { .. })
        || !follows_request(actor, &run)
        || !available(db, chat, std::slice::from_ref(&run.agent_id), None)?
        || !current_task(db, &run)?
    {
        return Ok(None);
    }
    Ok(Some(run))
}

fn continues(text: &str) -> bool {
    let blocks = chausar_kernel::quotation::blocks(text);
    let Some(first) = blocks.iter().find(|b| !b.quoted && !b.text.trim().is_empty()) else { return false };
    let words = first.text.trim_start().to_lowercase();
    [
        "also",
        "instead",
        "actually",
        "please change",
        "change that",
        "correction",
        "please continue",
        "continue",
        "resume",
        "go on",
        "keep going",
        "use that",
        "make it",
        "जारी रखो",
        "जारी रखें",
        "आगे बढ़ो",
        "आगे बढ़ें",
        "इसे बदलो",
        "इसे बदलें",
    ]
    .into_iter()
    .any(|prefix| {
        words.strip_prefix(prefix).is_some_and(|rest| {
            rest.chars()
                .next()
                .is_none_or(|c| c.is_whitespace() || [',', '.', ':', '!', '?', '।'].contains(&c))
        })
    }) || ["yes", "no", "हाँ", "नहीं"].into_iter().any(|prefix| {
        words
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.trim().is_empty() || rest.starts_with([',', '.', '!', '।']))
    })
}
