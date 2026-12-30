//! Only the owner can read the server's access history. Snapshot names here, never
//! in shared event payloads, so renames and removals don't rewrite past changes.
mod team;
use super::agent_access;
use chausar_kernel::kernel::OwnerDevices;
use chausar_kernel::people::agents::{AgentLevel, AgentScope};
use chausar_kernel::rusqlite::{OptionalExtension, params};
use chausar_kernel::{Actor, Code, Ctx, Empty, Error, Op, Result, Role, Setup, Tx};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
pub(super) use team::admin;

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
struct AccessScope {
    role: Role,
    /// For agent edits, only the affected workspace. Otherwise None means every workspace.
    rooms: Option<Vec<String>>,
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

#[derive(Serialize, Deserialize, JsonSchema)]
struct AccessChange {
    seq: i64,
    at: i64,
    kind: String,
    device: String,
    changed_by: Option<String>,
    prior: Option<AccessScope>,
    granted: Option<AccessScope>,
}

struct Grant {
    id: String,
    personal: Option<String>,
    name: String,
    role: Role,
    rooms: Option<String>,
}

fn grant(tx: &Tx, id: &str) -> Result<Option<Grant>> {
    Ok(tx
        .query_row(
            "SELECT name,role,workspaces,team_room FROM devices WHERE id=? AND revoked_at IS NULL",
            [id],
            |r| {
                Ok(Grant {
                    id: id.to_string(),
                    personal: r.get(3)?,
                    name: r.get(0)?,
                    role: chausar_kernel::enum_col(r, "role")?,
                    rooms: r.get(2)?,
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
        Ok(AccessScope { role: self.role, rooms, agent_changes: None })
    }
}

pub(crate) struct BeforeChange {
    grant: Grant,
    assignments: Vec<(String, Option<AgentScope>)>,
}

// Ordinary workspace access is already described by the role and room list. For rooms with
// individual assignments, a role change can cap or restore just some of the saved levels.
fn assignments(tx: &Tx, id: &str) -> Result<Vec<(String, Option<AgentScope>)>> {
    let mut q = tx.prepare(
        "SELECT workspace_id FROM device_custom_role_assignments WHERE device_id=?1
         UNION SELECT j.key FROM devices d, json_each(
             CASE WHEN json_valid(d.agent_access) THEN d.agent_access ELSE '{}' END
         ) j WHERE d.id=?1 ORDER BY 1",
    )?;
    q.query_map([id], |r| r.get::<_, String>(0))?
        .map(|ws| {
            let ws = ws?;
            let scope = agent_access::scope(tx, id, &ws)?;
            Ok((ws, scope))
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
    let (Some(BeforeChange { grant: old, assignments }), Some(new)) = (prior, grant(tx, id)?) else {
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
    for (ws, before) in assignments {
        record(agent_access::scope(tx, id, &ws).and_then(|after| {
            agent_edit(tx, c, id, &ws, (old.role, before.as_ref()), (&new, after.as_ref()), None)
        }));
    }
    add(tx, kind, &new.name, c.authenticated_device(), Some(&old), Some(&new))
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
    device_limit: Option<DeviceLimitChange>,
) -> Result<()> {
    let Some(now) = grant(tx, id)? else { return Ok(()) };
    agent_edit(tx, c, id, ws, (now.role, prior), (&now, granted), device_limit)
}

fn agent_edit(
    tx: &Tx,
    c: &Ctx,
    id: &str,
    ws: &str,
    (old_role, prior): (Role, Option<&AgentScope>),
    (now, granted): (&Grant, Option<&AgentScope>),
    device_limit: Option<DeviceLimitChange>,
) -> Result<()> {
    if prior == granted && device_limit.is_none() {
        return Ok(());
    }
    let ordinary = |role| if role == Role::Viewer { AgentLevel::View } else { AgentLevel::Manage };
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
        let after = granted.map_or(ordinary(now.role), |s| s.level(&agent));
        if before != after {
            let mut name: String = row.get(1)?;
            if row.get::<_, i64>(2)? > 1 {
                name = distinguish(&name, &agent);
            }
            levels.push(AgentLevelChange { name, before, after });
        }
    }
    let new_agents_included = (prior.is_none() != granted.is_none()).then_some(granted.is_none());
    if levels.is_empty() && new_agents_included.is_none() && device_limit.is_none() {
        return Ok(());
    }
    let duplicate: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM devices WHERE name=? AND id!=? AND revoked_at IS NULL)",
        params![now.name, id],
        |r| r.get(0),
    )?;
    let device = if duplicate { distinguish(&now.name, id) } else { now.name.clone() };
    let room: String =
        tx.query_row("SELECT substr(name,1,200) FROM workspaces WHERE id=?", [ws], |r| r.get(0))?;
    let scope = |role, agent_changes| AccessScope { role, rooms: Some(vec![room.clone()]), agent_changes };
    let changes = AgentAccessChanges { levels, new_agents_included, device_limit };
    let after = scope(now.role, Some(changes));
    if let Some(team) = now.team(tx)? {
        record(team.levels(tx, c, id, ws, old_role, &after));
    }
    insert(tx, "agents", &device, c.authenticated_device(), Some(scope(old_role, None)), Some(after))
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

pub(super) fn removed(tx: &Tx, id: &str, by: Option<&str>, kind: &str) -> Result<()> {
    super::team_admin::end(tx, id)?;
    let old = tx.query_row("SELECT name,role,workspaces,team_room FROM devices WHERE id=?", [id], |r| {
        Ok(Grant {
            id: id.to_string(),
            personal: r.get(3)?,
            name: r.get(0)?,
            role: chausar_kernel::enum_col(r, "role")?,
            rooms: r.get(2)?,
        })
    })?;
    add(tx, kind, &old.name, by, Some(&old), None)
}

pub(super) fn confirmed(tx: &Tx, c: &Ctx, id: &str) -> Result<()> {
    if let Some(new) = grant(tx, id)? {
        add(tx, "confirmed", &new.name, c.protected_device(), None, Some(&new))?;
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
    insert(tx, kind, name, by, before, after)
}

fn insert(
    tx: &Tx,
    kind: &str,
    name: &str,
    by: Option<&str>,
    prior: Option<AccessScope>,
    granted: Option<AccessScope>,
) -> Result<()> {
    let actor: Option<String> =
        tx.query_row("SELECT substr(name,1,200) FROM devices WHERE id=?", [by], |r| r.get(0)).optional()?;
    let before = prior.map(|g| serde_json::to_string(&g)).transpose()?;
    let after = granted.map(|g| serde_json::to_string(&g)).transpose()?;
    tx.execute(
        "INSERT INTO device_access_history(at,kind,device,changed_by,prior,granted)
         VALUES(?,?,substr(?,1,200),?,?,?)",
        params![tx.now, kind, name, actor, before, after],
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
            if !matches!(c.actor, Actor::Owner) {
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
                    "SELECT seq,at,kind,device,changed_by,prior,granted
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
                        prior,
                        granted,
                    });
                }
                Ok(changes)
            })
        },
    );
}
