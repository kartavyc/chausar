//! A desktop transcript spans multiple page reads. Check the exact material at
//! both ends, keeping later posts out of the download without blocking writers.

use crate::conversation;
use chausar_kernel::people::{agents::AgentLevel, nothing_here};
use chausar_kernel::{Code, Ctx, Error, Op, Result, Setup};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Deserialize, JsonSchema)]
struct RecordRange {
    conversation_id: String,
    /// Highest message sequence from the opening read. Omit to begin.
    through: Option<i64>,
}

#[derive(Serialize, JsonSchema)]
struct RecordRevision {
    through: i64,
    count: usize,
    revision: String,
}

fn check_access(c: &Ctx, db: &Connection, ws: &str, id: &str) -> Result<()> {
    if !c.k.reader_can_see(db, &c.actor, id)? {
        return Err(nothing_here());
    }
    c.k.check_agent_access(db, &c.actor, ws, id, AgentLevel::Chat)
}

fn revision(c: &Ctx, db: &Connection, input: &RecordRange) -> Result<RecordRevision> {
    let ws = c.workspace()?;
    let id = &input.conversation_id;
    let snapshot = db.unchecked_transaction()?;
    check_access(c, &snapshot, ws, id)?;
    let chat = conversation::in_workspace(&snapshot, ws, id)?;
    if chat.origin.starts_with(crate::queue::openai::member::PREFIX) {
        return Err(nothing_here());
    }
    let through = input.through.unwrap_or(i64::MAX);
    // Modification times can coincide, and a part can change independently
    // of its message. Include the actual stored parts and length-prefix fields.
    let mut digest = Sha256::new();
    let mut add = |bytes: &[u8]| {
        digest.update((bytes.len() as u64).to_le_bytes());
        digest.update(bytes);
    };
    add(ws.as_bytes());
    add(id.as_bytes());
    add(chat.title.as_bytes());
    let mut query = snapshot.prepare_cached(
        "SELECT m.seq, json_array(m.id,m.seq,m.state,m.sender,m.agent_id,m.device_id,m.reply_to,
                 m.pinned,m.created_at,m.edited_at,m.updated_at,m.provider,m.model,p.idx), p.body,
                 CASE WHEN m.sender='person' AND m.device_id GLOB 'author_*' THEN m.device_id END
           FROM messages m LEFT JOIN message_parts p ON p.message_id=m.id
          WHERE m.workspace_id=? AND m.conversation_id=? AND m.seq<=?
          ORDER BY m.seq DESC, p.idx",
    )?;
    let mut rows = query.query(params![ws, id, through])?;
    let mut writers = std::collections::BTreeSet::new();
    let mut previous = None;
    let mut newest = 0;
    let mut count = 0;
    let mut bytes = 0;
    while let Some(row) = rows.next()? {
        if c.cancel.is_cancelled() {
            return Err(Error::new(Code::Cancelled, "Stopped."));
        }
        let seq: i64 = row.get(0)?;
        if previous != Some(seq) {
            previous = Some(seq);
            if let Some(key) = row.get::<_, Option<String>>(3)? {
                writers.insert(key);
            }
            newest = newest.max(seq);
            count += 1;
        }
        for col in [1, 2] {
            let value = match row.get_ref(col)? {
                rusqlite::types::ValueRef::Text(bytes) => bytes,
                rusqlite::types::ValueRef::Null => &[],
                _ => return Err(Error::internal("Invalid message part.")),
            };
            bytes += value.len();
            // Allow room for internal parts omitted by the 16 MiB desktop renderer.
            if count > 20_000 || bytes > 64 * 1024 * 1024 {
                return Err(Error::new(Code::BudgetExceeded, "This conversation is too long to download."));
            }
            add(value);
        }
    }
    // A replacement import can keep the exact message rows but change the
    // available names. Bind only this prefix's writers, never task decisions.
    if !writers.is_empty() && !crate::queue::openai::private_chat(&snapshot, id)? {
        let labels = chausar_server::transfer::chat_authors(c, &snapshot, id)?;
        for key in writers {
            add(&serde_json::to_vec(&labels.get(&key))?);
        }
    }
    Ok(RecordRevision { through: newest, count, revision: hex::encode(digest.finalize()) })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("messages.record_revision", "Check a conversation download").ui_only(),
        |c: Ctx, input: RecordRange| async move {
            if !super::human_reader(&c.actor) {
                return Err(nothing_here());
            }
            chausar_files::blocking(move || {
                let stamp = c.read(|db| revision(&c, db, &input))?;
                let ws = c.workspace()?;
                if !c.k.theirs(&c.actor, Some(ws))?.contains(ws) {
                    return Err(nothing_here());
                }
                c.read(|db| check_access(&c, db, ws, &input.conversation_id))?;
                Ok(stamp)
            })
            .await
        },
    );
}
