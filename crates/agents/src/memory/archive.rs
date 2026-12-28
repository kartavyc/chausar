//! Explicit owner review of past arrangements. Read the same rows and index as
//! ordinary memory so forgetting and expiry need no second cleanup path.
use super::{MemorySource, fts_query, ops::direct_owner, secret};
use crate::agent;
use chausar_kernel::{Code, Ctx, Error, Ms, Op, Setup, enum_col};
use rusqlite::params;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MemoryArchiveSearch {
    query: String,
    /// Omit for shared notes only. A named notebook never includes shared notes.
    agent_id: Option<String>,
    offset: Option<u32>,
}

#[derive(Serialize, JsonSchema)]
struct MemoryArchivePage {
    notes: Vec<EndedMemory>,
    more: bool,
}

#[derive(Serialize, JsonSchema)]
struct EndedMemory {
    id: String,
    text: String,
    subject: Option<String>,
    source: MemorySource,
    created_at: Ms,
    /// Older imports may have no transition history.
    ended_at: Option<Ms>,
    expires_at: Option<Ms>,
}

const PAGE: usize = 20;

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("memory.search_archive", "Search replaced notes").ui_only().owner_only(),
        |c: Ctx, i: MemoryArchiveSearch| async move {
            if !direct_owner(&c) {
                return Err(Error::new(
                    Code::Denied,
                    "Only the owner on this computer can search replaced notes.",
                ));
            }
            let ws = c.workspace()?;
            let invalid =
                || Error::invalid("Enter a few search words without secrets, up to 160 characters.");
            if i.query.chars().count() > 160
                || !i.query.chars().any(char::is_alphanumeric)
                || secret(&i.query)
                || !crate::redact::safe_to_share(&i.query)
            {
                return Err(invalid());
            }
            let query = fts_query(&i.query, true).ok_or_else(invalid)?;
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                if let Some(id) = &i.agent_id {
                    agent::in_workspace(&snapshot, ws, id)?;
                }
                // A correction can change updated_at after supersession. Take the
                // latest replacement event, even if its successor was forgotten.
                let mut q = snapshot.prepare_cached(
                    "SELECT m.id,m.text,m.subject,m.source,m.created_at,m.expires_at,
                        (SELECT t.at FROM transitions t
                         WHERE t.entity_id=m.id AND t.workspace_id=m.workspace_id AND t.machine='memory'
                           AND t.event='supersede' ORDER BY t.id DESC LIMIT 1) AS ended_at
                     FROM memories_fts f JOIN memories m ON m.seq=f.rowid
                     WHERE memories_fts MATCH ?1 AND m.workspace_id=?2 AND m.agent_id IS ?3
                       AND m.state='superseded' AND (m.expires_at IS NULL OR m.expires_at>?4)
                     ORDER BY ended_at DESC,m.seq DESC LIMIT ?5 OFFSET ?6",
                )?;
                let rows = q.query_map(
                    params![query, ws, i.agent_id, c.k.now(), PAGE as i64 + 1, i.offset.unwrap_or(0)],
                    |r| {
                        Ok(EndedMemory {
                            id: r.get("id")?,
                            text: r.get("text")?,
                            subject: r.get("subject")?,
                            source: enum_col(r, "source")?,
                            created_at: r.get("created_at")?,
                            ended_at: r.get("ended_at")?,
                            expires_at: r.get("expires_at")?,
                        })
                    },
                )?;
                let mut notes = rows.collect::<rusqlite::Result<Vec<_>>>()?;
                let more = notes.len() > PAGE;
                notes.truncate(PAGE);
                Ok(MemoryArchivePage { notes, more })
            })
        },
    );
}
