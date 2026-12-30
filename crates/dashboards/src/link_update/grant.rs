//! A follow permission is bound to the exact grant, publisher, engine and last
//! committed copy. Its status is derived, so even a crash before dispatch pauses it.
use super::{changed, owner};
use crate::{Id, hash, render::ReportLanguage, reviewers, store::Dashboard};
use chausar_kernel::{Ctx, Error, Ms, NewEvent, Result, base, hold, mark};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

const MULTIPLE_LINKS: &str = "multiple_links";

#[derive(Serialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum LinkMode {
    Fixed,
    Following,
    Paused,
}

#[derive(Serialize, JsonSchema)]
pub(super) struct DashboardLinkStatus {
    mode: LinkMode,
    revision: String,
    published_version: Option<u32>,
    published_at: Option<Ms>,
    previous_version: Option<u32>,
    expires_at: Option<Ms>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct PinDashboardLink {
    id: String,
    revision: String,
}

#[derive(PartialEq)]
pub(crate) struct Link {
    pub(super) token_hash: String,
    pub(super) language: ReportLanguage,
    pub(super) revision: String,
    pub(super) created_at: Ms,
    pub(super) expires_at: Option<Ms>,
    pub(super) scope: Option<String>,
    pub(super) guard: String,
    pub(super) previous_version: Option<u32>,
    pub(super) previous_mark: Option<String>,
    published_version: Option<u32>,
    published_at: Option<Ms>,
    authorized: bool,
}

impl Link {
    pub(super) fn mode(&self, current: u32) -> LinkMode {
        if self.scope.is_none() {
            LinkMode::Fixed
        } else if self.authorized && self.published_version == Some(current) {
            LinkMode::Following
        } else {
            LinkMode::Paused
        }
    }
}

pub(super) fn link(db: &Connection, ws: &str, d: &Dashboard, now: Ms) -> Result<Link> {
    let workspace = base::workspace(db, ws)?;
    reviewers::publishable(d)?;
    if workspace.state != base::WorkspaceState::Active || hold::is_held(db, ws)? {
        return Err(Error::not_found("Shared page", ""));
    }
    // Standalone dashboard kernels have no account module. When installed, bind
    // both the host identity and its sign-in generation, even while signed out.
    let accounts: bool =
        db.query_row("SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE module='account')", [], |r| {
            r.get(0)
        })?;
    let publisher = accounts.then(|| chausar_server::desktop_account_scope(db, now)).transpose()?;
    let hold_revision: Option<i64> = db.query_row(
        "SELECT max(seq) FROM events WHERE entity_id=?1 AND workspace_id=?1 AND topic='holds'",
        [ws],
        |r| r.get(0),
    )?;
    // Older clients could create several open public links. Never silently pick one.
    let mut q = db.prepare(
        "SELECT token_hash,created_at,expires_at,code_hash,html,reader_pages,
            (SELECT max(seq) FROM events WHERE workspace_id=?1 AND entity_id=?2
               AND topic='dashboards' AND kind IN ('published','pinned')),
            published_version,published_at,snapshot_mark,previous_version,previous_mark,
            follow_scope,follow_guard,follow_receipt,
            EXISTS(SELECT 1 FROM receipts WHERE workspace_id=?1 AND key=s.follow_receipt
                   AND tool='dashboards.update_link' AND state='confirmed'
                   AND json_extract(response,'$.version')=s.published_version)
         FROM dashboard_shares s WHERE workspace_id=?1 AND dashboard_id=?2
         AND revoked_at IS NULL AND (expires_at IS NULL OR expires_at>?3) LIMIT 2",
    )?;
    let mut rows = q.query(params![ws, d.id, now])?;
    let row = rows.next()?.ok_or_else(|| Error::not_found("Shared page", ""))?;
    let token_hash: String = row.get(0)?;
    let created_at: Ms = row.get(1)?;
    let expires_at: Option<Ms> = row.get(2)?;
    let code: Option<String> = row.get(3)?;
    if code.is_some() != expires_at.is_some() {
        return Err(changed());
    }
    let html: String = row.get(4)?;
    let published_version = row.get(7)?;
    let published_at = row.get(8)?;
    let previous_version = row.get(10)?;
    let previous_mark = row.get(11)?;
    let scope = row.get(12)?;
    let approved: Option<String> = row.get(13)?;
    let confirmed: bool = row.get(15)?;
    let guard = hash(&serde_json::to_string(&(
        ("layout-v1", mark::lineage(db)?, publisher, hold_revision),
        (ws, workspace.name, workspace.timezone, workspace.currency),
        (&d.id, &d.created_by, &d.held_by, &token_hash, created_at, expires_at, &code),
        (
            hash(&html),
            hash(&row.get::<_, String>(5)?),
            published_version,
            published_at,
            row.get::<_, Option<String>>(9)?,
        ),
        (previous_version, &previous_mark, &scope, row.get::<_, Option<String>>(14)?),
    ))?);
    let revision =
        hash(&serde_json::to_string(&(&guard, &approved, confirmed, row.get::<_, Option<i64>>(6)?))?);
    if rows.next()?.is_some() {
        return Err(Error::conflict("Page access changed. Open the sharing settings again.")
            .data(json!({"reason":MULTIPLE_LINKS})));
    }
    let authorized = code.is_some() && confirmed && approved.as_ref() == Some(&guard);
    Ok(Link {
        token_hash,
        // Replacements and rollbacks keep the language of this grant, including automatic layout updates.
        language: ReportLanguage::of_snapshot(&html),
        revision,
        created_at,
        expires_at,
        scope,
        guard,
        previous_version,
        previous_mark,
        published_version,
        published_at,
        authorized,
    })
}

pub(super) async fn status(c: Ctx, i: Id) -> Result<DashboardLinkStatus> {
    owner(&c)?;
    let ws = c.workspace()?;
    c.read(|db| {
        let db = db.unchecked_transaction()?;
        let d = reviewers::read(&c, &db, &i.id)?;
        let l = link(&db, ws, &d, c.k.now())?;
        Ok(DashboardLinkStatus {
            mode: l.mode(d.version),
            revision: l.revision,
            published_version: l.published_version,
            published_at: l.published_at,
            previous_version: l.previous_version,
            expires_at: l.expires_at,
        })
    })
}

// Pinning is independent of rendering. Even an unreadable source cannot prevent a stop.
pub(super) async fn pin(c: Ctx, i: PinDashboardLink) -> Result<()> {
    owner(&c)?;
    let ws = c.workspace()?;
    c.write(|tx| {
        let d = reviewers::read(&c, tx, &i.id)?;
        let l = link(tx, ws, &d, tx.now)?;
        if l.revision != i.revision || l.scope.is_none() {
            return Err(changed());
        }
        tx.execute(
            "UPDATE dashboard_shares SET follow_scope=NULL,follow_guard=NULL,follow_receipt=NULL
             WHERE token_hash=? AND workspace_id=? AND dashboard_id=? AND revoked_at IS NULL",
            params![l.token_hash, ws, i.id],
        )?;
        tx.emit(NewEvent::new(ws, "dashboards", "pinned", &i.id, json!({"version":l.published_version})))?;
        Ok(())
    })
}
