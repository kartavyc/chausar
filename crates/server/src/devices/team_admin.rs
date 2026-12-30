//! One host-designated device in a saved team. This is an extra grant,
//! never an owner session, a custom role name, or an inherited pairing attribute.
mod roster;
use super::{Sessions, agent_access, chrome, hash, history, teams};
use chausar_kernel::kernel::TeamAdmin;
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{
    Actor, Code, Ctx, DONE, Effect, Empty, Error, Op, Result, Role, Setup, Tx, mark, new_id,
};
pub(super) use roster::{AdminTarget, roster};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

// NULL means the original two-person grant, an array means reviewed targets.
// A distinct JSON object fails closed even on engines expecting an array.
const HISTORY_ONLY: &str = r#"{"history_only":true}"#;

#[derive(Serialize, JsonSchema)]
struct AdminCandidate {
    device_id: String,
    device_name: String,
    member: String,
    teammate: String,
    platform: Option<String>,
    created_at: i64,
    #[serde(skip)]
    #[schemars(skip)]
    other_room: String,
    #[serde(skip)]
    #[schemars(skip)]
    device_revision: i64,
    #[serde(skip)]
    #[schemars(skip)]
    last_change: Option<i64>,
}

#[derive(Serialize, JsonSchema)]
struct TeamAdminReview {
    workspace_id: String,
    workspace_name: String,
    revision: String,
    candidates: Vec<AdminCandidate>,
    current: Option<String>,
    history_only: bool,
    targets: Vec<AdminTarget>,
    /// Selectable target device IDs keyed by candidate device ID.
    eligible_target_ids: BTreeMap<String, Vec<String>>,
    current_targets: Option<Vec<AdminTarget>>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetTeamAdmin {
    revision: String,
    /// Omit to withdraw the current delegation.
    device_id: Option<String>,
    /// Read shared history without reviewing or changing anyone's limits.
    #[serde(default)]
    history_only: bool,
    /// Exact devices and agent IDs. Omit for history only or the original two-person mode.
    targets: Option<roster::Selection>,
}

fn denied() -> Error {
    Error::new(Code::Denied, "This device no longer has that access.")
}

fn stale() -> Error {
    Error::conflict("Team access changed. Review the current devices and invitations.")
}

fn host(c: &Ctx) -> Result<()> {
    if !c.is_host_owner() || c.is_local_script() || c.model_request().is_some() || c.approval().is_some() {
        return Err(denied());
    }
    Ok(())
}

fn active(db: &Connection, ws: &str) -> Result<Option<String>> {
    Ok(db
        .query_row(
            "SELECT w.name FROM device_teams t JOIN workspaces w ON w.id=t.shared_id
         WHERE t.shared_id=?1 AND w.kind='business' AND w.state='active'
         AND NOT EXISTS (SELECT 1 FROM holds WHERE workspace_id=?1)",
            [ws],
            |r| r.get(0),
        )
        .optional()?)
}

// A restricted member must never learn about hidden agents through someone else's review or log.
fn eligible(db: &Connection, ws: &str, id: Option<&str>) -> Result<Vec<AdminCandidate>> {
    let mut q = db.prepare(
        "SELECT d.id,d.name,d.platform,d.created_at,d.handoff_revision,
          CASE d.team_room WHEN t.first_id THEN t.first_name ELSE t.second_name END,
          CASE d.team_room WHEN t.first_id THEN t.second_name ELSE t.first_name END,
          CASE d.team_room WHEN t.first_id THEN t.second_id ELSE t.first_id END,
          (SELECT max(seq) FROM events WHERE entity_id=d.id AND topic='devices' AND kind='updated')
         FROM device_teams t JOIN devices d ON d.team_room IN (t.first_id,t.second_id)
         JOIN workspaces w ON w.id=d.team_room AND w.kind='personal'
         WHERE t.shared_id=?1 AND (?2 IS NULL OR d.id=?2) AND d.role='member' AND d.revoked_at IS NULL
           AND d.platform IS NOT ?3 AND d.scim_user IS NULL AND d.id!='host'
           AND ((w.state='active' AND NOT EXISTS (SELECT 1 FROM holds WHERE workspace_id=d.team_room))
                OR (?2 IS NULL AND EXISTS (SELECT 1 FROM device_team_admins a
                    WHERE a.shared_id=?1 AND a.device_id=d.id AND a.device_revision=d.handoff_revision
                    AND a.lineage=?4)))
           AND json_array_length(CASE WHEN json_valid(d.workspaces) THEN d.workspaces END)=2
           AND EXISTS (SELECT 1 FROM json_each(d.workspaces) WHERE value=d.team_room)
           AND EXISTS (SELECT 1 FROM json_each(d.workspaces) WHERE value=?1)
         ORDER BY d.id",
    )?;
    let mut rows = q.query(params![ws, id, chrome::PLATFORM, mark::lineage(db)?])?;
    let mut candidates = Vec::new();
    while let Some(r) = rows.next()? {
        let device_id: String = r.get(0)?;
        if agent_access::scope(db, &device_id, ws)?.is_none() {
            candidates.push(AdminCandidate {
                device_id,
                device_name: r.get(1)?,
                platform: r.get(2)?,
                created_at: r.get(3)?,
                device_revision: r.get(4)?,
                member: r.get(5)?,
                teammate: r.get(6)?,
                other_room: r.get(7)?,
                last_change: r.get(8)?,
            });
        }
    }
    Ok(candidates)
}

pub(super) struct Delegation {
    pub revision: String,
    pub other_room: String,
    pub targets: Option<Vec<AdminTarget>>,
}

enum Grant {
    HistoryOnly,
    Manager(Delegation),
}

pub(super) fn check_history(c: &Ctx, db: &Connection) -> Result<()> {
    grant(c, db).map(|_| ())
}

/// Never accept a room or a raw device identifier from the delegate.
pub(super) fn delegation(c: &Ctx, db: &Connection) -> Result<Delegation> {
    match grant(c, db)? {
        Grant::HistoryOnly => Err(denied()),
        Grant::Manager(manager) => Ok(manager),
    }
}

fn grant(c: &Ctx, db: &Connection) -> Result<Grant> {
    let Actor::Person { device_id, role: Role::Member } = &c.actor else { return Err(denied()) };
    let ws = c.workspace()?;
    if c.authenticated_device() != Some(device_id)
        || c.model_request().is_some()
        || c.approval().is_some()
        || active(db, ws)?.is_none()
    {
        return Err(denied());
    }
    let (revision, scope) = db
        .query_row(
            "SELECT a.revision,a.scope FROM device_team_admins a JOIN devices d ON d.id=a.device_id
         WHERE a.shared_id=? AND a.device_id=? AND a.device_revision=d.handoff_revision AND a.lineage=?",
            params![ws, device_id, mark::lineage(db)?],
            |r| Ok((r.get(0)?, r.get::<_, Option<String>>(1)?)),
        )
        .optional()?
        .ok_or_else(denied)?;
    let admin = eligible(db, ws, Some(device_id))?.pop().ok_or_else(denied)?;
    if scope.as_deref() == Some(HISTORY_ONLY) {
        return Ok(Grant::HistoryOnly);
    }
    let targets = scope.map(|raw| serde_json::from_str(&raw).map_err(|_| denied())).transpose()?;
    Ok(Grant::Manager(Delegation { revision, other_room: admin.other_room, targets }))
}

fn review(c: &Ctx, db: &Connection, now: i64) -> Result<Option<TeamAdminReview>> {
    host(c)?;
    let ws = c.workspace()?;
    let Some(workspace_name) = active(db, ws)? else { return Ok(None) };
    let lineage = mark::lineage(db)?.ok_or_else(stale)?;
    let candidates = eligible(db, ws, None)?;
    let slot = db
        .query_row(
        "SELECT revision,device_id,device_revision,scope FROM device_team_admins WHERE shared_id=? AND lineage=?",
        params![ws, lineage],
        |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, Option<i64>>(2)?,
                r.get::<_, Option<String>>(3)?,
            ))
        },
    ).optional()?;
    let current = slot.as_ref().and_then(|(_, id, revision, _)| {
        id.as_ref()
            .filter(|id| {
                candidates.iter().any(|a| a.device_id == **id && Some(a.device_revision) == *revision)
            })
            .cloned()
    });
    let targets = roster(db, ws, now)?;
    let scope = slot.as_ref().and_then(|s| s.3.as_deref()).filter(|_| current.is_some());
    let history_only = scope == Some(HISTORY_ONLY);
    let current_targets =
        scope.filter(|_| !history_only).map(|raw| serde_json::from_str(raw).unwrap_or_default());
    let bindings =
        candidates.iter().map(|a| (&a.other_room, a.device_revision, a.last_change)).collect::<Vec<_>>();
    let revision = hash(&serde_json::to_string(&(
        ws,
        &workspace_name,
        lineage,
        &slot,
        &candidates,
        &targets,
        bindings,
        crate::account::desktop_scope(db, now)?.1,
    ))?);
    // Derived only from the revision-bound candidates and roster. Keep the
    // private room bindings out of the response and the revision format stable.
    let eligible_target_ids = candidates
        .iter()
        .map(|candidate| {
            let ids =
                targets.iter().filter(|t| t.selectable_by(candidate)).map(|t| t.device_id.clone()).collect();
            (candidate.device_id.clone(), ids)
        })
        .collect();
    Ok(Some(TeamAdminReview {
        workspace_id: ws.into(),
        workspace_name,
        revision,
        candidates,
        current,
        history_only,
        targets,
        eligible_target_ids,
        current_targets,
    }))
}

pub(super) fn end(tx: &Tx, id: &str) -> Result<bool> {
    let Some((ws, reader)) = tx
        .query_row(
            "SELECT shared_id,scope IS ? FROM device_team_admins WHERE device_id=?",
            params![HISTORY_ONLY, id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?)),
        )
        .optional()?
    else {
        return Ok(false);
    };
    tx.execute(
        "UPDATE device_team_admins SET device_id=NULL,device_revision=NULL,scope=NULL,revision=? WHERE device_id=?",
        params![new_id("admin"), id],
    )?;
    history::record(history::admin(tx, &ws, id, false, reader));
    teams::changed(tx, "team_admin_ended", id)?;
    Ok(true)
}

fn set(c: &Ctx, tx: &Tx, i: SetTeamAdmin) -> Result<Vec<String>> {
    let reviewed = review(c, tx, tx.now)?.ok_or_else(stale)?;
    let valid = match (&i.device_id, i.history_only, &i.targets) {
        (None, false, None) => reviewed.current.is_some(),
        (Some(_), true, None) => true,
        // A reader must be withdrawn explicitly before assigning a manager.
        // In particular, an older client cannot upgrade one by omitting targets.
        (Some(id), false, targets) => {
            !reviewed.history_only && (targets.is_some() || reviewed.current.as_ref() != Some(id))
        }
        _ => false,
    };
    if reviewed.revision != i.revision || !valid {
        return Err(stale());
    }
    let mut close = Vec::new();
    if let Some(old) = reviewed.current.clone() {
        end(tx, &old)?;
        close.push(old);
    }
    if let Some(id) = i.device_id {
        let selected = reviewed.candidates.iter().find(|a| a.device_id == id).ok_or_else(stale)?;
        let ws = reviewed.workspace_id;
        if eligible(tx, &ws, Some(&id))?.is_empty() {
            return Err(stale());
        }
        let scope = i.targets.map(|ids| roster::select(selected, &reviewed.targets, ids)).transpose()?;
        if reviewed.current.as_ref() == Some(&id)
            && reviewed.history_only == i.history_only
            && reviewed.current_targets == scope
        {
            return Err(stale());
        }
        let scope = if i.history_only {
            Some(HISTORY_ONLY.to_owned())
        } else {
            scope.map(|targets| serde_json::to_string(&targets)).transpose()?
        };
        tx.execute(
            "INSERT INTO device_team_admins(shared_id,revision,lineage,device_id,device_revision,scope)
             VALUES (?,?,?,?,?,?) ON CONFLICT(shared_id) DO UPDATE SET revision=excluded.revision,
             lineage=excluded.lineage,device_id=excluded.device_id,device_revision=excluded.device_revision,scope=excluded.scope",
            params![ws, new_id("admin"), mark::lineage(tx)?, id, selected.device_revision, scope],
        )?;
        history::admin(tx, &ws, &id, true, i.history_only)?;
        teams::changed(tx, "team_admin_granted", &id)?;
        if !close.contains(&id) {
            close.push(id);
        }
    }
    Ok(close)
}

pub(super) fn register(s: &mut Setup, sessions: Arc<Sessions>) {
    s.provide(Arc::new(TeamAdmin(|c, operation| {
        c.read(|db| match operation {
            "team_access.history" => check_history(c, db),
            "team_access.review" | "team_access.limit" => delegation(c, db).map(|_| ()),
            _ => Err(denied()),
        })
        .is_ok()
    })));
    s.ops.add(
        Op::read("devices.review_team_admin", "Review who can manage this team").ui_only().owner_only(),
        |c: Ctx, _: Empty| async move {
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                review(&c, &snapshot, c.k.now())
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "devices.set_team_admin", "Change team admin access").ui_only().owner_only(),
        move |c: Ctx, i: SetTeamAdmin| {
            let sessions = sessions.clone();
            async move {
                for id in c.write(|tx| set(&c, tx, i))? {
                    sessions.drop_device(&id);
                }
                Ok(DONE)
            }
        },
    );
}
