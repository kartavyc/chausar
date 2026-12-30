use super::{CustomRoleReview, DeviceCustomRole, Levels, assignment, checked, members, roles_changed};
use crate::devices::{Sessions, agent_access, owner_only};
use chausar_kernel::people::agents::AgentScope;
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Ctx, DONE, Effect, Error, Op, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Deserialize, JsonSchema)]
struct PreviewRemoval {
    workspace_id: String,
    review: CustomRoleReview,
}

#[derive(Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
struct RemovalPreview {
    role: DeviceCustomRole,
    members: Vec<MemberImpact>,
}

#[derive(Deserialize, Serialize, JsonSchema, PartialEq, Eq)]
struct MemberImpact {
    device_id: String,
    device_name: String,
    /// Whether the device's current workspace and paired role still use these grants.
    active: bool,
    remaining_roles: Vec<String>,
    before: Levels,
    after: Levels,
}

#[derive(Deserialize, JsonSchema)]
struct RemoveRole {
    workspace_id: String,
    /// The exact role and membership impact returned by the preview.
    preview: RemovalPreview,
}

fn preview(c: &Connection, ws: &str, review: &CustomRoleReview) -> Result<RemovalPreview> {
    chausar_kernel::base::workspace(c, ws)?;
    let mut role = checked(c, ws, review)?;
    role.agents = super::scoped_agents(c, ws, role.agents)?;
    let members = members(c, ws, &role.id)?
        .into_iter()
        .map(|(device_id, device_name)| {
            let before = agent_access::scope(c, &device_id, ws)?;
            let active = before.is_some()
                && crate::teammates::theirs(c, &device_id)?.is_some_and(|scope| scope.contains(ws));
            let mut remaining = assignment(c, &device_id, ws)?.unwrap_or_default();
            remaining.remove(&role.id);
            Ok(MemberImpact {
                before: before.unwrap_or_default().0,
                after: agent_access::scope_excluding(c, &device_id, ws, Some(&role.id))?
                    .unwrap_or_default()
                    .0,
                device_id,
                device_name,
                active,
                remaining_roles: remaining.into_iter().collect(),
            })
        })
        .collect::<Result<_>>()?;
    Ok(RemovalPreview { role, members })
}

fn remove(c: &Ctx, i: &RemoveRole) -> Result<Vec<String>> {
    let ws = &i.workspace_id;
    let id = &i.preview.role.id;
    c.write(|tx| {
        let review = CustomRoleReview { id: id.clone(), revision: i.preview.role.revision };
        let actual = preview(tx, ws, &review)?;
        if actual != i.preview {
            return Err(Error::conflict("This role's effect on devices changed. Review the removal again."));
        }
        let before = actual
            .members
            .into_iter()
            .filter(|m| m.active)
            .map(|m| {
                let roles = super::history::roles(tx, &m.device_id, ws)?;
                Ok((m, roles))
            })
            .collect::<Result<Vec<_>>>()?;
        // The foreign key removes the grants and keeps the empty restriction record.
        tx.execute("DELETE FROM device_custom_roles WHERE workspace_id=? AND id=?", params![ws, id])?;
        roles_changed(tx, id)?;
        let mut affected = vec![];
        for (member, roles) in before {
            agent_access::changed(c, tx, &member.device_id, ws, Some(&AgentScope(member.before)), roles)?;
            affected.push(member.device_id);
        }
        Ok(affected)
    })
}

pub(super) fn register(s: &mut Setup, sessions: Arc<Sessions>) {
    s.ops.add(
        Op::read("devices.preview_remove_custom_role", "Review removing a custom role")
            .ui_only()
            .owner_only(),
        |c: Ctx, i: PreviewRemoval| async move {
            owner_only(&c)?;
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                preview(&snapshot, &i.workspace_id, &i.review)
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "devices.remove_custom_role", "Remove a custom role").ui_only().owner_only(),
        move |c: Ctx, i: RemoveRole| {
            let sessions = sessions.clone();
            async move {
                owner_only(&c)?;
                for id in remove(&c, &i)? {
                    sessions.drop_device(&id);
                }
                Ok(DONE)
            }
        },
    );
}
