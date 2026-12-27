//! Owner-reviewed copies of native chat text. The service is write-only from Chausar's point of
//! view. Local memories, summaries and model prompts do not use it.

mod selection;
mod transport;
mod work;

use chausar_kernel::{Actor, Code, Ctx, Effect, Error, Facts, NewEvent, Op, Result, Setup, Tx, new_id};
use rusqlite::{Connection, OptionalExtension, Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

const SHARE: &str = "memory.service_share";
const CLEAR: &str = "memory.service_clear";
const REVOKE: &str = "memory.service_revoke";

chausar_kernel::machine! {
    MemoryShare: "conversation_memory_share" on "conversation_memory_shares";
    states ShareState {
        Queued = "queued" ("The reviewed text is waiting to be sent."),
        Sent = "sent" ("The service confirmed the copy."),
        Stopped = "stopped" final ("The copy was stopped before it was sent."),
        Uncertain = "uncertain" ("The service did not confirm whether it stored a copy."),
        Purging = "purging" ("The service is being asked to remove the copy."),
        Purged = "purged" final ("The service confirmed removal."),
        PurgeUncertain = "purge_uncertain" final ("The service did not confirm removal."),
    }
    events ShareEvent {
        Deliver = "deliver", Stop = "stop", LoseTrack = "lose_track",
        Revoke = "revoke", Purge = "purge", LosePurge = "lose_purge",
    }
    Queued: Deliver => Sent, Stop => Stopped, LoseTrack => Uncertain, Revoke => Purging;
    Sent: Revoke => Purging;
    Uncertain: Revoke => Purging;
    Purging: Purge => Purged, LosePurge => PurgeUncertain;
}

#[derive(Deserialize, JsonSchema)]
#[schemars(rename = "MemoryServiceById")]
struct ById {
    id: String,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(rename = "MemoryServiceHistory")]
struct History {
    conversation_id: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(rename = "MemoryServiceSelection")]
struct Selection {
    id: String,
    origin: String,
    message_ids: Vec<String>,
}

#[derive(Deserialize, JsonSchema)]
#[schemars(rename = "MemoryServiceApproval")]
struct Approval {
    #[serde(flatten)]
    selection: Selection,
    reviewed: String,
}

#[derive(Serialize, JsonSchema)]
#[schemars(rename = "MemoryServiceReview")]
struct Review {
    destination: String,
    reviewed: String,
    turns: Vec<selection::Choice>,
}

#[derive(Serialize, JsonSchema)]
#[schemars(rename = "MemoryServiceShare")]
struct Share {
    id: String,
    destination: String,
    state: ShareState,
    job_state: Option<String>,
}

struct Copy {
    share: Share,
    workspace_id: String,
    conversation_id: String,
    agent_id: String,
    origin: String,
    message_ids: Vec<String>,
    content_hash: String,
    job_id: Option<String>,
}

const RECORD: &str = "SELECT s.*, j.state AS job_state FROM conversation_memory_shares s
                      LEFT JOIN jobs j ON j.id=s.job_id";

fn load(r: &Row) -> rusqlite::Result<Copy> {
    let origin: String = r.get("destination")?;
    Ok(Copy {
        share: Share {
            id: r.get("id")?,
            destination: transport::collection(&origin),
            state: chausar_kernel::db::enum_col(r, "state")?,
            job_state: r.get("job_state")?,
        },
        workspace_id: r.get("workspace_id")?,
        conversation_id: r.get("conversation_id")?,
        agent_id: r.get("agent_id")?,
        message_ids: chausar_kernel::db::json_col(r, "message_ids")?,
        content_hash: r.get("content_hash")?,
        job_id: r.get("job_id")?,
        origin,
    })
}

fn get(db: &Connection, ws: &str, id: &str) -> Result<Option<Copy>> {
    Ok(db
        .prepare_cached(&format!("{RECORD} WHERE s.workspace_id=? AND s.id=?"))?
        .query_row(params![ws, id], load)
        .optional()?)
}

fn known(db: &Connection, ws: &str, id: &str) -> Result<Copy> {
    get(db, ws, id)?.ok_or_else(|| Error::not_found("memory service copy", id))
}

fn owner(c: &Ctx) -> Result<&str> {
    if c.actor != Actor::Owner || c.approval().is_some() || c.model_request().is_some() {
        return Err(Error::new(Code::Denied, "Only the owner can review or change memory service copies."));
    }
    c.workspace()
}

fn changed() -> Error {
    Error::conflict("The destination or selected turns changed. Review them again.")
}

fn selection(
    c: &Ctx,
    db: &Connection,
    ws: &str,
    origin: &str,
    i: &Selection,
) -> Result<(String, String, Review)> {
    let agent = selection::chat_agent(db, ws, &i.id)?.ok_or_else(changed)?;
    let turns =
        selection::selection(db, c.k.vault(), ws, &i.id, &agent, &i.message_ids)?.ok_or_else(changed)?;
    let content_hash = selection::hash(&turns)?;
    // Clearing or revoking invalidates any review already open on another screen.
    let epoch: i64 = db.query_row(
        "SELECT coalesce(max(seq),0) FROM events WHERE workspace_id=?1 AND entity_id=?2
         AND topic='conversations' AND kind='memory_service_cleared'",
        params![ws, i.id],
        |r| r.get(0),
    )?;
    let destination = transport::collection(origin);
    let reviewed = selection::hash(&(ws, &i.id, &agent, &destination, &content_hash, epoch))?;
    Ok((agent, content_hash, Review { destination, reviewed, turns }))
}

fn approve(c: &Ctx, ws: &str, i: Approval) -> Result<Share> {
    let origin = transport::destination(&i.selection.origin, c.is_host_owner())?;
    let chat = &i.selection.id;
    c.write(|tx| {
        let (agent, content_hash, review) = selection(c, tx, ws, &origin, &i.selection)?;
        if i.reviewed != review.reviewed {
            return Err(changed());
        }
        let old = tx.query_row(
            "SELECT id FROM conversation_memory_shares WHERE workspace_id=? AND conversation_id=? AND review_hash=?",
            params![ws, chat, review.reviewed], |r| r.get::<_, String>(0),
        ).optional()?;
        if let Some(id) = old {
            return Ok(known(tx, ws, &id)?.share);
        }
        let id = new_id("mshare");
        tx.execute(
            "INSERT INTO conversation_memory_shares
             (id,workspace_id,conversation_id,agent_id,destination,message_ids,content_hash,review_hash,state,created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,'queued',?9,?9)",
            params![id, ws, chat, agent, origin, serde_json::to_string(&i.selection.message_ids)?, content_hash, review.reviewed, tx.now],
        )?;
        work::enqueue(tx, ws, &id, false)?;
        Ok(known(tx, ws, &id)?.share)
    })
}

fn invalidate_review(tx: &Tx, ws: &str, chat: &str) -> Result<()> {
    tx.emit(NewEvent::new(ws, "conversations", "memory_service_cleared", chat, json!({})))?;
    Ok(())
}

fn revoke(tx: &Tx, ws: &str, row: Copy) -> Result<()> {
    let id = &row.share.id;
    match row.share.state {
        ShareState::Queued => {
            // Stop a known unsent copy even as a worker is preparing its request. If the receipt
            // already began, the purge will run behind the send and close that exact resource.
            if matches!(row.share.job_state.as_deref(), Some("queued" | "waiting"))
                && let Some(job) = &row.job_id
            {
                tx.cancel_job(job, "The memory service copy was revoked.")?;
            }
            if !tx.prepare_cached(
                "SELECT 1 FROM receipts WHERE workspace_id=? AND key=? AND state IN ('sending','uncertain','confirmed')",
            )?.exists(params![ws, work::key(id, false)])? {
                tx.advance::<MemoryShare>(id, ShareEvent::Stop, None)?;
                return Ok(());
            }
            tx.advance::<MemoryShare>(id, ShareEvent::Revoke, None)?;
            work::enqueue(tx, ws, id, true)
        }
        ShareState::Sent | ShareState::Uncertain => {
            tx.advance::<MemoryShare>(id, ShareEvent::Revoke, None)?;
            work::enqueue(tx, ws, id, true)
        }
        ShareState::Purging => work::retry(tx, &row),
        _ => Ok(()),
    }
}

fn cleanup(tx: &Tx, ws: &str, subject: &str, predicate: &str) -> Result<()> {
    let sql = format!(
        "{RECORD} WHERE s.workspace_id=?1 AND s.state IN ('queued','sent','uncertain','purging') AND {predicate}"
    );
    let mut q = tx.prepare_cached(&sql)?;
    let rows = q.query_map(params![ws, subject], load)?.collect::<rusqlite::Result<Vec<_>>>()?;
    for row in rows {
        revoke(tx, ws, row)?;
    }
    Ok(())
}

pub(crate) fn clear_conversation(tx: &Tx, ws: &str, chat: &str) -> Result<()> {
    cleanup(tx, ws, chat, "s.conversation_id=?2")
}

pub(crate) fn clear_agent(tx: &Tx, ws: &str, agent: &str) -> Result<()> {
    cleanup(tx, ws, agent, "s.agent_id=?2")
}

/// The deletion review binds the exact copies and destinations affected by cleanup.
pub(crate) fn cleanup_targets(db: &Connection, id: &str, for_agent: bool) -> Result<Vec<(String, String)>> {
    let column = if for_agent { "agent_id" } else { "conversation_id" };
    let mut q = db.prepare_cached(&format!(
        "SELECT id,destination FROM conversation_memory_shares WHERE {column}=?
         AND state IN ('queued','sent','uncertain','purging') ORDER BY id",
    ))?;
    Ok(q.query_map([id], |r| {
        let origin: String = r.get(1)?;
        Ok((r.get(0)?, transport::collection(&origin)))
    })?
    .collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn clear_message(tx: &Tx, ws: &str, message: &str) -> Result<()> {
    cleanup(
        tx,
        ws,
        message,
        "s.conversation_id=(SELECT conversation_id FROM messages WHERE id=?2)
         AND EXISTS (SELECT 1 FROM json_each(s.message_ids) ids WHERE ids.value=?2)",
    )
}

pub(super) fn register(s: &mut Setup) {
    s.machine::<MemoryShare>();
    s.job(work::JOB, work::Deliver);
    s.ops.add(
        Op::read("memory.service_turns", "Find chat turns eligible for memory sharing")
            .ui_only()
            .owner_only(),
        |c: Ctx, i: selection::PageRequest| async move { selection::page(&c, owner(&c)?, i) },
    );
    s.ops.add(
        Op::read("memory.service_review", "Review text and destination for memory sharing")
            .ui_only()
            .owner_only(),
        |c: Ctx, i: Selection| async move {
            let ws = owner(&c)?;
            let origin = transport::destination(&i.origin, c.is_host_owner())?;
            c.read(|db| Ok(selection(&c, db, ws, &origin, &i)?.2))
        },
    );
    s.ops.add(
        Op::new(Effect::Send, SHARE, "Send reviewed chat text to a memory service")
            .ui_only()
            .owner_only()
            .facts(|v| Facts {
                recipient: v["origin"].as_str().map(str::to_string),
                object_id: v["id"].as_str().map(str::to_string),
                content: v["reviewed"].as_str().map(str::to_string),
                ..Facts::default()
            }),
        |c: Ctx, i: Approval| async move { approve(&c, owner(&c)?, i) },
    );
    s.ops.add(
        Op::read("memory.service_copies", "See memory service copies").ui_only().owner_only(),
        |c: Ctx, i: History| async move {
            let ws = owner(&c)?;
            c.read(|db| {
                let mut q = db.prepare_cached(&format!(
                    "{RECORD} WHERE s.workspace_id=?1
                    AND (?2 IS NULL OR s.conversation_id=?2) ORDER BY s.created_at DESC,s.id DESC LIMIT 100"
                ))?;
                Ok(q.query_map(params![ws, i.conversation_id], |r| load(r).map(|c| c.share))?
                    .collect::<rusqlite::Result<Vec<_>>>()?)
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Send, "memory.service_retry", "Retry a memory service request")
            .ui_only()
            .owner_only(),
        |c: Ctx, i: ById| async move {
            let ws = owner(&c)?;
            c.write(|tx| {
                work::retry(tx, &known(tx, ws, &i.id)?)?;
                Ok(known(tx, ws, &i.id)?.share)
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Send, REVOKE, "Remove a memory service copy").ui_only().owner_only(),
        |c: Ctx, i: ById| async move {
            let ws = owner(&c)?;
            c.write(|tx| {
                let row = known(tx, ws, &i.id)?;
                if matches!(row.share.state, ShareState::Queued | ShareState::Sent | ShareState::Uncertain) {
                    invalidate_review(tx, ws, &row.conversation_id)?;
                }
                revoke(tx, ws, row)?;
                Ok(known(tx, ws, &i.id)?.share)
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Send, CLEAR, "Clear memory service copies for a chat").ui_only().owner_only(),
        |c: Ctx, i: ById| async move {
            let ws = owner(&c)?;
            c.write(|tx| {
                crate::conversation::in_workspace(tx, ws, &i.id)?;
                clear_conversation(tx, ws, &i.id)?;
                invalidate_review(tx, ws, &i.id)?;
                Ok(chausar_kernel::DONE)
            })
        },
    );
}
