//! Only the owner can read the server's access history. Snapshot names here, never
//! in shared event payloads, so renames and removals don't rewrite past changes.
mod identity;
mod team;
use super::agent_access;
use chausar_kernel::kernel::OwnerDevices;
use chausar_kernel::people::agents::{AgentLevel, AgentScope};
use chausar_kernel::rusqlite::{OptionalExtension, params};
use chausar_kernel::{Actor, Code, Ctx, Empty, Error, Op, Result, Role, Setup, Tx};
use identity::AccessIdentity;
pub(super) use identity::reference;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
pub(super) use team::admin;

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
struct AccessScope {
    role: Role,
    /// For agent edits, only the affected workspace. Otherwise None means every workspace.
    rooms: Option<Vec<String>>,
    /// Ordinary role and workspace changes, grouped into the one decision.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    workspace_levels: Vec<WorkspaceLevelChange>,
    /// Assigned names at the time of a custom role edit. Server history only.
    #[serde(skip_serializing_if = "Option::is_none")]
    custom_roles: Option<Vec<String>>,
    /// Only in the granted scope of an agent edit recorded with level details.
    #[serde(skip_serializing_if = "Option::is_none")]
    agent_changes: Option<AgentAccessChanges>,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
struct AgentAccessChanges {
    levels: Vec<AgentLevelChange>,
    /// Present only if access to agents created later changed.
    new_agents_included: Option<bool>,
    /// A device limit can change without changing today's effective levels.
    device_limit: Option<DeviceLimitChange>,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum DeviceLimitChange {
    Set,
    Removed,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
struct AgentLevelChange {
    name: String,
    before: AgentLevel,
    after: AgentLevel,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
struct WorkspaceLevelChange {
    workspace: String,
    levels: Vec<AgentLevelChange>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct AccessChange {
    seq: i64,
    at: i64,
    kind: String,
    device: String,
    changed_by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    identity: Option<AccessIdentity>,
    prior: Option<AccessScope>,
    granted: Option<AccessScope>,
}

struct Grant {
    id: String,
    personal: Option<String>,
    name: String,
    role: Role,
    rooms: Option<String>,
    // Retain workspace IDs only during projection. Namesakes must never join two histories.
    levels: std::collections::BTreeMap<String, WorkspaceLevelChange>,
}

fn grant(tx: &Tx, id: &str) -> Result<Option<Grant>> {
    lookup(tx, id, false)
}

fn lookup(tx: &Tx, id: &str, include_revoked: bool) -> Result<Option<Grant>> {
    Ok(tx
        .query_row(
            "SELECT name,role,workspaces,team_room FROM devices WHERE id=? AND (? OR revoked_at IS NULL)",
            params![id, include_revoked],
            |r| {
                Ok(Grant {
                    id: id.to_string(),
                    personal: r.get(3)?,
                    name: r.get(0)?,
                    role: chausar_kernel::enum_col(r, "role")?,
                    rooms: r.get(2)?,
                    levels: Default::default(),
                })
            },
        )
        .optional()?)
}

impl Grant {
    fn scope(&self, tx: &Tx) -> Result<AccessScope> {
        let rooms = match self.rooms.as_deref() {
            None | Some("*") => None,
            Some(ids) => {
                let mut rooms = tx.prepare(
                    "SELECT substr(w.name,1,200) FROM json_each(?) s
                     JOIN workspaces w ON w.id=s.value ORDER BY w.name",
                )?;
                Some(
                    rooms
                        .query_map([ids], |r| r.get::<_, String>(0))?
                        .collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?,
                )
            }
        };
        Ok(AccessScope {
            role: self.role,
            rooms,
            workspace_levels: self.levels.values().cloned().collect(),
            custom_roles: None,
            agent_changes: None,
        })
    }
}

pub(crate) struct BeforeChange {
    grant: Grant,
    assignments: Vec<Assignment>,
}

struct Assignment {
    ws: String,
    explicit: bool,
    scope: Option<AgentScope>,
}

// A role alone can change every agent from Manage to View. Include rooms without
// individual assignments too. Some installations have no agents module.
fn assignments(tx: &Tx, id: &str) -> Result<Vec<Assignment>> {
    let mut q = tx.prepare(
        "SELECT workspace_id FROM device_custom_role_assignments WHERE device_id=?1
         UNION SELECT j.key FROM devices d, json_each(
             CASE WHEN json_valid(d.agent_access) THEN d.agent_access ELSE '{}' END
         ) j WHERE d.id=?1 ORDER BY 1",
    )?;
    let mut rooms = q
        .query_map([id], |r| Ok((r.get::<_, String>(0)?, true)))?
        .collect::<chausar_kernel::rusqlite::Result<std::collections::BTreeMap<_, _>>>()?;
    if tx.table_exists(None, "agents")? {
        let mut q = tx.prepare("SELECT DISTINCT workspace_id FROM agents")?;
        for room in q.query_map([], |r| r.get::<_, String>(0))? {
            rooms.entry(room?).or_insert(false);
        }
    }
    rooms
        .into_iter()
        .map(|(ws, explicit)| {
            let scope = agent_access::scope(tx, id, &ws)?;
            Ok(Assignment { ws, explicit, scope })
        })
        .collect()
}

pub(crate) fn current(tx: &Tx, id: &str) -> Result<Option<BeforeChange>> {
    let Some(grant) = grant(tx, id)? else { return Ok(None) };
    // A damaged assignment must not prevent the owner from withdrawing access.
    let assignments = assignments(tx, id).unwrap_or_else(|e| {
        record(Err(e));
        vec![]
    });
    Ok(Some(BeforeChange { grant, assignments }))
}

pub(crate) fn changed(tx: &Tx, c: &Ctx, id: &str, prior: Option<BeforeChange>) -> Result<()> {
    let (Some(BeforeChange { grant: old, assignments }), Some(mut new)) = (prior, grant(tx, id)?) else {
        return Ok(());
    };
    let kind = if old.role != new.role {
        "role"
    } else if old.rooms != new.rooms {
        "workspaces"
    } else {
        return Ok(());
    };
    super::team_admin::end(tx, id)?;
    for Assignment { ws, explicit, scope: before } in assignments {
        record(agent_access::scope(tx, id, &ws).and_then(|after| {
            if explicit {
                return agent_edit(
                    tx,
                    c,
                    &ws,
                    (&old, before.as_ref()),
                    (&new, after.as_ref()),
                    Edit::Membership,
                );
            }
            if before == after && (before.is_some() || ordinary(old.role) == ordinary(new.role)) {
                return Ok(());
            }
            let levels = differences(tx, &ws, (old.role, before.as_ref()), (new.role, after.as_ref()))?;
            if !levels.is_empty() {
                let workspace = room_name(tx, &ws)?;
                new.levels.insert(ws, WorkspaceLevelChange { workspace, levels });
            }
            Ok(())
        }));
    }
    add(tx, kind, &new.name, c.authenticated_device(), Some(&old), Some(&new))
}

pub(super) enum Edit {
    Membership,
    Limit(DeviceLimitChange),
    Roles(Vec<String>),
}

pub(super) fn roles(tx: &Tx, id: &str, ws: &str) -> Result<Vec<String>> {
    let mut q = tx.prepare(
        "SELECT r.name FROM device_custom_role_grants g JOIN device_custom_roles r
         ON r.workspace_id=g.workspace_id AND r.id=g.role_id
         WHERE g.device_id=? AND g.workspace_id=? ORDER BY r.name,r.id",
    )?;
    Ok(q.query_map([id, ws], |r| r.get(0))?.collect::<chausar_kernel::rusqlite::Result<_>>()?)
}

// Record the effective levels used by enforcement, never the requested maximum or a role in
// isolation. A missing scope is ordinary access. An empty scope hides even future agents.
pub(super) fn agents(
    tx: &Tx,
    c: &Ctx,
    id: &str,
    ws: &str,
    prior: Option<&AgentScope>,
    granted: Option<&AgentScope>,
    edit: Edit,
) -> Result<()> {
    let Some(now) = grant(tx, id)? else { return Ok(()) };
    agent_edit(tx, c, ws, (&now, prior), (&now, granted), edit)
}

fn ordinary(role: Role) -> AgentLevel {
    if role == Role::Viewer { AgentLevel::View } else { AgentLevel::Manage }
}

fn room_name(tx: &Tx, ws: &str) -> Result<String> {
    Ok(tx.query_row("SELECT substr(name,1,200) FROM workspaces WHERE id=?", [ws], |r| r.get(0))?)
}

fn differences(
    tx: &Tx,
    ws: &str,
    (old_role, prior): (Role, Option<&AgentScope>),
    (new_role, granted): (Role, Option<&AgentScope>),
) -> Result<Vec<AgentLevelChange>> {
    let mut levels = Vec::new();
    // Match the review's short suffix only for ambiguous names, including unchanged namesakes.
    let mut q = tx.prepare(
        "SELECT id,substr(name,1,200),count(*) OVER (PARTITION BY substr(name,1,200))
         FROM agents WHERE workspace_id=? ORDER BY name,id",
    )?;
    let mut rows = q.query([ws])?;
    while let Some(row) = rows.next()? {
        let agent: String = row.get(0)?;
        let before = prior.map_or(ordinary(old_role), |s| s.level(&agent));
        let after = granted.map_or(ordinary(new_role), |s| s.level(&agent));
        if before != after {
            let mut name: String = row.get(1)?;
            if row.get::<_, i64>(2)? > 1 {
                name = distinguish(&name, &agent);
            }
            levels.push(AgentLevelChange { name, before, after });
        }
    }
    Ok(levels)
}

fn agent_edit(
    tx: &Tx,
    c: &Ctx,
    ws: &str,
    (old, prior): (&Grant, Option<&AgentScope>),
    (now, granted): (&Grant, Option<&AgentScope>),
    edit: Edit,
) -> Result<()> {
    let id = &now.id;
    let old_role = old.role;
    let (device_limit, prior_roles, current_roles) = match edit {
        Edit::Membership => {
            if prior == granted && (prior.is_some() || ordinary(old_role) == ordinary(now.role)) {
                return Ok(());
            }
            (None, None, None)
        }
        Edit::Limit(limit) => (Some(limit), None, None),
        Edit::Roles(before) => {
            let after = roles(tx, id, ws)?;
            if before.is_empty() && after.is_empty() && prior == granted {
                return Ok(());
            }
            (None, Some(before), Some(after))
        }
    };
    let levels = differences(tx, ws, (old_role, prior), (now.role, granted))?;
    let new_agents_included = (prior.is_none() != granted.is_none()).then_some(granted.is_none());
    let effective = !levels.is_empty() || new_agents_included.is_some() || device_limit.is_some();
    if !effective && prior_roles.is_none() {
        return Ok(());
    }
    let duplicate: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM devices WHERE name=? AND id!=? AND revoked_at IS NULL)",
        params![now.name, id],
        |r| r.get(0),
    )?;
    let device = if duplicate { distinguish(&now.name, id) } else { now.name.clone() };
    let room = room_name(tx, ws)?;
    let scope = |role, custom_roles, agent_changes| AccessScope {
        role,
        rooms: Some(vec![room.clone()]),
        workspace_levels: vec![],
        custom_roles,
        agent_changes,
    };
    let changes = AgentAccessChanges { levels, new_agents_included, device_limit };
    let after = scope(now.role, current_roles, Some(changes));
    // Only project effective access. A renamed or overlapping role by itself
    // tells a delegate nothing about permissions in the shared room.
    if effective && let Some(team) = now.team(tx)? {
        record(team.levels(tx, c, id, ws, old_role, &after));
    }
    let by = c.authenticated_device();
    let identity = AccessIdentity::server(tx, old, by)?;
    insert(tx, "agents", &device, by, Some(identity), Some(scope(old_role, prior_roles, None)), Some(after))
}

fn distinguish(name: &str, id: &str) -> String {
    match id.get(id.len().saturating_sub(6)..).filter(|_| id.len() > 6) {
        Some(short) => format!("{name} · {short}"),
        None => name.to_owned(),
    }
}

pub(super) fn joined(tx: &Tx, id: &str) -> Result<()> {
    if let Some(new) = grant(tx, id)? {
        add(tx, "joined", &new.name, None, None, Some(&new))?;
    }
    Ok(())
}

pub(crate) fn removed(tx: &Tx, id: &str, by: Option<&str>, kind: &str) -> Result<()> {
    super::team_admin::end(tx, id)?;
    let Some(old) = lookup(tx, id, true)? else { return Ok(()) };
    add(tx, kind, &old.name, by, Some(&old), None)
}

pub(super) fn confirmed(tx: &Tx, c: &Ctx, id: &str) -> Result<()> {
    if let Some(new) = grant(tx, id)? {
        add(tx, "confirmed", &new.name, c.authenticated_device(), None, Some(&new))?;
    }
    Ok(())
}

pub(super) fn directory(tx: &Tx, kind: &str, label: &str) {
    record(add(tx, kind, label, None, None, None));
}

fn add(
    tx: &Tx,
    kind: &str,
    name: &str,
    by: Option<&str>,
    prior: Option<&Grant>,
    granted: Option<&Grant>,
) -> Result<()> {
    record(team::membership(tx, kind, prior, granted));
    let before = prior.map(|g| g.scope(tx)).transpose()?;
    let after = granted.map(|g| g.scope(tx)).transpose()?;
    let identity = prior.or(granted).map(|g| AccessIdentity::server(tx, g, by)).transpose()?;
    insert(tx, kind, name, by, identity, before, after)
}

fn insert(
    tx: &Tx,
    kind: &str,
    name: &str,
    by: Option<&str>,
    identity: Option<AccessIdentity>,
    prior: Option<AccessScope>,
    granted: Option<AccessScope>,
) -> Result<()> {
    let actor: Option<String> =
        tx.query_row("SELECT substr(name,1,200) FROM devices WHERE id=?", [by], |r| r.get(0)).optional()?;
    let identity = identity.map(|i| serde_json::to_string(&i)).transpose()?;
    let before = prior.map(|g| serde_json::to_string(&g)).transpose()?;
    let after = granted.map(|g| serde_json::to_string(&g)).transpose()?;
    tx.execute(
        "INSERT INTO device_access_history(at,kind,device,changed_by,prior,granted,identity)
         VALUES(?,?,substr(?,1,200),?,?,?,?)",
        params![tx.now, kind, name, actor, before, after, identity],
    )?;
    tx.execute(
        "DELETE FROM device_access_history WHERE seq <=
        (SELECT seq FROM device_access_history ORDER BY seq DESC LIMIT 1 OFFSET 500)",
        [],
    )?;
    Ok(())
}

// Recording history must never prevent a device from losing access.
pub(crate) fn record(result: Result<()>) {
    if result.is_err() {
        tracing::warn!("Could not save a device access change");
    }
}

pub(super) fn register(s: &mut Setup) {
    team::register(s);
    s.ops.add(
        Op::read("devices.history", "Review changes to device access").ui_only().owner_only(),
        |c: Ctx, _: Empty| async move {
            let denied = || Error::new(Code::Denied, "Only the owner can manage devices.");
            if !matches!(c.actor, Actor::Owner) || c.model_request().is_some() || c.approval().is_some() {
                return Err(denied());
            }
            c.read(|db| {
                // Check a paired owner against the same snapshot as the private history.
                let snapshot = db.unchecked_transaction()?;
                if c.is_paired() {
                    let device = c.authenticated_device().ok_or_else(denied)?;
                    let owners = c.k.ext::<OwnerDevices>().ok_or_else(denied)?;
                    if (owners.0)(&snapshot, device)?.is_none() {
                        return Err(denied());
                    }
                }
                let mut q = snapshot.prepare(
                    "SELECT seq,at,kind,device,changed_by,prior,granted,identity
                     FROM device_access_history ORDER BY seq DESC LIMIT 500",
                )?;
                let mut rows = q.query([])?;
                let mut changes = Vec::new();
                while let Some(row) = rows.next()? {
                    let scope = |col: usize| -> Result<Option<AccessScope>> {
                        Ok(row
                            .get::<_, Option<String>>(col)?
                            .map(|v| serde_json::from_str(&v))
                            .transpose()?)
                    };
                    let (Ok(prior), Ok(granted)) = (scope(5), scope(6)) else { continue };
                    changes.push(AccessChange {
                        seq: row.get(0)?,
                        at: row.get(1)?,
                        kind: row.get(2)?,
                        device: row.get(3)?,
                        changed_by: row.get(4)?,
                        identity: row
                            .get::<_, Option<String>>(7)?
                            .and_then(|v| serde_json::from_str(&v).ok()),
                        prior,
                        granted,
                    });
                }
                Ok(changes)
            })
        },
    );
}
