//! The opt-in and scan checkpoint belong to the connection's existing cursor.

use crate::adapters::teams::{self, Graph, ID, Scan};
use crate::connection::{self, Connection, ConnectionState};
use crate::{Conn, connector::Batch};
use chausar_kernel::{ById, Ctx, Effect, Error, MINUTE, Ms, NewEvent, Op, Result, Setup, new_id};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct Enrollment {
    pub id: String,
    pub account: String,
    pub after: Ms,
    pub checked_at: Option<Ms>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scan: Option<Scan>,
}

impl Enrollment {
    pub fn since(&self) -> Ms {
        // Revisit recent changes. An edit can apply to a message created before this window.
        self.checked_at.map_or(self.after, |last| self.after.max(last - 5 * MINUTE))
    }
}

pub(crate) fn enrollment(cursor: Option<Value>, c: &Connection) -> Option<Enrollment> {
    let saved: Enrollment = serde_json::from_value(cursor?).ok()?;
    (c.connector == ID && c.account.as_ref().is_some_and(|account| account.id == saved.account))
        .then_some(saved)
}

#[derive(Serialize, schemars::JsonSchema)]
struct TeamsSyncStatus {
    enabled: bool,
    checked_at: Option<Ms>,
}

fn status(on: Option<Enrollment>) -> TeamsSyncStatus {
    TeamsSyncStatus { enabled: on.is_some(), checked_at: on.and_then(|e| e.checked_at) }
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct TeamsSyncChange {
    id: String,
    account_id: String,
    enabled: bool,
}

fn connection(db: &chausar_kernel::rusqlite::Connection, ws: &str, id: &str) -> Result<Connection> {
    let row = connection::get(db, ws, id)?;
    if row.connector != ID || row.state == ConnectionState::Removed {
        return Err(Error::not_found("connection", id));
    }
    Ok(row)
}

async fn change(ctx: Ctx, i: TeamsSyncChange) -> Result<TeamsSyncStatus> {
    teams::owner(&ctx)?;
    let ws = ctx.workspace()?;
    let hub = super::hub(&ctx)?;
    let _guard = hub.sign_in_lock(&i.id).lock_owned().await;
    let row = ctx.read(|db| connection(db, ws, &i.id))?;
    if row.account.as_ref().map(|a| a.id.as_str()) != Some(i.account_id.as_str()) {
        return Err(teams::auth());
    }
    if i.enabled {
        if row.state != ConnectionState::Ready || !connection::free(&row) {
            return Err(teams::auth());
        }
        let c = hub.conn(&ctx, row.clone())?;
        let graph = Graph::open(&c).await?;
        graph.verify_account().await?;
        graph.check_access().await?;
    }
    ctx.write(|tx| {
        let current = connection(tx, ws, &i.id)?;
        if current.state != row.state || current.account != row.account || current.config != row.config {
            return Err(teams::changed());
        }
        let existing = enrollment(connection::cursor(tx, &i.id)?, &current);
        let next = if i.enabled {
            crate::mcp::restrictions::require_personal(tx, ws)?;
            let duplicate: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM connections WHERE workspace_id=?1 AND connector=?2 AND id<>?3
                 AND state IN ('ready','needs_attention') AND json_extract(account,'$.id')=?4 AND cursor IS NOT NULL)",
                chausar_kernel::rusqlite::params![ws, ID, i.id, i.account_id],
                |r| r.get(0),
            )?;
            if duplicate {
                return Err(Error::conflict("Teams inbox sync is already on for this account in this workspace."));
            }
            let next = existing.unwrap_or_else(|| Enrollment {
                id: new_id("teams_sync"),
                account: i.account_id,
                after: tx.now,
                checked_at: None,
                scan: None,
            });
            connection::set_cursor(tx, &i.id, &serde_json::to_value(&next)?)?;
            super::enqueue(tx, &current)?;
            tx.execute(
                "UPDATE jobs SET run_at=min(run_at,?1) WHERE dedupe=?2 AND state='queued'",
                chausar_kernel::rusqlite::params![tx.now, format!("poll:{}", i.id)],
            )?;
            Some(next)
        } else {
            clear(tx, &i.id)?;
            None
        };
        tx.emit(NewEvent::new(ws, "connections", "teams_sync", &i.id, json!({ "enabled": i.enabled })))?;
        Ok(status(next))
    })
}

pub(crate) fn clear(tx: &chausar_kernel::Tx, id: &str) -> Result<()> {
    tx.execute("UPDATE connections SET cursor=NULL WHERE id=?", [id])?;
    Ok(())
}

pub(crate) async fn poll(c: &Conn, cursor: Option<Value>) -> Result<Option<Batch>> {
    let Some(mut on) = enrollment(cursor, &c.row) else { return Ok(None) };
    if !connection::free(&c.row) {
        return Ok(None);
    }
    let graph = Graph::open(c).await?;
    graph.verify_account().await?;
    let through = on.scan.as_ref().map_or_else(|| c.ctx.k.now(), |scan| scan.through);
    let (items, scan) = graph.scan(&on, through).await?;
    let more = scan.is_some();
    on.scan = scan;
    if !more {
        on.checked_at = Some(through);
    }
    Ok(Some(Batch { items, cursor: Some(serde_json::to_value(on)?), more }))
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("connections.teams_sync_status", "Read Teams inbox sync status").ui_only().owner_only(),
        |ctx: Ctx, i: ById| async move {
            teams::owner(&ctx)?;
            let ws = ctx.workspace()?;
            ctx.read(|db| {
                let row = connection(db, ws, &i.id)?;
                Ok(status(enrollment(connection::cursor(db, &i.id)?, &row)))
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "connections.teams_sync_set", "Switch Teams inbox sync on or off").ui_only(),
        change,
    );
}
