//! Explicit agent grants on a linked device. The device and workspace restriction survives
//! removal of the last role. The kernel intersects the grants with the device's own limits.

mod removal;

use super::{Sessions, agent_access, chrome, history, owner_only};
use agent_access::Levels;
use chausar_kernel::people::agents::{AgentLevel, AgentScope};
use chausar_kernel::rusqlite::{Connection, OptionalExtension, Row, params};
use chausar_kernel::{Ctx, DONE, Effect, Error, NewEvent, Op, Result, Setup, Tx, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Deserialize, JsonSchema)]
struct CustomRoleWorkspace {
    workspace_id: String,
}

#[derive(Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
struct DeviceCustomRole {
    id: String,
    name: String,
    agents: Levels,
    revision: i64,
}

#[derive(Serialize, JsonSchema)]
struct DeviceCustomRoles {
    roles: Vec<DeviceCustomRole>,
    /// Legacy view of zero- and one-role assignments. Null marks closed access.
    assignments: BTreeMap<String, Option<String>>,
    /// Device ID to its explicit role IDs. An empty list keeps agent access closed.
    assignment_sets: BTreeMap<String, Vec<String>>,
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

#[derive(Deserialize, JsonSchema)]
struct ApplyCustomRoles {
    workspace_id: String,
    device_id: String,
    /// The full set reviewed before editing. Null means no previous assignment.
    prior: Option<Vec<CustomRoleReview>>,
    /// The full desired set. An empty list explicitly closes access to agents in this workspace.
    roles: Vec<CustomRoleReview>,
    reviewed_agents: Levels,
}

/// No assignment means ordinary device access. Unreadable or missing roles contribute no grants.
pub(super) fn limit(
    c: &Connection,
    device: &str,
    ws: &str,
    excluding: Option<&str>,
) -> Result<Option<AgentScope>> {
    let mut q = c.prepare_cached(
        "SELECT r.agents FROM device_custom_role_assignments a
         LEFT JOIN device_custom_role_grants g ON g.device_id=a.device_id AND g.workspace_id=a.workspace_id
           AND (?3 IS NULL OR g.role_id!=?3)
         LEFT JOIN device_custom_roles r ON r.workspace_id=g.workspace_id AND r.id=g.role_id
         WHERE a.device_id=?1 AND a.workspace_id=?2",
    )?;
    let mut rows = q.query(params![device, ws, excluding])?;
    let mut combined: Option<Levels> = None;
    while let Some(row) = rows.next()? {
        let levels = combined.get_or_insert_with(Levels::new);
        let raw: Option<String> = row.get(0)?;
        if let Some(grants) = raw.and_then(|v| serde_json::from_str::<Levels>(&v).ok()) {
            for (id, level) in grants {
                let strongest = levels.entry(id).or_insert(AgentLevel::None);
                *strongest = (*strongest).max(level);
            }
        }
    }
    combined.map(|levels| scoped_agents(c, ws, levels).map(AgentScope)).transpose()
}

/// A saved role may outlive an agent. The role only grants access to agents still in this workspace.
fn scoped_agents(c: &Connection, ws: &str, mut levels: Levels) -> Result<Levels> {
    levels.retain(|_, level| *level > AgentLevel::None);
    if levels.is_empty() {
        return Ok(levels);
    }
    let mut lookup = c.prepare_cached("SELECT 1 FROM agents WHERE workspace_id=? AND id=?")?;
    let mut scoped = Levels::new();
    for (id, level) in levels {
        if lookup.exists(params![ws, id])? {
            scoped.insert(id, level);
        }
    }
    Ok(scoped)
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

fn assignment(c: &Connection, device: &str, ws: &str) -> Result<Option<BTreeSet<String>>> {
    let mut q = c.prepare_cached(
        "SELECT g.role_id FROM device_custom_role_assignments a
         LEFT JOIN device_custom_role_grants g ON g.device_id=a.device_id AND g.workspace_id=a.workspace_id
         WHERE a.device_id=? AND a.workspace_id=?",
    )?;
    let mut rows = q.query(params![device, ws])?;
    let mut current = None;
    while let Some(row) = rows.next()? {
        let roles = current.get_or_insert_with(BTreeSet::new);
        if let Some(id) = row.get::<_, Option<String>>(0)? {
            roles.insert(id);
        }
    }
    Ok(current)
}

fn members(c: &Connection, ws: &str, role: &str) -> Result<Vec<(String, String)>> {
    let mut q = c.prepare(
        "SELECT d.id,d.name FROM device_custom_role_grants g JOIN devices d ON d.id=g.device_id
         WHERE g.workspace_id=? AND g.role_id=? ORDER BY d.id",
    )?;
    Ok(q.query_map([ws, role], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<chausar_kernel::rusqlite::Result<_>>()?)
}

fn list(c: &Connection, ws: &str) -> Result<DeviceCustomRoles> {
    chausar_kernel::base::workspace(c, ws)?;
    let mut roles = c.prepare(
        "SELECT id,name,agents,revision FROM device_custom_roles WHERE workspace_id=? ORDER BY name,id",
    )?;
    let roles = roles
        .query_map([ws], row)?
        .map(|role| {
            let mut role = role?;
            role.agents = scoped_agents(c, ws, role.agents)?;
            Ok(role)
        })
        .collect::<Result<_>>()?;
    let mut q = c.prepare(
        "SELECT a.device_id,g.role_id FROM device_custom_role_assignments a
         JOIN devices d ON d.id=a.device_id
         LEFT JOIN device_custom_role_grants g ON g.device_id=a.device_id AND g.workspace_id=a.workspace_id
         WHERE a.workspace_id=? AND d.revoked_at IS NULL AND d.role!='owner' ORDER BY a.device_id,g.role_id",
    )?;
    let mut rows = q.query([ws])?;
    let mut assignment_sets = BTreeMap::<String, Vec<String>>::new();
    while let Some(row) = rows.next()? {
        let list = assignment_sets.entry(row.get(0)?).or_default();
        if let Some(id) = row.get::<_, Option<String>>(1)? {
            list.push(id);
        }
    }
    let assignments = assignment_sets
        .iter()
        .filter(|(_, roles)| roles.len() <= 1)
        .map(|(device, roles)| (device.clone(), roles.first().cloned()))
        .collect();
    Ok(DeviceCustomRoles { roles, assignments, assignment_sets })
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
        let before = members(tx, ws, &id)?
            .into_iter()
            .map(|(device, _)| {
                let scope = agent_access::scope(tx, &device, ws)?;
                let roles = history::roles(tx, &device, ws)?;
                Ok((device, scope, roles))
            })
            .collect::<Result<Vec<_>>>()?;
        tx.execute(
            "UPDATE device_custom_roles SET name=?,agents=?,revision=revision+1 WHERE id=?",
            params![name, agents, id],
        )?;
        roles_changed(tx, &id)?;
        let mut changed = vec![];
        for (device, scope, roles) in before {
            if scope != agent_access::scope(tx, &device, ws)? {
                agent_access::changed(c, tx, &device, ws, scope.as_ref(), roles)?;
                changed.push(device);
            } else if prior.name != name
                && crate::teammates::theirs(tx, &device)?.is_some_and(|t| t.contains(ws))
            {
                history::record(history::agents(
                    tx,
                    c,
                    &device,
                    ws,
                    scope.as_ref(),
                    scope.as_ref(),
                    history::Edit::Roles(roles),
                ));
            }
        }
        Ok(changed)
    })
}

fn review_ids(reviews: &[CustomRoleReview]) -> Result<BTreeSet<String>> {
    let ids: BTreeSet<_> = reviews.iter().map(|r| r.id.clone()).collect();
    if ids.len() != reviews.len() {
        return Err(Error::invalid("Choose each custom role only once."));
    }
    Ok(ids)
}

fn apply(c: &Ctx, i: &ApplyCustomRoles, legacy: bool) -> Result<bool> {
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
        if !kind.is_some_and(|r| r == "member" || (r == "viewer" && i.roles.is_empty())) {
            return Err(Error::invalid("Choose a linked member device for this custom role."));
        }
        if !crate::teammates::theirs(tx, device)?.is_some_and(|scope| scope.contains(ws)) {
            return Err(Error::invalid("This device does not see that workspace."));
        }
        let current = assignment(tx, device, ws)?;
        let prior = i.prior.as_deref().map(review_ids).transpose()?;
        let matches = current == prior
            || (legacy && prior.is_none() && current.as_ref().is_some_and(BTreeSet::is_empty));
        if !matches {
            return Err(Error::conflict("This device's custom role changed. Review it again."));
        }
        let chosen = review_ids(&i.roles)?;
        for review in i.prior.iter().flatten() {
            checked(tx, ws, review)?;
        }
        for review in &i.roles {
            let role = checked(tx, ws, review)?;
            if legacy {
                agent_access::validate(c, tx, ws, &role.agents)?;
            }
        }
        let before = agent_access::scope(tx, device, ws)?;
        let roles = history::roles(tx, device, ws)?;
        let had_assignment = current.is_some();
        let current = current.unwrap_or_default();
        let changed = current != chosen || (!had_assignment && !legacy);
        if changed {
            tx.execute(
                "INSERT INTO device_custom_role_assignments(device_id,workspace_id) VALUES(?,?)
                 ON CONFLICT(device_id,workspace_id) DO NOTHING",
                params![device, ws],
            )?;
            for id in current.difference(&chosen) {
                tx.execute(
                    "DELETE FROM device_custom_role_grants WHERE device_id=? AND workspace_id=? AND role_id=?",
                    params![device, ws, id],
                )?;
            }
            for id in chosen.difference(&current) {
                tx.execute(
                    "INSERT INTO device_custom_role_grants(device_id,workspace_id,role_id) VALUES(?,?,?)",
                    params![device, ws, id],
                )?;
            }
        }
        let actual = agent_access::scope(tx, device, ws)?.unwrap_or_default();
        if (changed || !legacy) && i.reviewed_agents != actual.0 {
            return Err(Error::conflict("This device's agent access changed. Review it again."));
        }
        if changed {
            for id in current.symmetric_difference(&chosen) {
                tx.execute("UPDATE device_custom_roles SET revision=revision+1 WHERE id=?", [id])?;
            }
            agent_access::changed(c, tx, device, ws, before.as_ref(), roles)?;
        }
        Ok(changed)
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
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                list(&snapshot, &i.workspace_id)
            })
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
    let live = sessions.clone();
    s.ops.add(
        Op::new(Effect::Admin, "devices.apply_custom_role", "Apply or revoke a scoped custom role")
            .ui_only()
            .owner_only(),
        move |c: Ctx, i: ApplyCustomRole| {
            let live = live.clone();
            async move {
                owner_only(&c)?;
                let input = ApplyCustomRoles {
                    workspace_id: i.workspace_id,
                    device_id: i.device_id,
                    prior: i.prior.map(|role| vec![role]),
                    roles: i.role.into_iter().collect(),
                    reviewed_agents: i.reviewed_agents,
                };
                if apply(&c, &input, true)? {
                    live.drop_device(&input.device_id);
                }
                Ok(DONE)
            }
        },
    );
    let live = sessions.clone();
    s.ops.add(
        Op::new(Effect::Admin, "devices.apply_custom_roles", "Change a device's custom roles")
            .ui_only()
            .owner_only(),
        move |c: Ctx, i: ApplyCustomRoles| {
            let live = live.clone();
            async move {
                owner_only(&c)?;
                if apply(&c, &i, false)? {
                    live.drop_device(&i.device_id);
                }
                Ok(DONE)
            }
        },
    );
    removal::register(s, sessions);
}
