use super::{Sessions, hash, history, task_people, teams};
use chausar_kernel::base::{WorkspaceKind, WorkspaceState, workspace};
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{Actor, Code, Ctx, DONE, Effect, Error, Op, Result, Role, Setup, Tx};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

mod agent_limits;

const REMOVED: &str = "team_member_removed";

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReviewTeamRemoval {
    personal_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RemoveTeamMember {
    personal_id: String,
    revision: String,
}

#[derive(Serialize, JsonSchema)]
struct ReviewedDevice {
    id: String,
    name: String,
    role: Role,
    platform: Option<String>,
    created_at: i64,
}

#[derive(Serialize, JsonSchema)]
struct ReviewedInvite {
    id: String,
    name: Option<String>,
    expires_at: i64,
}

#[derive(Serialize, JsonSchema)]
struct TeamRemovalReview {
    revision: String,
    workspace_id: String,
    workspace_name: String,
    personal_id: String,
    member_name: String,
    devices: Vec<ReviewedDevice>,
    invites: Vec<ReviewedInvite>,
}

struct RemovalPlan {
    review: TeamRemovalReview,
    remaining: Vec<Vec<String>>,
}

fn stale() -> Error {
    Error::conflict("Team access changed. Review the current devices and invitations.")
}

fn owner(c: &Ctx, db: &Connection) -> Result<()> {
    let allowed = match (&c.actor, c.authenticated_device()) {
        (Actor::Owner, None) => true,
        (Actor::Owner, Some(id)) => db.query_row(
            "SELECT EXISTS(SELECT 1 FROM devices WHERE id=? AND role='owner' AND revoked_at IS NULL)",
            [id],
            |r| r.get::<_, bool>(0),
        )?,
        _ => false,
    };
    if !allowed {
        return Err(Error::new(Code::Denied, "Only the owner can manage devices."));
    }
    Ok(())
}

fn plan(db: &Connection, ws: &str, personal: &str, now: i64) -> Result<RemovalPlan> {
    let shared = workspace(db, ws)?;
    if shared.kind != WorkspaceKind::Business
        || shared.state != WorkspaceState::Active
        || chausar_kernel::hold::is_held(db, ws)?
    {
        return Err(stale());
    }
    let (team, member_name): (String, String) = db
        .query_row(
            "SELECT id, CASE WHEN first_id=?2 THEN first_name ELSE second_name END
             FROM device_teams WHERE shared_id=?1 AND ?2 IN (first_id,second_id)",
            [ws, personal],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .ok_or_else(stale)?;

    let mut review = TeamRemovalReview {
        revision: String::new(),
        workspace_id: ws.into(),
        workspace_name: shared.name,
        personal_id: personal.into(),
        member_name,
        devices: Vec::new(),
        invites: Vec::new(),
    };
    let mut remaining = Vec::new();
    let mut device_revisions = Vec::new();
    let mut devices = db.prepare(
        "SELECT id,name,role,platform,created_at,workspaces,handoff_revision,scim_user,
                 (SELECT revision FROM device_team_admins WHERE device_id=devices.id)
         FROM devices WHERE team_room=? AND revoked_at IS NULL AND role!='owner' ORDER BY id",
    )?;
    let mut rows = devices.query([personal])?;
    while let Some(row) = rows.next()? {
        let raw: Option<String> = row.get("workspaces")?;
        let mut rooms: Vec<String> =
            raw.as_deref().and_then(|list| serde_json::from_str(list).ok()).ok_or_else(stale)?;
        if !rooms.iter().any(|id| id == ws) {
            continue;
        }
        // Confirmed devices keep their own room. Refuse a malformed or directory-controlled grant.
        if !rooms.iter().any(|id| id == personal) || row.get::<_, Option<String>>("scim_user")?.is_some() {
            return Err(stale());
        }
        rooms.retain(|id| id != ws);
        remaining.push(rooms);
        device_revisions.push((row.get::<_, i64>("handoff_revision")?, row.get::<_, Option<String>>(8)?));
        review.devices.push(ReviewedDevice {
            id: row.get("id")?,
            name: row.get("name")?,
            role: chausar_kernel::enum_col(row, "role")?,
            platform: row.get("platform")?,
            created_at: row.get("created_at")?,
        });
    }
    // A saved team invite explicitly binds the recipient's room. Inspect only those invitations
    // for this workspace, including a code whose sponsoring device has already gone away.
    let mut invites = db.prepare(
        "SELECT id,name,workspaces,expires_at,team_source FROM pairings
         WHERE team_room=?1 AND role='member' AND used_at IS NULL AND expires_at>?2
         AND EXISTS (SELECT 1 FROM json_each(CASE WHEN json_valid(workspaces) THEN workspaces ELSE '[]' END)
                     WHERE value=?3) ORDER BY id",
    )?;
    let mut rows = invites.query(params![personal, now, ws])?;
    let mut invite_bindings = Vec::new();
    while let Some(row) = rows.next()? {
        invite_bindings
            .push((row.get::<_, String>("workspaces")?, row.get::<_, Option<String>>("team_source")?));
        review.invites.push(ReviewedInvite {
            id: row.get("id")?,
            name: row.get("name")?,
            expires_at: row.get("expires_at")?,
        });
    }
    if review.devices.is_empty() && review.invites.is_empty() {
        return Err(stale());
    }
    review.revision = hash(&serde_json::to_string(&(
        REMOVED,
        team,
        shared.updated_at,
        &review,
        &remaining,
        device_revisions,
        invite_bindings,
    ))?);
    Ok(RemovalPlan { review, remaining })
}

fn remove(c: &Ctx, tx: &Tx, ws: &str, i: &RemoveTeamMember) -> Result<Vec<ReviewedDevice>> {
    owner(c, tx)?;
    // The committed, non-identifying event is also the receipt. Repeating its exact request
    // can acknowledge a lost reply even if the person has since been given access again.
    let receipt = hash(&serde_json::to_string(&(REMOVED, ws, &i.personal_id, &i.revision))?);
    if tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM events WHERE entity_id=?1 AND topic='devices' AND kind=?2)",
        params![receipt, REMOVED],
        |r| r.get::<_, bool>(0),
    )? {
        return Ok(Vec::new());
    }
    let RemovalPlan { review, remaining } = plan(tx, ws, &i.personal_id, tx.now)?;
    if review.revision != i.revision {
        return Err(stale());
    }
    for (device, rooms) in review.devices.iter().zip(remaining) {
        let prior = history::current(tx, &device.id)?;
        let raw = serde_json::to_string(&rooms)?;
        task_people::restrict(tx, &device.id, &raw)?;
        tx.execute("UPDATE devices SET workspaces=? WHERE id=?", params![raw, device.id])?;
        history::record(history::changed(tx, c, &device.id, prior));
        teams::changed(tx, "updated", &device.id)?;
    }
    for invite in review.invites {
        tx.execute("UPDATE pairings SET expires_at=? WHERE id=?", params![tx.now, invite.id])?;
        teams::changed(tx, "cancelled", &invite.id)?;
    }
    teams::changed(tx, REMOVED, &receipt)?;
    Ok(review.devices)
}

pub(super) fn register(s: &mut Setup, sessions: Arc<Sessions>) {
    agent_limits::register(s, sessions.clone());
    s.ops.add(
        Op::read("devices.preview_remove_team_member", "Review removing a teammate").ui_only().owner_only(),
        |c: Ctx, i: ReviewTeamRemoval| async move {
            let ws = c.workspace()?;
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                owner(&c, &snapshot)?;
                Ok(plan(&snapshot, ws, &i.personal_id, c.k.now())?.review)
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "devices.remove_team_member", "Remove a teammate from this workspace")
            .ui_only()
            .owner_only(),
        move |c: Ctx, i: RemoveTeamMember| {
            let sessions = sessions.clone();
            async move {
                let ws = c.workspace()?;
                for device in c.write(|tx| remove(&c, tx, ws, &i))? {
                    sessions.drop_device(&device.id);
                }
                Ok(DONE)
            }
        },
    );
}

#[cfg(test)]
mod tests;
