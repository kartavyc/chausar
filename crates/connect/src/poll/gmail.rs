//! Cursor timestamps are local observations of the Gmail history stream.
//! Do not expose tokens, addresses or provider history ids to the UI.
use chausar_kernel::{Actor, Code, Ctx, Empty, Error, Ms, Op, Result, Setup};
use schemars::JsonSchema;
use serde::Serialize;

#[derive(Serialize, JsonSchema)]
struct GmailSyncStatus {
    connection_id: String,
    checked_at: Option<Ms>,
    gap_at: Option<Ms>,
    delayed: bool,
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
                    json_extract(config,'$.poll_seconds')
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
                gap_at: r.get(2)?,
                delayed: checked_at.is_some_and(|t| now.saturating_sub(t) > tolerance),
            })
        })?;
        Ok(rows.collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?)
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("connections.gmail_status", "Check Gmail inbox sync").ui_only(),
        |ctx: Ctx, _: Empty| async move { status(&ctx) },
    );
}
