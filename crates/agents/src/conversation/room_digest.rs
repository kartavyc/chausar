//! Room posts from saved automations. Digests refer to originals by ID and never copy their text.

use super::{ConversationKind, ConversationState, in_workspace};
use crate::message::{self, NewMessage};
use crate::types::{Part, Sender};
use chausar_kernel::{
    Actor, ById, Code, Ctx, Error, HOUR, JobCtx, JobHandler, Ms, NewEvent, NewJob, Op, Outcome, Result,
    Setup, Tx, base, hold,
};
use rusqlite::{OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

const JOB: &str = "agents.room_digest";
const BATCH: usize = 20;

// `m` is the candidate message in both the unread count and the catch-up query.
macro_rules! unread {
    () => {
        "NOT EXISTS (SELECT 1 FROM room_digest_updates u WHERE u.message_id=m.id
           AND u.workspace_id=m.workspace_id AND u.conversation_id=m.conversation_id
           AND (u.due_at IS NOT NULL OR u.digest_id IS NOT NULL))
         AND NOT EXISTS (SELECT 1 FROM message_parts p WHERE p.message_id=m.id AND p.idx=0
           AND p.body->>'$.type'='room_digest' AND p.body->>'$.count_unread'=0)"
    };
}
pub(super) use unread;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PostUpdate {
    conversation_id: String,
    text: String,
    /// Stable event ID when one exists. Otherwise use this automation run and step.
    request_id: Option<String>,
}

#[derive(Serialize, JsonSchema)]
struct UpdateReceipt {
    message_id: String,
}

#[derive(Serialize, JsonSchema)]
struct DigestSender {
    sender_id: String,
    name: String,
    revision: String,
    hours: Option<u32>,
    count_unread: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetDigest {
    conversation_id: String,
    sender_id: String,
    revision: String,
    hours: Option<u32>,
    count_unread: bool,
}

#[derive(Serialize, Deserialize)]
struct Window {
    room: String,
    sender: String,
    at: Ms,
}

fn room(db: &rusqlite::Connection, ws: &str, id: &str) -> Result<super::Conversation> {
    let chat = in_workspace(db, ws, id)?;
    if chat.kind != ConversationKind::Group
        || chat.channel_id.is_some()
        || chat.parent_id.is_some()
        || chat.origin == "history_import"
        || base::workspace(db, ws)?.kind != base::WorkspaceKind::Business
    {
        return Err(Error::not_found("conversation", id));
    }
    Ok(chat)
}

fn post(c: Ctx, i: PostUpdate) -> Result<UpdateReceipt> {
    let Actor::Workflow { workflow_id, run_id, step: Some(step), .. } = &c.actor else {
        return Err(Error::new(Code::Denied, "Only a workflow or routine can post an automated update."));
    };
    if i.text.trim().is_empty() || i.text.contains('\0') || i.text.encode_utf16().count() > 4000 {
        return Err(Error::invalid("Write an update of up to 4,000 characters."));
    }
    if i.request_id.as_ref().is_some_and(|id| id.trim().is_empty() || id.len() > 256) {
        return Err(Error::invalid("Use an update ID of up to 256 bytes."));
    }
    let key = match &i.request_id {
        Some(id) => serde_json::to_vec(&[id])?,
        None => serde_json::to_vec(&[run_id, step])?,
    };
    // Webhook event IDs can contain customer data. Keep only their exact fingerprint.
    let key = hex::encode(Sha256::digest(key));
    let ws = c.workspace()?;
    c.write(|tx| {
        let chat = room(tx, ws, &i.conversation_id)?;
        crate::access::check_caller(tx, ws, &chat.agent_ids)?;
        let prior: Option<Option<String>> = tx.query_row(
            "SELECT message_id FROM room_digest_updates WHERE conversation_id=? AND sender_id=? AND request_key=? AND workspace_id=?",
            params![chat.id, workflow_id, key, ws], |r| r.get(0),
        ).optional()?;
        if let Some(prior) = prior {
            let message_id = prior.ok_or_else(|| Error::conflict("The original update was deleted."))?;
            if matches!(message::parts(tx, &message_id)?.as_slice(),
                [Part::AutomatedUpdate { text, .. }] if text == &i.text)
            {
                return Ok(UpdateReceipt { message_id });
            }
            return Err(Error::conflict("That update ID already belongs to a different update."));
        }
        if chat.state != ConversationState::Open
            || base::workspace(tx, ws)?.state != base::WorkspaceState::Active
        {
            return Err(Error::conflict("Open the team chat before posting an update."));
        }
        // The actor and its saved name come from the workflow engine, never the input.
        let name: String = tx.query_row(
            if workflow_id.starts_with("rtn_") {
                "SELECT title FROM routines WHERE id=? AND workspace_id=?"
            } else {
                "SELECT title FROM workflows WHERE id=? AND workspace_id=?"
            },
            params![workflow_id, ws], |r| r.get(0),
        ).optional()?.ok_or_else(|| Error::conflict("The automation is no longer available."))?;
        tx.execute(
            "INSERT INTO room_digest_senders(workspace_id,conversation_id,sender_id,name) VALUES(?,?,?,?)
             ON CONFLICT(conversation_id,sender_id) DO UPDATE SET name=excluded.name
             WHERE room_digest_senders.workspace_id=excluded.workspace_id",
            params![ws, chat.id, workflow_id, name],
        )?;
        let hours: Option<u32> = tx.query_row(
            "SELECT hours FROM room_digest_senders WHERE conversation_id=? AND sender_id=? AND workspace_id=?",
            params![chat.id, workflow_id, ws], |r| r.get(0),
        )?;
        let due = hours.map(|hours| -> Result<Ms> {
            let pending: Option<Ms> = tx.query_row(
                "SELECT min(due_at) FROM room_digest_updates WHERE conversation_id=? AND sender_id=? AND due_at>? AND workspace_id=?",
                params![chat.id, workflow_id, tx.now, ws], |r| r.get(0),
            )?;
            Ok(pending.unwrap_or(tx.now + Ms::from(hours) * HOUR))
        }).transpose()?;
        let message_id = message::insert(tx, NewMessage::new(ws, &chat.id, &Sender::Chausar,
            vec![Part::AutomatedUpdate { sender_name: name, text: i.text }]))?;
        tx.execute(
            "INSERT INTO room_digest_updates(message_id,workspace_id,conversation_id,sender_id,request_key,due_at)
             VALUES(?,?,?,?,?,?)",
            params![message_id, ws, chat.id, workflow_id, key, due],
        )?;
        if let Some(at) = due {
            schedule(tx, ws, &Window { room: chat.id, sender: workflow_id.clone(), at })?;
        }
        Ok(UpdateReceipt { message_id })
    })
}

fn senders(c: &Ctx, id: &str) -> Result<Vec<DigestSender>> {
    let ws = c.workspace()?;
    c.read(|db| {
        room(db, ws, id)?;
        let mut q = db.prepare_cached(
            "SELECT sender_id,name,revision,hours,count_unread FROM room_digest_senders
             WHERE conversation_id=? AND workspace_id=? ORDER BY name COLLATE NOCASE,sender_id",
        )?;
        Ok(q.query_map([id, ws], |r| {
            Ok(DigestSender {
                sender_id: r.get(0)?,
                name: r.get(1)?,
                revision: r.get(2)?,
                hours: r.get(3)?,
                count_unread: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
    })
}

fn change(c: Ctx, i: SetDigest) -> Result<chausar_kernel::Done> {
    if c.actor != Actor::Owner {
        return Err(Error::new(Code::Denied, "Only the owner can change a room digest."));
    }
    if i.hours.is_some_and(|h| !(1..=720).contains(&h)) {
        return Err(Error::invalid("Choose 1 to 720 hours between digests."));
    }
    let ws = c.workspace()?;
    c.write(|tx| {
        let chat = room(tx, ws, &i.conversation_id)?;
        let revision = chausar_kernel::new_id("revision");
        if chat.state == ConversationState::Archived
            || tx.execute(
                "UPDATE room_digest_senders SET hours=?,count_unread=?,revision=?
             WHERE conversation_id=? AND sender_id=? AND revision=? AND workspace_id=?",
                params![i.hours, i.count_unread, revision, chat.id, i.sender_id, i.revision, ws],
            )? == 0
        {
            return Err(Error::conflict("The room digest changed. Review it and try again."));
        }
        if i.hours.is_none() {
            release(tx, ws, &chat.id, Some(&i.sender_id))?;
        }
        tx.emit(NewEvent::new(ws, "conversations", "updated", &chat.id, json!({})))?;
        Ok(chausar_kernel::DONE)
    })
}

/// The original message immediately returns to ordinary unread handling. Published digests stay intact.
pub(super) fn release(tx: &Tx, ws: &str, chat: &str, sender: Option<&str>) -> Result<()> {
    tx.execute(
        "UPDATE room_digest_updates SET due_at=NULL
         WHERE conversation_id=?1 AND (?2 IS NULL OR sender_id=?2) AND due_at IS NOT NULL AND workspace_id=?3",
        params![chat, sender, ws],
    )?;
    let mut q = tx.prepare_cached(
        "SELECT id FROM jobs WHERE workspace_id=?1 AND kind=?2 AND state IN ('queued','waiting','running','failed')
         AND payload->>'$.room'=?3 AND (?4 IS NULL OR payload->>'$.sender'=?4)",
    )?;
    let jobs: Vec<String> =
        q.query_map(params![ws, JOB, chat, sender], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    for id in jobs {
        tx.cancel_job(&id, "Room digest stopped")?;
    }
    Ok(())
}

fn schedule(tx: &Tx, ws: &str, window: &Window) -> Result<()> {
    let lane = format!("room-digest:{}:{}", window.room, window.sender);
    tx.enqueue(
        NewJob::new(ws, JOB, serde_json::to_value(window)?)
            .at(window.at)
            .dedupe(format!("{lane}:{}", window.at))
            .lane(lane),
    )?;
    Ok(())
}

/// Rebuild missing windows after a restart or when a workspace is woken after import.
pub(crate) fn recover(tx: &Tx, ws: &str) -> Result<()> {
    let mut q = tx.prepare_cached(
        "SELECT DISTINCT conversation_id,sender_id,due_at FROM room_digest_updates
         WHERE workspace_id=? AND due_at IS NOT NULL",
    )?;
    for window in q.query_map([ws], |r| Ok(Window { room: r.get(0)?, sender: r.get(1)?, at: r.get(2)? }))? {
        schedule(tx, ws, &window?)?;
    }
    Ok(())
}

struct Publish;

#[async_trait::async_trait]
impl JobHandler for Publish {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let ws = job.workspace()?;
        let window: Window = serde_json::from_value(job.job.payload.clone())?;
        job.k.db().write(|tx| {
            if window.at > tx.now || hold::is_held(tx, ws)? {
                return Ok(Outcome::Again { at: window.at.max(tx.now) });
            }
            if base::workspace(tx, ws)?.state != base::WorkspaceState::Active {
                return Ok(Outcome::Again { at: tx.now + HOUR });
            }
            let settings: Option<(String, bool)> = tx.query_row(
                "SELECT s.name,s.count_unread FROM room_digest_senders s
                 JOIN conversations c ON c.id=s.conversation_id AND c.workspace_id=s.workspace_id
                 WHERE c.workspace_id=? AND c.id=? AND s.sender_id=? AND s.hours IS NOT NULL
                   AND c.state<>'archived'",
                params![ws, window.room, window.sender], |r| Ok((r.get(0)?, r.get(1)?)),
            ).optional()?;
            let Some((sender_name, count_unread)) = settings else { return Outcome::done() };
            let mut q = tx.prepare_cached(
                "SELECT message_id FROM room_digest_updates
                 WHERE conversation_id=? AND sender_id=? AND due_at=? AND workspace_id=? ORDER BY message_id LIMIT ?",
            )?;
            let ids: Vec<String> = q.query_map(params![window.room, window.sender, window.at, ws, BATCH as i64 + 1], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            if ids.is_empty() {
                return Outcome::done();
            }
            let batch = &ids[..ids.len().min(BATCH)];
            let digest = message::note(tx, ws, &window.room, vec![Part::RoomDigest {
                sender_name, count: batch.len() as u32, count_unread,
            }])?;
            // Membership and the visible digest commit together. Retrying sees only the remaining originals.
            tx.execute(
                "UPDATE room_digest_updates SET due_at=NULL,digest_id=? WHERE message_id IN (SELECT value FROM json_each(?))",
                params![digest, serde_json::to_string(batch)?],
            )?;
            if ids.len() > BATCH { Ok(Outcome::Again { at: tx.now }) } else { Outcome::done() }
        })
    }
}

#[derive(Serialize, JsonSchema)]
struct DigestEntry {
    message_id: String,
    conversation_id: String,
    excerpt: String,
}

fn entries(c: &Ctx, id: &str) -> Result<Vec<DigestEntry>> {
    let ws = c.workspace()?;
    c.read(|db| {
        let digest = message::get(db, id)?;
        if digest.workspace_id != ws || !matches!(digest.parts.as_slice(), [Part::RoomDigest { .. }]) {
            return Err(Error::not_found("message", id));
        }
        let mut q = db.prepare_cached(
            "SELECT m.id,substr(m.text,1,240),length(m.text)>240 FROM room_digest_updates u
             JOIN messages m ON m.id=u.message_id
             WHERE u.digest_id=? AND u.workspace_id=?2 AND m.workspace_id=?2
               AND u.conversation_id=?3 AND m.conversation_id=?3 ORDER BY m.seq LIMIT ?4",
        )?;
        Ok(q.query_map(params![id, ws, digest.conversation_id, BATCH as i64], |r| {
            let mut excerpt: String = r.get(1)?;
            if r.get(2)? {
                excerpt.push('…');
            }
            Ok(DigestEntry {
                message_id: r.get(0)?,
                conversation_id: digest.conversation_id.clone(),
                excerpt,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
    })
}

pub(super) fn register(s: &mut Setup) {
    s.job(JOB, Publish);
    s.ops.add(Op::write("messages.post_automated_update", "Post an automated update to a room")
        .idempotent()
        .describe("Post plain text from a saved workflow or routine to the main chat of a business workspace. This does not ask an agent or trigger another workflow. Use the same request_id for the same source event."),
        |c: Ctx, i: PostUpdate| async move { post(c, i) });
    s.ops.add(
        Op::read("conversations.digest_senders", "See automated senders in a room").ui_only(),
        |c: Ctx, i: ById| async move { senders(&c, &i.id) },
    );
    s.ops.add(
        Op::write("conversations.set_digest", "Change how a room groups automated updates").ui_only(),
        |c: Ctx, i: SetDigest| async move { change(c, i) },
    );
    s.ops.add(
        Op::read("messages.digest_entries", "Read the updates in a room digest").ui_only(),
        |c: Ctx, i: ById| async move { entries(&c, &i.id) },
    );
}
