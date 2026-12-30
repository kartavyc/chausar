//! A manager selects a device by a grant-specific handle. Rebuild the same
//! view under the write lock. Neither an ID nor a name is authority.
use super::*;
use crate::devices::team_admin::{AdminTarget, Delegation};

#[derive(Serialize, JsonSchema)]
pub(super) struct DelegatedTarget {
    key: String,
    member: String,
    suffix: String,
}

struct Review {
    visible: DelegatedAgentReview,
    device: String,
    existing: Levels,
}

fn review_target(
    db: &Connection,
    ws: &str,
    now: i64,
    grant: &Delegation,
    key: Option<&str>,
) -> Result<Review> {
    let allowed = grant.targets.as_ref().ok_or_else(stale)?;
    let current = team_admin::roster(db, ws, now)?;
    let mut targets = Vec::new();
    let mut selected = None;
    for prior in allowed {
        let Some(device) = current.iter().find(|t| t.identity == prior.identity) else { continue };
        if device.includes_future && !prior.includes_future {
            continue;
        }
        let handle = hash(&serde_json::to_string(&(&grant.revision, &device.identity))?);
        if key.map_or(selected.is_none(), |k| k == handle) {
            selected = Some((prior, device, handle.clone()));
        }
        targets.push(DelegatedTarget {
            key: handle,
            member: device.member.clone(),
            suffix: suffix(device)?.into(),
        });
    }
    let (prior, device, target) = selected.ok_or_else(stale)?;
    let workspace_name: String =
        db.query_row("SELECT name FROM workspaces WHERE id=?", [ws], |r| r.get(0))?;
    let revision = hash(&serde_json::to_string(&(
        LIMITED,
        &grant.revision,
        &target,
        &workspace_name,
        &device.revision,
    ))?);
    let mut agents = Vec::new();
    let mut levels = Levels::new();
    let mut existing = Levels::new();
    for agent in &device.agents {
        if agent.level != AgentLevel::None {
            existing.insert(agent.id.clone(), agent.level);
        }
        // An owner raising a grant beyond the reviewed range takes it out of scope.
        if prior.agents.iter().any(|a| a.id == agent.id && agent.level <= a.level) {
            agents.push(TeamAgentChoice {
                id: agent.id.clone(),
                name: agent.name.clone(),
                archived: agent.archived,
                maximum: agent.level,
            });
            levels.insert(agent.id.clone(), agent.level);
        }
    }
    let visible = DelegatedAgentReview {
        revision,
        workspace_id: ws.into(),
        workspace_name,
        member_name: device.member.clone(),
        agents,
        target: Some(target),
        targets: Some(targets),
        devices: vec![DelegatedAgentDevice {
            device: TeamDeviceLabel {
                id: suffix(device)?.into(),
                name: device.member.clone(),
                role: device.role,
                created_at: device.created_at,
            },
            levels,
            roles: vec![],
            includes_future: device.includes_future,
            // Only an actual reduction can fix the device's limits.
            fixed: true,
        }],
    };
    Ok(Review { visible, device: device.device_id.clone(), existing })
}

fn suffix(device: &AdminTarget) -> Result<&str> {
    device.device_id.get(device.device_id.len().saturating_sub(6)..).ok_or_else(stale)
}

pub(super) fn review(
    db: &Connection,
    ws: &str,
    now: i64,
    grant: &Delegation,
    key: Option<&str>,
) -> Result<DelegatedAgentReview> {
    Ok(review_target(db, ws, now, grant, key)?.visible)
}

pub(super) fn apply(
    c: &Ctx,
    tx: &Tx,
    ws: &str,
    grant: &Delegation,
    i: LimitDelegatedAccess,
) -> Result<Vec<String>> {
    let key = i.target.as_deref().ok_or_else(stale)?;
    let receipt = hash(&serde_json::to_string(&(LIMITED, &grant.revision, ws, key, &i.revision, &i.limits))?);
    if tx
        .prepare_cached("SELECT 1 FROM events WHERE topic='devices' AND kind=? AND entity_id=?")?
        .exists(params![LIMITED, receipt])?
    {
        return Ok(vec![]);
    }
    let Review { visible, device, existing } = review_target(tx, ws, tx.now, grant, Some(key))?;
    if visible.revision != i.revision || i.limits.len() != visible.agents.len() {
        return Err(stale());
    }
    // Keep every unselected direct limit, even if a custom role currently masks it.
    // A first direct limit fixes today's effective access, as in the team editor.
    let mut access = direct(tx, &device)?;
    let limits = access.entry(ws.into()).or_insert(existing);
    let mut changed = false;
    for a in visible.agents {
        let level = *i.limits.get(&a.id).ok_or_else(stale)?;
        if level > a.maximum {
            return Err(stale());
        }
        if level < a.maximum {
            changed = true;
            if level == AgentLevel::None {
                limits.remove(&a.id);
            } else {
                limits.insert(a.id, level);
            }
        }
    }
    if !changed {
        return Err(stale());
    }
    let before = agent_access::scope(tx, &device, ws)?;
    tx.execute(
        "UPDATE devices SET agent_access=? WHERE id=?",
        params![serde_json::to_string(&access)?, device],
    )?;
    agent_access::changed_with_limit(c, tx, &device, ws, before.as_ref(), Some(DeviceLimitChange::Set))?;
    teams::changed(tx, LIMITED, &receipt)?;
    Ok(vec![device])
}
