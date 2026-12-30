//! Additional paired devices are independent memberships. Only an explicit owner
//! choice can include one. A matching display name never links two devices.
use super::{AdminCandidate, agent_access, chrome, hash, stale};
use chausar_kernel::people::agents::AgentLevel;
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Result, Role};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub(in crate::devices) type Selection = BTreeMap<String, Vec<String>>;

#[derive(Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub(in crate::devices) struct AdminAgent {
    pub id: String,
    pub name: String,
    pub level: AgentLevel,
    pub archived: bool,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub(in crate::devices) struct AdminTarget {
    pub device_id: String,
    pub member: String,
    pub team_member: bool,
    #[serde(skip)]
    #[schemars(skip)]
    room: Option<String>,
    pub role: Role,
    pub created_at: i64,
    pub includes_future: bool,
    pub roles: Vec<String>,
    pub agents: Vec<AdminAgent>,
    // Also binds the exact room and device incarnation, including change-then-restore edits.
    pub identity: String,
    pub revision: String,
}

pub(in crate::devices) fn roster(db: &Connection, ws: &str, now: i64) -> Result<Vec<AdminTarget>> {
    let agents = db
        .prepare("SELECT id,name,state='archived' FROM agents WHERE workspace_id=? ORDER BY name,id")?
        .query_map([ws], |r| {
            Ok(AdminAgent { id: r.get(0)?, name: r.get(1)?, archived: r.get(2)?, level: AgentLevel::None })
        })?
        .collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?;
    // No directory accounts, broad grants, other businesses, or private device
    // names for saved members. Pending invitations require the owner to act first.
    let mut q = db.prepare(
        "SELECT d.id,d.role,d.created_at,d.team_room,d.handoff_revision,
         CASE d.team_room WHEN t.first_id THEN t.first_name WHEN t.second_id THEN t.second_name ELSE d.name END,
         (SELECT max(seq) FROM events WHERE topic='devices' AND kind='updated' AND entity_id=d.id)
         FROM device_teams t JOIN devices d ON d.id!='host'
         WHERE t.shared_id=?1 AND d.role IN ('member','viewer') AND d.revoked_at IS NULL
           AND d.scim_user IS NULL AND d.platform IS NOT ?2
           AND json_array_length(CASE WHEN json_valid(d.workspaces) THEN d.workspaces END)
               =CASE WHEN d.team_room IS NULL THEN 1 ELSE 2 END
           AND EXISTS (SELECT 1 FROM json_each(d.workspaces) WHERE value=?1)
           AND (d.team_room IS NULL OR (d.team_room IN (t.first_id,t.second_id)
             AND EXISTS (SELECT 1 FROM json_each(d.workspaces) WHERE value=d.team_room)
             AND NOT EXISTS (SELECT 1 FROM pairings WHERE team_room=d.team_room
                 AND used_at IS NULL AND expires_at>?3)))
         ORDER BY d.id",
    )?;
    let mut roles = db.prepare(
        "SELECT r.id,r.name,r.revision FROM device_custom_role_grants g
         JOIN device_custom_roles r ON r.id=g.role_id AND r.workspace_id=g.workspace_id
         WHERE g.device_id=? AND g.workspace_id=? ORDER BY r.id",
    )?;
    let mut rows = q.query(params![ws, chrome::PLATFORM, now])?;
    let mut result = Vec::new();
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let role: Role = chausar_kernel::enum_col(row, "role")?;
        let room: Option<String> = row.get(3)?;
        let chosen = agent_access::scope(db, &id, ws)?;
        let ordinary = if role == Role::Viewer { AgentLevel::View } else { AgentLevel::Manage };
        let mut levels = agents.clone();
        for a in &mut levels {
            a.level = chosen.as_ref().map_or(ordinary, |s| s.level(&a.id));
        }
        let identity = hash(&serde_json::to_string(&(ws, &id, &room, row.get::<_, i64>(4)?))?);
        let grants = roles
            .query_map(params![id, ws], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))
            })?
            .collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?;
        let revision = hash(&serde_json::to_string(&(
            &identity,
            &levels,
            &grants,
            row.get::<_, Option<i64>>(6)?,
            chosen.is_none(),
        ))?);
        result.push(AdminTarget {
            device_id: id,
            member: row.get(5)?,
            team_member: room.is_some(),
            room,
            role,
            created_at: row.get(2)?,
            includes_future: chosen.is_none(),
            roles: grants.into_iter().map(|(_, name, _)| name).collect(),
            agents: levels,
            identity,
            revision,
        });
    }
    Ok(result)
}

impl AdminTarget {
    // Both the owner picker and the write transaction exclude every device
    // linked to the manager. A standalone pairing has no room.
    pub(super) fn selectable_by(&self, admin: &AdminCandidate) -> bool {
        self.device_id != admin.device_id
            && self.room.as_ref().is_none_or(|room| room == &admin.other_room)
            && self.agents.iter().any(|a| a.level != AgentLevel::None)
    }
}

pub(super) fn select(
    admin: &AdminCandidate,
    roster: &[AdminTarget],
    selected: Selection,
) -> Result<Vec<AdminTarget>> {
    if selected.is_empty() {
        return Err(stale());
    }
    selected
        .into_iter()
        .map(|(id, ids)| {
            let mut target = roster.iter().find(|t| t.device_id == id).ok_or_else(stale)?.clone();
            if ids.is_empty() || !target.selectable_by(admin) {
                return Err(stale());
            }
            target.room = None;
            target.agents.retain(|a| ids.contains(&a.id) && a.level != AgentLevel::None);
            if target.agents.len() != ids.len() {
                return Err(stale());
            }
            Ok(target)
        })
        .collect()
}
