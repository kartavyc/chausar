//! Which agents a paired device may use in a workspace it already has. The owner gives each agent a
//! level; an agent without one, also one added later, does not exist for that device. This only
//! narrows: the role and the workspaces stay the ceiling, and a device with no choice is as before.
//! The kernel enforces it (`chausar_kernel::people::agents`).
//!
//! Stored in `devices.agent_access` as JSON, workspace to agent to level. A workspace that is not
//! there has no choice. Anything that cannot be read is a choice of nobody.

use super::{Sessions, custom_roles, history, owner_only};
use chausar_kernel::people::agents::{AgentInWorkspace, AgentLevel, AgentScope, AgentsNarrowed};
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{Ctx, DONE, Effect, Error, NewEvent, Op, Result, Role, Setup, Tx};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::Arc;

pub const MIGRATION: &str = "ALTER TABLE devices ADD COLUMN agent_access TEXT;";

/// Workspace to agent to level.
pub(super) type Access = BTreeMap<String, Levels>;
pub(super) type Levels = BTreeMap<String, AgentLevel>;

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct SetAgents {
    pub id: String,
    /// One of the workspaces the device sees.
    pub workspace_id: String,
    /// The agents it may use there and how far. One left out is hidden from it. Without a list this
    /// device limit is removed, and its paired role and any custom role decide again.
    #[serde(default)]
    pub agents: Option<Levels>,
    /// Older clients supplied no snapshot. New editors must not undo a concurrent team limit.
    #[serde(default)]
    pub review: Option<DeviceAgentReview>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct DeviceAgentReview {
    pub role: Role,
    pub agents: Option<Levels>,
}

/// For the kernel: the choice for `device` in `ws`, `None` when there is none.
pub(super) fn scope(c: &Connection, device: &str, ws: &str) -> Result<Option<AgentScope>> {
    scope_excluding(c, device, ws, None)
}

/// The same device limits with one role omitted, for an owner's removal preview.
pub(super) fn scope_excluding(
    c: &Connection,
    device: &str,
    ws: &str,
    excluding_role: Option<&str>,
) -> Result<Option<AgentScope>> {
    let row: Option<(String, Option<String>)> = c
        .prepare_cached("SELECT role, agent_access FROM devices WHERE id=?")?
        .query_row([device], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    // Saved work and links can outlive a device or its workspace access.
    if !crate::teammates::theirs(c, device)?.is_some_and(|t| t.contains(ws)) {
        return Ok(Some(AgentScope::default()));
    }
    let Some((role, raw)) = row.filter(|(role, _)| role != "owner") else { return Ok(None) };
    let manual = match raw.as_deref().map(serde_json::from_str::<Access>) {
        None => None,
        Some(Ok(mut all)) => all.remove(ws).map(AgentScope),
        Some(Err(_)) => return Ok(Some(AgentScope::default())),
    };
    let combined = match (custom_roles::limit(c, device, ws, excluding_role)?, manual) {
        (Some(mut role), Some(manual)) => {
            role.0.retain(|id, level| {
                *level = (*level).min(manual.level(id));
                *level > AgentLevel::None
            });
            Some(role)
        }
        (role, manual) => role.or(manual),
    };
    Ok(combined.map(|mut chosen| {
        if role != "member" {
            for level in chosen.0.values_mut() {
                *level = (*level).min(AgentLevel::View);
            }
        }
        chosen
    }))
}

pub(super) fn validate(c: &Ctx, tx: &Tx, ws: &str, chosen: &Levels) -> Result<()> {
    let validate = c.k.ext::<AgentInWorkspace>();
    for id in chosen.keys() {
        if !validate.as_ref().map(|check| (check.0)(tx, ws, id)).transpose()?.unwrap_or(false) {
            return Err(Error::not_found("agent", id));
        }
    }
    Ok(())
}

/// Pairing another device can only copy settings for the two rooms being granted.
/// Copy the restriction even if there are zero roles. Otherwise removing the last
/// role on the first device would open every agent on the next one.
pub(super) fn inherit(tx: &Tx, source: &str, id: &str, rooms: [&str; 2]) -> Result<()> {
    let raw: Option<String> =
        tx.query_row("SELECT agent_access FROM devices WHERE id=?", [source], |r| r.get(0))?;
    if let Some(raw) = raw {
        let mut access: Access = serde_json::from_str(&raw)
            .unwrap_or_else(|_| rooms.into_iter().map(|ws| (ws.to_owned(), Levels::new())).collect());
        access.retain(|ws, _| rooms.contains(&ws.as_str()));
        tx.execute(
            "UPDATE devices SET agent_access=? WHERE id=?",
            params![serde_json::to_string(&access)?, id],
        )?;
    }
    for ws in rooms {
        tx.execute(
            "INSERT INTO device_custom_role_assignments(device_id,workspace_id)
             SELECT ?,workspace_id FROM device_custom_role_assignments WHERE device_id=? AND workspace_id=?",
            params![id, source, ws],
        )?;
        tx.execute(
            "INSERT INTO device_custom_role_grants(device_id,workspace_id,role_id)
             SELECT ?,workspace_id,role_id FROM device_custom_role_grants WHERE device_id=? AND workspace_id=?",
            params![id, source, ws],
        )?;
        // An owner reviewing a role edit must see the new device before saving it.
        tx.execute(
            "UPDATE device_custom_roles SET revision=revision+1 WHERE workspace_id=?1 AND id IN
             (SELECT role_id FROM device_custom_role_grants WHERE device_id=?2 AND workspace_id=?1)",
            params![ws, id],
        )?;
    }
    Ok(())
}

/// How the choice is shown to the owner.
pub(super) fn shown(raw: &str) -> Access {
    serde_json::from_str(raw).unwrap_or_default()
}

fn less(before: Option<&AgentScope>, after: Option<&AgentScope>) -> bool {
    match (before, after) {
        (_, None) => false,
        (None, Some(_)) => true,
        (Some(b), Some(a)) => b.0.iter().any(|(id, level)| a.level(id) < *level),
    }
}

pub(super) fn changed(
    c: &Ctx,
    tx: &Tx,
    id: &str,
    ws: &str,
    prior: Option<&AgentScope>,
    roles: Vec<String>,
) -> Result<()> {
    apply_change(c, tx, id, ws, prior, history::Edit::Roles(roles))
}

pub(super) fn changed_with_limit(
    c: &Ctx,
    tx: &Tx,
    id: &str,
    ws: &str,
    prior: Option<&AgentScope>,
    limit: history::DeviceLimitChange,
) -> Result<()> {
    apply_change(c, tx, id, ws, prior, history::Edit::Limit(limit))
}

fn apply_change(
    c: &Ctx,
    tx: &Tx,
    id: &str,
    ws: &str,
    prior: Option<&AgentScope>,
    edit: history::Edit,
) -> Result<()> {
    let granted = scope(tx, id, ws)?;
    if less(prior, granted.as_ref())
        && let Some(AgentsNarrowed(end_work)) = c.k.ext::<AgentsNarrowed>().as_deref()
    {
        end_work(tx, id, ws)?;
    }
    if granted.is_some()
        && tx
            .prepare_cached("SELECT 1 FROM device_team_admins WHERE shared_id=? AND device_id=?")?
            .exists([ws, id])?
    {
        super::team_admin::end(tx, id)?;
    }
    super::invites::cancel_sponsored(tx, id)?;
    history::record(history::agents(tx, c, id, ws, prior, granted.as_ref(), edit));
    tx.emit(NewEvent {
        workspace_id: None,
        topic: "devices".into(),
        kind: "updated".into(),
        entity_id: id.into(),
        data: json!({ "agents": true }),
    })?;
    Ok(())
}

fn set(c: &Ctx, i: &SetAgents) -> Result<bool> {
    // Kept as chosen: no entry is the same as `none`, so it is not written down.
    let chosen = i.agents.as_ref().map(|a| {
        a.iter()
            .filter(|(_, l)| **l > AgentLevel::None)
            .map(|(k, l)| (k.clone(), *l))
            .collect::<BTreeMap<_, _>>()
    });
    c.write(|tx| {
        let row: Option<(Role, Option<String>)> = tx
            .query_row(
                "SELECT role, agent_access FROM devices WHERE id=? AND revoked_at IS NULL",
                [&i.id],
                |r| Ok((chausar_kernel::enum_col(r, "role")?, r.get(1)?)),
            )
            .optional()?;
        let Some((role, raw)) = row else { return Err(Error::not_found("device", &i.id)) };
        if role == Role::Owner {
            return Err(Error::invalid("A device with the owner role can use every agent.")
                .recovery("Make it a member or a viewer first."));
        }
        chausar_kernel::base::workspace(tx, &i.workspace_id)?;
        if !crate::teammates::theirs(tx, &i.id)?.is_some_and(|t| t.contains(&i.workspace_id)) {
            return Err(Error::invalid("This device does not see that workspace.")
                .recovery("Give it the workspace first, then choose its agents."));
        }
        if role != Role::Member && chosen.iter().flat_map(BTreeMap::values).any(|l| *l > AgentLevel::View) {
            return Err(Error::invalid("A viewer can only read an agent's chats.")
                .recovery("Make this device a member first, or choose reading only."));
        }
        if let Some(chosen) = &chosen {
            validate(c, tx, &i.workspace_id, chosen)?;
        }
        let prior = scope(tx, &i.id, &i.workspace_id)?;
        // An unreadable choice hid every agent everywhere. Start again from this one, and keep the
        // other workspaces shut by leaving nobody chosen in them.
        let mut all = match raw.as_deref().map(serde_json::from_str::<Access>) {
            None => Access::new(),
            Some(Ok(all)) => all,
            Some(Err(_)) => {
                let mut q = tx.prepare("SELECT id FROM workspaces")?;
                q.query_map([], |r| Ok((r.get(0)?, BTreeMap::new())))?
                    .collect::<chausar_kernel::rusqlite::Result<Access>>()?
            }
        };
        if let Some(review) = &i.review
            && (role != review.role || all.get(&i.workspace_id) != review.agents.as_ref())
        {
            return Err(Error::conflict("This device's agent access changed. Review it again."));
        }
        match &chosen {
            Some(a) => all.insert(i.workspace_id.clone(), a.clone()),
            None => all.remove(&i.workspace_id),
        };
        let next = (!all.is_empty()).then(|| serde_json::to_string(&all)).transpose()?;
        if next == raw {
            return Ok(false);
        }
        tx.execute("UPDATE devices SET agent_access=? WHERE id=?", params![next, i.id])?;
        let limit = if chosen.is_some() {
            history::DeviceLimitChange::Set
        } else {
            history::DeviceLimitChange::Removed
        };
        changed_with_limit(c, tx, &i.id, &i.workspace_id, prior.as_ref(), limit)?;
        Ok(true)
    })
}

pub(super) fn register(s: &mut Setup, sessions: Arc<Sessions>) {
    s.agent_scope(scope);
    s.ops.add(
        Op::new(Effect::Admin, "devices.set_agents", "Change which agents a device can use")
            .describe("Choose the agents a paired person can use in a workspace they already see, and whether they read, chat with or manage each one. Agents left out are hidden from them. Their open connections end.")
            .ui_only(),
        move |c: Ctx, i: SetAgents| {
            let sessions = sessions.clone();
            async move {
                owner_only(&c)?;
                if set(&c, &i)? {
                    sessions.drop_device(&i.id);
                }
                Ok(DONE)
            }
        },
    );
}
