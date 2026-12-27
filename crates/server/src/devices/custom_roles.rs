//! A named agent limit for a workspace. The kernel intersects it with each device's own limit.
//! Assignments live on this engine and a revoked assignment stays closed to agents.

use super::{Sessions, agent_access, chrome, owner_only};
use agent_access::Levels;
use chausar_kernel::people::agents::{AgentLevel, AgentScope};
use chausar_kernel::rusqlite::{Connection, OptionalExtension, Row, params};
use chausar_kernel::{Ctx, DONE, Effect, Error, NewEvent, Op, Result, Setup, Tx, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{collections::BTreeMap, sync::Arc};

#[derive(Deserialize, JsonSchema)]
struct CustomRoleWorkspace {
    workspace_id: String,
}

#[derive(Serialize, JsonSchema)]
struct DeviceCustomRole {
    id: String,
    name: String,
    agents: Levels,
    revision: i64,
}

#[derive(Serialize, JsonSchema)]
struct DeviceCustomRoles {
    roles: Vec<DeviceCustomRole>,
    /// Device ID to role ID. A null role marks revoked access.
    assignments: BTreeMap<String, Option<String>>,
}

#[derive(Deserialize, JsonSchema)]
struct CustomRoleReview {
    id: String,
    revision: i64,
}

#[derive(Deserialize, JsonSchema)]
struct SaveCustomRole {
    workspace_id: String,
    /// Present when editing a role already saved in this workspace.
    review: Option<CustomRoleReview>,
    name: String,
    agents: Levels,
}

#[derive(Deserialize, JsonSchema)]
struct ApplyCustomRole {
    workspace_id: String,
    device_id: String,
    /// The assignment shown before this change, if the device has one.
    prior: Option<CustomRoleReview>,
    /// The reviewed role to assign. Null revokes access to agents in this workspace.
    role: Option<CustomRoleReview>,
    /// Effective agent levels shown to the owner, with the device's own limits applied.
    reviewed_agents: Levels,
}

/// No assignment means ordinary device access. An absent or unreadable assigned role means no agents.
pub(super) fn limit(c: &Connection, device: &str, ws: &str) -> Result<Option<AgentScope>> {
    let raw: Option<Option<String>> = c
        .prepare_cached(
            "SELECT r.agents FROM device_custom_role_assignments a
             LEFT JOIN device_custom_roles r ON r.id=a.role_id AND r.workspace_id=a.workspace_id
             WHERE a.device_id=? AND a.workspace_id=?",
        )?
        .query_row(params![device, ws], |r| r.get(0))
        .optional()?;
    Ok(raw.map(|value| {
        AgentScope(value.and_then(|value| serde_json::from_str(&value).ok()).unwrap_or_default())
    }))
}

fn row(r: &Row<'_>) -> chausar_kernel::rusqlite::Result<DeviceCustomRole> {
    let raw: String = r.get(2)?;
    Ok(DeviceCustomRole {
        id: r.get(0)?,
        name: r.get(1)?,
        agents: serde_json::from_str(&raw).unwrap_or_default(),
        revision: r.get(3)?,
    })
}

fn checked(c: &Connection, workspace: &str, review: &CustomRoleReview) -> Result<DeviceCustomRole> {
    let role = c
        .query_row(
            "SELECT id,name,agents,revision FROM device_custom_roles WHERE workspace_id=? AND id=?",
            params![workspace, review.id],
            row,
        )
        .optional()?
        .ok_or_else(|| Error::not_found("role", &review.id))?;
    if role.revision != review.revision {
        return Err(Error::conflict("This custom role changed. Review it again."));
    }
    Ok(role)
}

fn list(c: &Connection, ws: &str) -> Result<DeviceCustomRoles> {
    chausar_kernel::base::workspace(c, ws)?;
    let mut roles = c.prepare(
        "SELECT id,name,agents,revision FROM device_custom_roles WHERE workspace_id=? ORDER BY name,id",
    )?;
    let mut assignments = c.prepare(
        "SELECT a.device_id,a.role_id FROM device_custom_role_assignments a
         JOIN devices d ON d.id=a.device_id
         WHERE a.workspace_id=? AND d.revoked_at IS NULL AND d.role!='owner'",
    )?;
    Ok(DeviceCustomRoles {
        roles: roles.query_map([ws], row)?.collect::<chausar_kernel::rusqlite::Result<_>>()?,
        assignments: assignments
            .query_map([ws], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<chausar_kernel::rusqlite::Result<_>>()?,
    })
}

fn save(c: &Ctx, mut i: SaveCustomRole) -> Result<Vec<String>> {
    let name = i.name.trim();
    if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
        return Err(Error::invalid("Give the custom role a name of up to 80 characters."));
    }
    let ws = &i.workspace_id;
    i.agents.retain(|_, level| *level > AgentLevel::None);
    c.write(|tx| {
        chausar_kernel::base::workspace(tx, ws)?;
        agent_access::validate(c, tx, ws, &i.agents)?;
        let prior = i.review.as_ref().map(|r| checked(tx, ws, r)).transpose()?;
        let id = prior.as_ref().map(|r| r.id.clone()).unwrap_or_else(|| new_id("drole"));
        let duplicate: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM device_custom_roles WHERE workspace_id=? AND name=? AND id!=?)",
            params![ws, name, id],
            |r| r.get(0),
        )?;
        if duplicate {
            return Err(Error::conflict("A custom role in this workspace already has that name."));
        }
        let agents = serde_json::to_string(&i.agents)?;
        let Some(prior) = prior else {
            tx.execute(
                "INSERT INTO device_custom_roles(id,workspace_id,name,agents) VALUES(?,?,?,?)",
                params![id, ws, name, agents],
            )?;
            roles_changed(tx, &id)?;
            return Ok(vec![]);
        };
        if prior.name == name && prior.agents == i.agents {
            return Ok(vec![]);
        }
        let mut members = tx.prepare(
            "SELECT a.device_id FROM device_custom_role_assignments a JOIN devices d ON d.id=a.device_id
             WHERE a.role_id=? AND a.workspace_id=? AND d.revoked_at IS NULL AND d.role!='owner'",
        )?;
        let members = members.query_map([&id, ws], |r| r.get::<_, String>(0))?;
        let before = members
            .map(|member| {
                let member = member?;
                let scope = agent_access::scope(tx, &member, ws)?;
                Ok((member, scope))
            })
            .collect::<Result<Vec<_>>>()?;
        tx.execute(
            "UPDATE device_custom_roles SET name=?,agents=?,revision=revision+1 WHERE id=?",
            params![name, agents, id],
        )?;
        roles_changed(tx, &id)?;
        let mut changed = vec![];
        for (device, scope) in before {
            if scope != agent_access::scope(tx, &device, ws)? {
                agent_access::changed(c, tx, &device, ws, scope.as_ref())?;
                changed.push(device);
            }
        }
        Ok(changed)
    })
}

fn apply(c: &Ctx, i: &ApplyCustomRole) -> Result<bool> {
    let ws = &i.workspace_id;
    let device = &i.device_id;
    c.write(|tx| {
        chausar_kernel::base::workspace(tx, ws)?;
        let kind: Option<String> = tx
            .query_row(
                "SELECT role FROM devices
                 WHERE id=? AND revoked_at IS NULL AND scim_user IS NULL AND platform IS NOT ?",
                params![device, chrome::PLATFORM],
                |r| r.get(0),
            )
            .optional()?;
        if !kind.is_some_and(|r| r == "member" || (r == "viewer" && i.role.is_none())) {
            return Err(Error::invalid("Choose a linked member device for this custom role."));
        }
        if !crate::teammates::theirs(tx, device)?.is_some_and(|scope| scope.contains(ws)) {
            return Err(Error::invalid("This device does not see that workspace."));
        }
        let current: Option<String> = tx
            .query_row(
                "SELECT role_id FROM device_custom_role_assignments WHERE device_id=? AND workspace_id=?",
                params![device, ws],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        if current.as_deref() != i.prior.as_ref().map(|r| r.id.as_str()) {
            return Err(Error::conflict("This device's custom role changed. Review it again."));
        }
        if let Some(review) = &i.prior {
            checked(tx, ws, review)?;
        }
        if let Some(review) = &i.role {
            let role = checked(tx, ws, review)?;
            agent_access::validate(c, tx, ws, &role.agents)?;
        }
        let chosen = i.role.as_ref().map(|r| r.id.as_str());
        if current.as_deref() == chosen {
            return Ok(false);
        }
        let prior = agent_access::scope(tx, device, ws)?;
        tx.execute(
            "INSERT INTO device_custom_role_assignments(device_id,workspace_id,role_id) VALUES(?,?,?)
             ON CONFLICT(device_id,workspace_id) DO UPDATE SET role_id=excluded.role_id",
            params![device, ws, chosen],
        )?;
        let actual = agent_access::scope(tx, device, ws)?.unwrap_or_default();
        if i.reviewed_agents != actual.0 {
            return Err(Error::conflict("This device's agent access changed. Review it again."));
        }
        tx.execute(
            "UPDATE device_custom_roles SET revision=revision+1 WHERE id=? OR id=?",
            params![current, chosen],
        )?;
        agent_access::changed(c, tx, device, ws, prior.as_ref())?;
        Ok(true)
    })
}

fn roles_changed(tx: &Tx, id: &str) -> Result<()> {
    tx.emit(NewEvent {
        workspace_id: None,
        topic: "devices".into(),
        kind: "custom_roles_changed".into(),
        entity_id: id.into(),
        data: json!({}),
    })?;
    Ok(())
}

pub(super) fn register(s: &mut Setup, sessions: Arc<Sessions>) {
    s.ops.add(
        Op::read("devices.custom_roles", "List custom roles for linked devices").ui_only().owner_only(),
        |c: Ctx, i: CustomRoleWorkspace| async move {
            owner_only(&c)?;
            c.read(|db| list(db, &i.workspace_id))
        },
    );
    let live = sessions.clone();
    s.ops.add(
        Op::new(Effect::Admin, "devices.save_custom_role", "Save a scoped custom role")
            .ui_only()
            .owner_only(),
        move |c: Ctx, i: SaveCustomRole| {
            let live = live.clone();
            async move {
                owner_only(&c)?;
                for id in save(&c, i)? {
                    live.drop_device(&id);
                }
                Ok(DONE)
            }
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "devices.apply_custom_role", "Apply or revoke a scoped custom role")
            .ui_only()
            .owner_only(),
        move |c: Ctx, i: ApplyCustomRole| {
            let sessions = sessions.clone();
            async move {
                owner_only(&c)?;
                if apply(&c, &i)? {
                    sessions.drop_device(&i.device_id);
                }
                Ok(DONE)
            }
        },
    );
}
