use super::{Message, MessageState, forget_sessions, in_workspace, quotes};
use crate::queue::channel_routing::automatic;
use crate::run::{OPEN, waits::kind};
use crate::types::{Part, Sender};
use chausar_kernel::people::{agents::AgentLevel, nothing_here};
use chausar_kernel::{Actor, Code, Ctx, DONE, Done, Error, NewEvent, Result};
use rusqlite::{Connection, params};
use serde_json::json;

pub(super) fn remove(c: &Ctx, id: &str) -> Result<Done> {
    let ws = c.workspace()?;
    c.write(|tx| {
        match &c.actor {
            Actor::Owner => {
                if let Some(device) = c.authenticated_device() {
                    if !crate::queue::owner_origin::device_is_current(tx, device)? {
                        return Err(nothing_here());
                    }
                } else if c.is_paired() {
                    return Err(nothing_here());
                }
            }
            Actor::Person { device_id, role: chausar_kernel::Role::Member }
                if tx.member_can_write(device_id, ws)? => {}
            _ => return Err(nothing_here()),
        }
        let m = in_workspace(tx, ws, id)?;
        if !c.k.reader_can_see(tx, &c.actor, &m.conversation_id)? {
            return Err(nothing_here());
        }
        c.k.check_agent_access(tx, &c.actor, ws, &m.conversation_id, AgentLevel::Chat)?;
        if c.actor != Actor::Owner && m.sender != Sender::of(&c.actor) {
            return Err(Error::new(Code::Denied, "You can delete only your own messages."));
        }
        if m.state == MessageState::Writing {
            return Err(Error::conflict("That message is still being written. Stop it first."));
        }
        if matches!(m.parts.as_slice(), [Part::ContextReset]) {
            return Err(Error::conflict("The marker keeps earlier messages outside the active chat."));
        }
        if automatic::pending(tx, id)? || in_use(tx, &m)? {
            return Err(Error::conflict(
                "Wait for the replies to finish or stop them before deleting this message.",
            ));
        }

        let agents = crate::access::deletion_agents(tx, &m.conversation_id)?;
        let quoted = quotes::readers(tx, &m)?;
        crate::memory::service::clear_message(tx, ws, id)?;
        crate::conversation::message_sides::remove_for(tx, ws, &m.conversation_id, Some(m.seq))?;
        automatic::remember_removed(tx, id)?;
        if matches!(m.parts.as_slice(), [Part::RoomDigest { .. }]) {
            crate::conversation::room_digest::removing_digest(tx, ws, &m.conversation_id, id)?;
        }
        tx.execute("DELETE FROM messages_fts WHERE rowid=?", [m.seq])?;
        tx.execute("DELETE FROM messages WHERE id=?", [id])?;
        forget_sessions(tx, &m.conversation_id, m.seq)?;
        tx.emit(NewEvent::new(
            ws,
            "messages",
            "deleted",
            id,
            json!({"conversation_id": m.conversation_id, "deleted_agent_ids": agents}),
        ))?;
        quotes::stop_readers(tx, quoted)?;
        Ok(DONE)
    })
}

fn in_use(db: &Connection, m: &Message) -> Result<bool> {
    // Human requests live in run inputs; a completed assistant bubble can also belong to open work.
    Ok(db
        .prepare_cached(&format!(
            "SELECT 1 FROM runs r WHERE r.workspace_id=?1 AND r.conversation_id=?2 AND r.state IN {OPEN}
             AND (r.id=?3 OR r.channel_request_id=?4 OR EXISTS (
                 SELECT 1 FROM run_inputs i WHERE i.run_id=r.id AND i.kind=?5 AND i.ref=?4))"
        ))?
        .exists(params![m.workspace_id, m.conversation_id, m.run_id, m.id, kind::MESSAGE])?)
}
