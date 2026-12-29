//! An owner can close the review, lose the response, or restart the engine.
//! Derive the result from the committed deletion and the actual jobs, without
//! publishing session keys, run inputs, file paths or former chat titles.
use super::*;
use crate::session::{CleanupOutcome, JOB, provider_name};
use chausar_kernel::Ms;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RemovalLookup {
    before: Option<i64>,
    id: Option<String>,
    reviewed: Option<String>,
}

#[derive(Default, Serialize, JsonSchema)]
struct FolderDisposition {
    pending: u32,
    retained: u32,
    removed_or_absent: u32,
    failed: u32,
    retry: Vec<String>,
}

#[derive(Serialize, JsonSchema)]
struct ProviderDisposition {
    provider_id: String,
    provider: String,
    account: Option<String>,
    previous_account: bool,
    outcome: CleanupOutcome,
    requests: u32,
}

#[derive(Serialize, JsonSchema)]
struct RemovedAgent {
    seq: i64,
    name: String,
    at: Ms,
    deleted_chats: Option<u32>,
    kept_chats: Option<u32>,
    stopping: bool,
    folders: FolderDisposition,
    history: Vec<ProviderDisposition>,
}

#[derive(Serialize, JsonSchema)]
struct AgentRemovalStatus {
    removed: Vec<RemovedAgent>,
    before: Option<i64>,
    chat_history: Vec<ProviderDisposition>,
}

fn history(db: &Connection, ws: &str, batch: Option<&str>) -> Result<Vec<ProviderDisposition>> {
    let mut stmt = db.prepare_cached(
        "SELECT payload->>'$.provider_id' AS provider_id,
             CASE state WHEN 'done' THEN coalesce(result->>'$.history','failed')
                  WHEN 'cancelled' THEN 'failed' WHEN 'failed' THEN 'failed' ELSE 'pending' END AS outcome,
             count(*), payload->>'$.destination' AS destination
         FROM jobs WHERE workspace_id=?1 AND kind=?2
           AND (payload->>'$.removal'=?3 OR (?3 IS NULL AND payload->>'$.transcript'=1))
         GROUP BY provider_id,outcome,destination ORDER BY provider_id,outcome,destination",
    )?;
    let mut rows = stmt.query(params![ws, JOB, batch])?;
    let mut out = vec![];
    while let Some(row) = rows.next()? {
        let provider_id: String = row.get(0)?;
        let recorded: Option<String> = row.get(3)?;
        let previous_account =
            recorded.is_none() || recorded != crate::session::destination(db, &provider_id)?;
        // A new sign-in must never be credited with the previous account's result.
        let (provider, account) = if previous_account {
            (provider_id.clone(), None)
        } else {
            let account = if db
                .prepare_cached("SELECT 1 FROM sqlite_master WHERE type='table' AND name='providers'")?
                .exists([])?
            {
                db.query_row(
                    "SELECT account FROM providers WHERE id=?1 AND (workspace_id IS NULL OR workspace_id=?2)",
                    params![provider_id, ws],
                    |r| r.get::<_, Option<String>>(0),
                )
                .optional()?
                .flatten()
            } else {
                None
            };
            (provider_name(db, &provider_id), account)
        };
        out.push(ProviderDisposition {
            provider,
            provider_id,
            account,
            previous_account,
            outcome: chausar_kernel::enum_col(row, "outcome")?,
            requests: row.get(2)?,
        });
    }
    Ok(out)
}

fn folders(db: &Connection, ws: &str, id: &str, seq: i64) -> Result<FolderDisposition> {
    let mut counts = FolderDisposition::default();
    let mut collect = |mut rows: rusqlite::Rows<'_>| -> Result<()> {
        while let Some(row) = rows.next()? {
            let state: String = row.get(1)?;
            match state.as_str() {
                "done" => match row.get::<_, Option<String>>(2)?.as_deref() {
                    Some("removed" | "absent") => counts.removed_or_absent += 1,
                    Some("retained") => counts.retained += 1,
                    _ => counts.failed += 1,
                },
                "failed" => {
                    counts.failed += 1;
                    counts.retry.push(row.get(0)?);
                }
                "cancelled" => counts.failed += 1,
                _ => counts.pending += 1,
            }
        }
        Ok(())
    };
    collect(
        db.prepare_cached(
            "SELECT id,state,result->>'$.folder' FROM jobs
        WHERE workspace_id=? AND kind='kernel.agent_scratch_cleanup' AND payload->>'$.deletion'=?",
        )?
        .query((ws, seq))?,
    )?;
    if db.prepare_cached("SELECT 1 FROM sqlite_master WHERE type='table' AND name='terminals'")?.exists([])? {
        collect(
            db.prepare_cached(
                "SELECT j.id,j.state,j.result->>'$.folder' FROM jobs j JOIN terminals t
            ON t.id=j.payload->>'$.Command.id' WHERE j.kind='files.cleanup' AND j.workspace_id IS NULL
            AND t.workspace_id=? AND t.by=?",
            )?
            .query((ws, format!("agent:{id}")))?,
        )?;
    }
    Ok(counts)
}

fn status(c: &Ctx, lookup: RemovalLookup) -> Result<AgentRemovalStatus> {
    let ws = c.workspace()?;
    if lookup.id.is_some() != lookup.reviewed.is_some() {
        return Err(changed());
    }
    let live = c.k.ext::<Live>();
    let driving = live.as_ref().map(|l| l.driving()).unwrap_or_default();
    let terminals = Terminals::of(&c.k).ok();
    c.read(|db| {
        let db = db.unchecked_transaction()?;
        let mut stmt = db.prepare_cached(
            "SELECT seq,entity_id,at,data->>'$.name',data->>'$.draining_runs',data->>'$.cleanup',
                    data->>'$.deleted_chats',data->>'$.kept_chats'
             FROM events WHERE workspace_id=?1 AND topic='agents' AND kind='deleted'
               AND (?2 IS NULL OR seq<?2)
               AND (?3 IS NULL OR (entity_id=?3 AND data->>'$.removal_revision'=?4))
             ORDER BY seq DESC LIMIT 11",
        )?;
        let mut rows = stmt.query(params![ws, lookup.before, lookup.id, lookup.reviewed])?;
        let mut removed: Vec<RemovedAgent> = Vec::new();
        let mut before = None;
        while let Some(row) = rows.next()? {
            if removed.len() == 10 {
                before = removed.last().map(|r| r.seq);
                break;
            }
            let seq = row.get(0)?;
            let id: String = row.get(1)?;
            let raw = row.get::<_, Option<String>>(4)?.unwrap_or_else(|| "[]".into());
            let runs: Vec<String> = serde_json::from_str(&raw)?;
            let batch: Option<String> = row.get(5)?;
            let stopping =
                runs.iter().any(|r| driving.contains(r) || live.as_ref().is_some_and(|l| l.free.used(r)))
                    || terminals.as_ref().map(|t| t.agent_is_running(ws, &id)).transpose()?.unwrap_or(false);
            let mut folders = folders(&db, ws, &id, seq)?;
            // jobs.retry denies kernel and engine-local jobs to workspace-bound callers.
            if c.bound() {
                folders.retry.clear();
            }
            removed.push(RemovedAgent {
                seq,
                name: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                at: row.get(2)?,
                deleted_chats: row.get(6)?,
                kept_chats: row.get(7)?,
                stopping,
                folders,
                history: match batch.as_deref() {
                    Some(key) => history(&db, ws, Some(key))?,
                    None => vec![],
                },
            });
        }
        let chat_history =
            if lookup.id.is_none() && lookup.before.is_none() { history(&db, ws, None)? } else { vec![] };
        Ok(AgentRemovalStatus { removed, before, chat_history })
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("agents.removal_status", "Check deletion details").ui_only().owner_only(),
        |c: Ctx, i: RemovalLookup| async move { status(&c, i) },
    );
}
