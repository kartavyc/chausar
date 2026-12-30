//! A server identity is one pairing unless the host explicitly linked it to a
//! saved team member or a directory entry. Never join by name or shared access.
use super::{Sessions, chrome, hash, history, model_keys, role_str, task_people, teams};
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{Actor, Code, Ctx, DONE, Effect, Error, Op, Result, Role, Setup, Tx};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReviewLeaveServer {}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct LeaveServer {
    revision: String,
}

#[derive(Serialize, JsonSchema)]
struct LeaveServerReview {
    device_id: String,
    member_name: String,
    linked: bool,
    devices: usize,
    invitations: usize,
    client_keys: usize,
    revision: String,
}

struct Plan {
    review: LeaveServerReview,
    devices: Vec<String>,
    invitations: Vec<String>,
    keys: Vec<(String, String)>,
}

fn stale() -> Error {
    Error::conflict("Your server access changed. Review it again before leaving.")
}

fn plan(c: &Ctx, db: &Connection, now: i64) -> Result<Plan> {
    let Actor::Person { device_id, role: role @ (Role::Member | Role::Viewer) } = &c.actor else {
        return Err(Error::new(Code::Denied, "Only a member or viewer can leave this server."));
    };
    if c.authenticated_device() != Some(device_id) || device_id == "host" {
        return Err(stale());
    }
    let (room, directory, member_name, directory_revision) = db
        .query_row(
            "SELECT d.team_room,d.scim_user,
           CASE WHEN d.team_room=t.first_id THEN t.first_name
                WHEN d.team_room=t.second_id THEN t.second_name ELSE d.name END,u.revision
         FROM devices d
         LEFT JOIN device_teams t ON d.team_room IN (t.first_id,t.second_id)
         LEFT JOIN scim_users u ON u.id=d.scim_user AND u.state='active'
         WHERE d.id=? AND d.role=? AND d.revoked_at IS NULL AND d.platform IS NOT ?
           AND (d.team_room IS NULL OR (t.id IS NOT NULL AND d.scim_user IS NULL))
           AND (d.scim_user IS NULL OR u.id IS NOT NULL)",
            params![device_id, role_str(*role), chrome::PLATFORM],
            |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                ))
            },
        )
        .optional()?
        .ok_or_else(stale)?;

    // Keep other device ids, workspace grants and invitation ids out of the review.
    // handoff_revision changes even if a role or workspace change is undone.
    let mut devices = Vec::new();
    let mut bindings = Vec::new();
    let mut keys = Vec::new();
    let mut client_keys = db.prepare(
        "SELECT id,audience FROM model_client_keys WHERE device_id=? AND revoked_at IS NULL ORDER BY id",
    )?;
    let mut roles = db.prepare(
        "SELECT a.workspace_id,g.role_id,r.revision FROM device_custom_role_assignments a
         LEFT JOIN device_custom_role_grants g USING(device_id,workspace_id)
         LEFT JOIN device_custom_roles r ON r.id=g.role_id
         WHERE a.device_id=? ORDER BY a.workspace_id,g.role_id",
    )?;
    let mut q = db.prepare(
        "SELECT d.id,d.handoff_revision,d.agent_access,s.account_id,s.generation,
                (SELECT id FROM team_name_offers WHERE device_id=d.id AND state='pending'),
                (SELECT id FROM team_name_grants WHERE device_id=d.id),
                (SELECT revision FROM device_team_admins WHERE device_id=d.id)
         FROM devices d LEFT JOIN account_sessions s ON s.device=d.id
         WHERE d.revoked_at IS NULL AND d.role IN ('member','viewer') AND d.platform IS NOT ?4
           AND d.id!='host' AND (d.id=?1 OR (d.team_room=?2 AND d.scim_user IS NULL)
              OR (d.scim_user=?3 AND d.team_room IS NULL)) ORDER BY d.id",
    )?;
    let mut rows = q.query(params![device_id, room, directory, chrome::PLATFORM])?;
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let assignments = roles
            .query_map([&id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, Option<i64>>(2)?))
            })?
            .collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?;
        bindings.push((
            row.get::<_, i64>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, Option<String>>(3)?,
            row.get::<_, Option<String>>(4)?,
            row.get::<_, Option<String>>(5)?,
            row.get::<_, Option<String>>(6)?,
            row.get::<_, Option<String>>(7)?,
            assignments,
        ));
        for key in client_keys.query_map([&id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            keys.push(key?);
        }
        devices.push(id);
    }
    let invitations = db
        .prepare(
            "SELECT id FROM pairings WHERE used_at IS NULL AND expires_at>?1 AND role IN ('member','viewer')
         AND ((team_room=?2 AND scim_user IS NULL) OR (scim_user=?3 AND team_room IS NULL)) ORDER BY id",
        )?
        .query_map(params![now, room, directory], |r| r.get(0))?
        .collect::<chausar_kernel::rusqlite::Result<Vec<String>>>()?;
    let revision = hash(&serde_json::to_string(&(
        "leave_server",
        chausar_kernel::mark::lineage(db)?,
        device_id,
        &room,
        &directory,
        directory_revision,
        &member_name,
        &devices,
        bindings,
        &invitations,
        &keys,
    ))?);
    let review = LeaveServerReview {
        device_id: device_id.clone(),
        member_name,
        linked: room.is_some() || directory.is_some(),
        devices: devices.len(),
        invitations: invitations.len(),
        client_keys: keys.len(),
        revision,
    };
    Ok(Plan { review, devices, invitations, keys })
}

fn leave(c: &Ctx, tx: &Tx, input: LeaveServer) -> Result<Vec<String>> {
    let Plan { review, mut devices, invitations, keys } = plan(c, tx, tx.now)?;
    if review.revision != input.revision {
        return Err(stale());
    }
    for id in invitations {
        tx.execute("UPDATE pairings SET expires_at=? WHERE id=?", params![tx.now, id])?;
        teams::changed(tx, "cancelled", &id)?;
    }
    for id in &devices {
        history::record(history::removed(tx, id, Some(&review.device_id), "left_server"));
        crate::account::disconnect(tx, id)?;
        task_people::reset(tx, id)?;
        tx.execute("DELETE FROM device_custom_role_assignments WHERE device_id=?", [id])?;
        crate::account::leave_device(tx, id)?;
        tx.execute(
            "UPDATE devices SET revoked_at=?,team_room=NULL,workspaces='[]',agent_access=NULL,push=NULL
             WHERE id=? AND revoked_at IS NULL AND role IN ('member','viewer')",
            params![tx.now, id],
        )?;
        teams::changed(tx, "revoked", id)?;
    }
    for (id, audience) in keys {
        model_keys::revoke(c, tx, &id, &audience, None)?;
        devices.push(id);
    }
    teams::changed(tx, "left_server", &hash(&review.revision))?;
    Ok(devices)
}

pub(super) fn register(s: &mut Setup, sessions: Arc<Sessions>) {
    s.ops.add(
        Op::read("devices.preview_leave_server", "Review leaving this server").ui_only().for_team(),
        |c: Ctx, _: ReviewLeaveServer| async move {
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                Ok(plan(&c, &snapshot, c.k.now())?.review)
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "devices.leave_server", "Leave this server").ui_only().for_team(),
        move |c: Ctx, input: LeaveServer| {
            let sessions = sessions.clone();
            async move {
                for id in c.write(|tx| leave(&c, tx, input))? {
                    sessions.drop_device(&id);
                }
                Ok(DONE)
            }
        },
    );
}
