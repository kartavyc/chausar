//! Read positions are private to the reader. Keep the owner's original column for
//! existing workspaces. A teammate starts with no position, even after a move.
use super::{
    Conversation, ConversationKind, ConversationRead, ConversationState, get_for, in_workspace,
    in_workspace_for, last_seq, read_params, reader,
};
use crate::message::sender;
use crate::types::Sender;
use chausar_kernel::{Actor, ById, Ctx, Error, Ms, Op, Result, Setup, Tx};
use rusqlite::{OptionalExtension, params};
use schemars::JsonSchema;
use serde::Serialize;

pub(super) fn save(tx: &Tx, id: &str, device: Option<&str>, upto: i64, advance_only: bool) -> Result<()> {
    if let Some(device) = device {
        tx.execute(
            "INSERT INTO conversation_reads(conversation_id, device_id, read_upto) VALUES(?1, ?2, ?3)
             ON CONFLICT(conversation_id, device_id) DO UPDATE SET read_upto=excluded.read_upto
             WHERE NOT ?4 OR excluded.read_upto>conversation_reads.read_upto",
            params![id, device, upto, advance_only],
        )?;
    } else {
        tx.execute(
            "UPDATE conversations SET read_upto=?1 WHERE id=?2 AND (NOT ?3 OR read_upto<?1)",
            params![upto, id, advance_only],
        )?;
    }
    // A workspace event would announce which conversation this person opened.
    // The operation returns the new count directly to the requesting client.
    Ok(())
}

fn mark(c: Ctx, i: ConversationRead) -> Result<Conversation> {
    let ws = c.workspace()?;
    if i.advance_only && (i.unread || i.message_id.is_none()) {
        return Err(Error::invalid("Choose the last message you read before advancing the read position."));
    }
    c.write(|tx| {
        in_workspace(tx, ws, &i.id)?;
        let device = reader(&c, tx)?;
        let seq = match &i.message_id {
            Some(m) => tx
                .query_row(
                    "SELECT seq FROM messages WHERE id=? AND conversation_id=? AND workspace_id=?",
                    params![m, i.id, ws],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or_else(|| Error::not_found("message", m))?,
            None => last_seq(tx, &i.id)?,
        };
        save(
            tx,
            &i.id,
            device.as_ref().map(|r| r.cursor.as_str()),
            if i.unread { (seq - 1).max(0) } else { seq },
            i.advance_only,
        )?;
        get_for(tx, &i.id, device.as_ref())
    })
}

#[derive(Serialize, JsonSchema)]
struct UnreadPoint {
    id: String,
    sender: Sender,
    at: Ms,
    team_post: bool,
}

#[derive(Serialize, JsonSchema)]
struct GroupCatchUp {
    /// Includes messages beyond the bounded navigation list.
    total: u32,
    /// Oldest first, starting at the reader's own first unseen message.
    points: Vec<UnreadPoint>,
}

/// Take one snapshot before the view can advance this person's cursor.
/// Do not send message bodies, other readers' positions, or a read event.
fn catch_up(c: &Ctx, id: &str) -> Result<GroupCatchUp> {
    let ws = c.workspace()?;
    if !matches!(c.actor, Actor::Owner | Actor::Person { .. }) {
        return Err(Error::not_found("conversation", id));
    }
    c.read(|db| {
        let snapshot = db.unchecked_transaction()?;
        let who = reader(c, &snapshot)?;
        let chat = in_workspace_for(&snapshot, ws, id, who.as_ref())?;
        if chat.kind != ConversationKind::Group || chat.state == ConversationState::Archived {
            return Err(Error::not_found("conversation", id));
        }
        let (cursor, devices) = read_params(who.as_ref())?;
        // Keep the same-device and linked-device exclusions in conversation::SELECT.
        let mut q = snapshot.prepare_cached(concat!(
            "SELECT m.id,m.sender,m.agent_id,m.device_id,m.created_at,
                EXISTS(SELECT 1 FROM message_parts p WHERE p.message_id=m.id AND p.idx=0
                 AND json_extract(p.body,'$.type')='team_post')
             FROM conversations c JOIN messages m ON m.conversation_id=c.id AND m.workspace_id=c.workspace_id
             LEFT JOIN conversation_reads person ON person.conversation_id=c.id AND person.device_id=?1
             WHERE c.id=?3 AND c.workspace_id=?4
              AND m.seq>CASE WHEN ?1 IS NULL THEN c.read_upto ELSE coalesce(person.read_upto,0) END
              AND CASE WHEN ?1 IS NULL THEN m.sender<>'owner'
                ELSE m.sender<>'person' OR m.device_id IS NULL OR m.device_id NOT IN (SELECT value FROM json_each(?2)) END
              AND ", super::room_digest::unread!(), "
             ORDER BY m.seq LIMIT 200",
        ))?;
        let points = q.query_map(params![cursor, devices, id, ws], |r| {
            Ok(UnreadPoint {
                id: r.get(0)?,
                sender: sender(&r.get::<_, String>(1)?, r.get(2)?, r.get(3)?),
                at: r.get(4)?,
                team_post: r.get(5)?,
            })
        })?.collect::<rusqlite::Result<_>>()?;
        Ok(GroupCatchUp { total: chat.unread, points })
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("conversations.catch_up", "Find new messages in a group chat")
            .describe("The first 200 unseen messages for this reader, oldest first. Returns only navigation details without changing the read position.")
            .ui_only(),
        |c: Ctx, i: ById| async move { catch_up(&c, &i.id) },
    );
    s.ops.add(
        Op::write("conversations.read", "Mark a conversation read").ui_only().for_team(),
        |c: Ctx, i: ConversationRead| async move { mark(c, i) },
    );
}
