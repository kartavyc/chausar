//! Read positions are private to the reader. Keep the owner's original column for
//! existing workspaces. A teammate starts with no position, even after a move.
use super::{Conversation, ConversationRead, get_for, in_workspace, last_seq, reader};
use chausar_kernel::{Ctx, Error, Op, Result, Setup, Tx};
use rusqlite::{OptionalExtension, params};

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

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("conversations.read", "Mark a conversation read").ui_only().for_team(),
        |c: Ctx, i: ConversationRead| async move { mark(c, i) },
    );
}
