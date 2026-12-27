//! A person waits for a routine from a chat. The chat gets the card an agent's wait would put
//! there, and nothing else happens: no work is started or held, no model is asked, and the routine
//! is only read, so it runs when it would have and reports where it always does.

use crate::conversation::{self, ConversationKind, ConversationState};
use crate::message;
use crate::types::{CardKind, Part};
use chausar_kernel::check_in::{OccurrenceState, RoutineWatch};
use chausar_kernel::{Actor, Code, Ctx, Error, Kernel, NewEvent, Op, Result, Setup, new_id};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RoutineFollow {
    pub conversation_id: String,
    pub routine_id: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RoutineFollowed {
    /// The card in the chat, read with `runs.routine_card`.
    pub card_id: String,
    /// False when this chat was already waiting for the routine, and nothing was added.
    pub added: bool,
}

struct Follow {
    id: String,
    workspace_id: String,
    conversation_id: String,
    mark: i64,
}

/// The times this chat already has a card for, so waiting again means the next one.
fn seen(db: &Connection, chat: &str, routine: &str) -> Result<Vec<String>> {
    let mut q = db.prepare_cached(
        "SELECT occurrence_id FROM routine_follows
         WHERE conversation_id=? AND routine_id=? AND occurrence_id IS NOT NULL",
    )?;
    Ok(q.query_map([chat, routine], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
}

/// A card here that has not come to its end yet: waiting again would only repeat it.
fn pending(
    db: &Connection,
    watch: &RoutineWatch,
    ws: &str,
    chat: &str,
    routine: &str,
    over: bool,
) -> Result<Option<String>> {
    let mut q = db.prepare_cached(
        "SELECT id, occurrence_id FROM routine_follows
         WHERE conversation_id=? AND routine_id=? ORDER BY created_at DESC, id DESC",
    )?;
    let cards = q
        .query_map([chat, routine], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (card, occurrence) in cards {
        let open = match occurrence {
            None => !over,
            Some(o) => (watch.occurrence)(db, ws, routine, &o)?
                .is_some_and(|o| matches!(o.state, OccurrenceState::Running | OccurrenceState::Held)),
        };
        if open {
            return Ok(Some(card));
        }
    }
    Ok(None)
}

fn add(c: &Ctx, i: &RoutineFollow) -> Result<RoutineFollowed> {
    // A person's own choice. Agents wait with `runs.wait`, which holds their work and is judged
    // by what each of them may read.
    if !matches!(c.actor, Actor::Owner | Actor::Person { .. }) {
        return Err(Error::new(Code::Denied, "Only a person can do this."));
    }
    let watch =
        c.k.ext::<RoutineWatch>().ok_or_else(|| Error::invalid("Routines are not available here."))?;
    let ws = c.workspace()?.to_string();
    let routine = i.routine_id.trim();
    c.write(|tx| {
        conversation::channel::writer(tx, c, &ws)?;
        let chat = conversation::in_workspace(tx, &ws, &i.conversation_id)?;
        if chat.kind == ConversationKind::Work || chat.state == ConversationState::Archived {
            return Err(Error::invalid("Choose an open chat to wait in."));
        }
        let info = (watch.routine)(tx, &ws, routine)?.ok_or_else(|| Error::not_found("routine", routine))?;
        if let Some(card_id) = pending(tx, &watch, &ws, &chat.id, routine, info.over)? {
            return Ok(RoutineFollowed { card_id, added: false });
        }
        let occurrence = (watch.follow)(tx, &ws, routine, "", None, &seen(tx, &chat.id, routine)?)?;
        if occurrence.is_none() && info.over {
            return Err(Error::invalid("That routine will not run again.")
                .recovery("Give it a new time or run it now, then wait for it."));
        }
        let id = new_id("rwk");
        tx.execute(
            "INSERT INTO routine_follows(id,workspace_id,conversation_id,routine_id,occurrence_id,mark,created_at)
             VALUES(?,?,?,?,?,?,?)",
            params![id, ws, chat.id, routine, occurrence, info.mark, tx.now],
        )?;
        message::note(tx, &ws, &chat.id, vec![Part::Card { kind: CardKind::Routine, id: id.clone() }])?;
        Ok(RoutineFollowed { card_id: id, added: true })
    })
}

/// Bind each card still waiting for this routine to start to the time it waited for. Safe to
/// repeat: a card that has its time keeps it.
pub(super) fn bind(k: &Kernel, watch: &RoutineWatch, routine: &str) -> Result<()> {
    let unbound = |db: &Connection| -> Result<Vec<Follow>> {
        let mut q = db.prepare_cached(
            "SELECT id, workspace_id, conversation_id, mark FROM routine_follows
             WHERE routine_id=? AND occurrence_id IS NULL ORDER BY created_at, id",
        )?;
        let rows = q.query_map([routine], |r| {
            Ok(Follow { id: r.get(0)?, workspace_id: r.get(1)?, conversation_id: r.get(2)?, mark: r.get(3)? })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    };
    if k.db().read(unbound)?.is_empty() {
        return Ok(());
    }
    k.db().write(|tx| {
        for f in unbound(tx)? {
            let seen = seen(tx, &f.conversation_id, routine)?;
            if let Some(o) = (watch.follow)(tx, &f.workspace_id, routine, "", Some(f.mark), &seen)? {
                tx.execute("UPDATE routine_follows SET occurrence_id=? WHERE id=?", [&o, &f.id])?;
                tx.emit(NewEvent::new(&f.workspace_id, "routine_cards", "bound", &f.id, json!({})))?;
            }
        }
        Ok(())
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("conversations.wait_for_routine", "Wait for a routine in a chat").ui_only().for_team(),
        |c: Ctx, i: RoutineFollow| async move { add(&c, &i) },
    );
}
