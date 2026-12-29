//! Cursor timestamps are local observations of the Gmail history stream.
//! Do not expose tokens, addresses or provider history ids to the UI.
use super::Pass;
use crate::{connector::Batch, inbox::ingest::Filed};
use chausar_kernel::{Actor, ById, Code, Ctx, Effect, Empty, Error, Ms, Op, Result, Setup};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Value;

#[derive(Serialize, JsonSchema)]
struct GmailSyncStatus {
    connection_id: String,
    checked_at: Option<Ms>,
    gap_at: Option<Ms>,
    delayed: bool,
    unavailable: i64,
    unavailable_at: Option<Ms>,
    retry_at: Option<Ms>,
}

fn status(ctx: &Ctx) -> Result<Vec<GmailSyncStatus>> {
    if !matches!(ctx.actor, Actor::Owner) {
        return Err(Error::new(Code::Denied, "Only the owner can check Gmail sync."));
    }
    let ws = ctx.workspace()?;
    let now = ctx.k.now();
    ctx.read(|db| {
        let mut query = db.prepare(
            "SELECT id, json_extract(cursor,'$.checked_at'), json_extract(cursor,'$.gap_at'),
                    json_extract(config,'$.poll_seconds'), coalesce(json_extract(cursor,'$.unavailable'),0),
                    json_extract(cursor,'$.unavailable_at'), json_extract(cursor,'$.retry_at')
             FROM connections WHERE workspace_id=? AND connector='gmail' AND state<>'removed'
               AND account IS NOT NULL ORDER BY created_at DESC",
        )?;
        let rows = query.query_map([ws], |r| {
            let checked_at = r.get::<_, Option<Ms>>(1)?;
            let seconds = r
                .get::<_, i64>(3)
                .ok()
                .or_else(|| r.get::<_, String>(3).ok()?.parse().ok())
                .unwrap_or(super::DEFAULT_EVERY);
            let tolerance = seconds.saturating_mul(3).max(300).saturating_mul(1000);
            Ok(GmailSyncStatus {
                connection_id: r.get(0)?,
                checked_at,
                unavailable: r.get(4)?,
                unavailable_at: r.get(5)?,
                retry_at: r.get::<_, Option<Ms>>(6)?.filter(|at| *at > now),
                gap_at: r.get(2)?,
                delayed: checked_at.is_some_and(|t| now.saturating_sub(t) > tolerance),
            })
        })?;
        Ok(rows.collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?)
    })
}

/// Only counts from this page. The last complete check and any expired history
/// remain visible even when more pages are still being collected.
#[derive(Serialize, JsonSchema)]
pub(super) struct GmailCheck {
    connection_id: String,
    checked_at: Option<Ms>,
    gap_at: Option<Ms>,
    new_messages: usize,
    duplicates: usize,
    unavailable: i64,
    more: bool,
    started: bool,
}

pub(super) fn report(id: &str, before: Option<&Value>, batch: &Batch, filed: &Filed) -> GmailCheck {
    let old = before.unwrap_or(&Value::Null);
    let next = batch.cursor.as_ref().unwrap_or(&Value::Null);
    GmailCheck {
        connection_id: id.into(),
        checked_at: next["checked_at"].as_i64(),
        gap_at: next["gap_at"].as_i64(),
        new_messages: filed.new_messages.len(),
        duplicates: filed.duplicates,
        unavailable: next["unavailable"].as_i64().unwrap_or(0) - old["unavailable"].as_i64().unwrap_or(0),
        more: batch.more,
        started: !old["history_id"].is_string(),
    }
}

async fn check(ctx: &Ctx, id: &str) -> Result<GmailCheck> {
    if !matches!(ctx.actor, Actor::Owner) {
        return Err(Error::new(Code::Denied, "Only the owner can check Gmail sync."));
    }
    match super::poll_once(ctx, id, None).await? {
        Pass::Checked(_, Some(report)) => Ok(report),
        Pass::Throttled(_, e) | Pass::Expired(e) => Err(e),
        Pass::Busy => Err(Error::conflict("A Gmail check is already in progress. Try again shortly.")),
        Pass::Changed => Err(Error::conflict("This connection changed during the check. Review it again.")),
        Pass::Stopped | Pass::Checked(_, None) => {
            Err(Error::new(Code::NotAllowedNow, "Choose a connected Gmail account in this workspace."))
        }
    }
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(Effect::Fetch, "connections.gmail_check", "Check one Gmail inbox for new mail").ui_only(),
        |ctx: Ctx, i: ById| async move { check(&ctx, &i.id).await },
    );
    s.ops.add(
        Op::read("connections.gmail_status", "Check Gmail inbox sync").ui_only(),
        |ctx: Ctx, _: Empty| async move { status(&ctx) },
    );
}
