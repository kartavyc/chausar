//! A saved teammate is identified by the confirmed personal room, never a display name.
//! Use the same roster as removal, but only narrow the shared room's agent grants.
use super::{ReviewedDevice, ReviewedInvite, owner, plan, stale};
use crate::devices::{
    Sessions,
    agent_access::{self, Access, Levels},
    chrome, hash,
    history::DeviceLimitChange,
    team_admin, teams,
};
use chausar_kernel::people::agents::AgentLevel;
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{Ctx, DONE, Effect, Op, Result, Role, Setup, Tx};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

mod scoped;

const LIMITED: &str = "team_agents_limited";

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReviewTeamAgents {
    personal_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct LimitTeamAgents {
    personal_id: String,
    revision: String,
    /// An explicit ceiling for every reviewed agent, including "none".
    limits: Levels,
}

#[derive(Serialize, JsonSchema)]
struct TeamAgentChoice {
    id: String,
    name: String,
    archived: bool,
    maximum: AgentLevel,
}

#[derive(Serialize, JsonSchema)]
struct TeamAgentDevice {
    device: ReviewedDevice,
    roles: Vec<String>,
    /// Effective after combining custom roles, direct limits and the paired role.
    levels: Levels,
    includes_future: bool,
    /// The direct limit already matches today's effective grants.
    fixed: bool,
    live: usize,
}

#[derive(Serialize, JsonSchema)]
struct TeamAgentReview {
    revision: String,
    workspace_id: String,
    workspace_name: String,
    personal_id: String,
    member_name: String,
    agents: Vec<TeamAgentChoice>,
    devices: Vec<TeamAgentDevice>,
    invites: Vec<ReviewedInvite>,
}

// Bind the decision to this owner login without returning an account identifier.
fn reviewer(c: &Ctx, db: &Connection, now: i64) -> Result<String> {
    owner(c, db)?;
    let (device, owner_revision) = match c.authenticated_device() {
        Some(id) => (
            id,
            Some(db.query_row("SELECT handoff_revision FROM devices WHERE id=?", [id], |r| {
                r.get::<_, i64>(0)
            })?),
        ),
        None if c.is_host_owner() => ("host", None),
        None => return Err(stale()),
    };
    let generation: Option<String> = db
        .query_row(
            "SELECT generation FROM account_sessions WHERE device=?1 AND started_at<=?2 AND expires_at>?2",
            params![device, now],
            |r| r.get(0),
        )
        .optional()?;
    Ok(hash(&serde_json::to_string(&(
        device,
        owner_revision,
        generation,
        crate::account::desktop_scope(db, now)?.1,
    ))?))
}

fn direct(db: &Connection, id: &str) -> Result<Access> {
    let raw: Option<String> =
        db.query_row("SELECT agent_access FROM devices WHERE id=?", [id], |r| r.get(0))?;
    // Never repair a malformed deny-all by accidentally opening the other workspaces.
    raw.map(|v| serde_json::from_str(&v).map_err(|_| stale())).transpose().map(Option::unwrap_or_default)
}

fn review(db: &Connection, ws: &str, personal: &str, now: i64, by: &str) -> Result<TeamAgentReview> {
    let team = plan(db, ws, personal, now)?.review;
    if team.devices.is_empty() {
        return Err(stale());
    }
    let mut agents = db
        .prepare("SELECT id,name,state='archived' FROM agents WHERE workspace_id=? ORDER BY name,id")?
        .query_map([ws], |r| {
            Ok(TeamAgentChoice {
                id: r.get(0)?,
                name: r.get(1)?,
                archived: r.get(2)?,
                maximum: AgentLevel::None,
            })
        })?
        .collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?;

    let mut devices = Vec::new();
    let mut bindings = Vec::new();
    let mut roles = db.prepare(
        "SELECT r.id,r.name,r.revision FROM device_custom_role_grants g
         JOIN device_custom_roles r ON r.id=g.role_id AND r.workspace_id=g.workspace_id
         WHERE g.device_id=? AND g.workspace_id=? ORDER BY r.id",
    )?;
    for device in team.devices {
        if device.platform.as_deref() == Some(chrome::PLATFORM) {
            return Err(stale());
        }
        let chosen = agent_access::scope(db, &device.id, ws)?;
        let ordinary = if device.role == Role::Viewer { AgentLevel::View } else { AgentLevel::Manage };
        let mut levels = Levels::new();
        for agent in &mut agents {
            let level = chosen.as_ref().map_or(ordinary, |s| s.level(&agent.id));
            agent.maximum = agent.maximum.max(level);
            if level != AgentLevel::None {
                levels.insert(agent.id.clone(), level);
            }
        }
        let manual = direct(db, &device.id)?.remove(ws);
        let grants = roles
            .query_map(params![device.id, ws], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))
            })?
            .collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?;
        // Catch change-then-restore edits as well. Session counts are informational only.
        let last: Option<i64> = db.query_row(
            "SELECT max(seq) FROM events WHERE entity_id=? AND topic='devices' AND kind='updated'",
            [&device.id],
            |r| r.get(0),
        )?;
        devices.push(TeamAgentDevice {
            device,
            roles: grants.iter().map(|(_, name, _)| name.clone()).collect(),
            fixed: manual.as_ref() == Some(&levels),
            levels,
            includes_future: chosen.is_none(),
            live: 0,
        });
        bindings.push((manual, grants, last));
    }
    let revision = hash(&serde_json::to_string(&(LIMITED, by, team.revision, &agents, &devices, bindings))?);
    Ok(TeamAgentReview {
        revision,
        workspace_id: ws.into(),
        workspace_name: team.workspace_name,
        personal_id: personal.into(),
        member_name: team.member_name,
        agents,
        devices,
        invites: team.invites,
    })
}

fn apply(c: &Ctx, tx: &Tx, ws: &str, i: &LimitTeamAgents) -> Result<Vec<String>> {
    let by = reviewer(c, tx, tx.now)?;
    apply_reviewed(c, tx, ws, i, &by)
}

fn apply_reviewed(c: &Ctx, tx: &Tx, ws: &str, i: &LimitTeamAgents, by: &str) -> Result<Vec<String>> {
    let receipt = hash(&serde_json::to_string(&(LIMITED, by, ws, &i.personal_id, &i.revision, &i.limits))?);
    if tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM events WHERE topic='devices' AND kind=? AND entity_id=?)",
        params![LIMITED, receipt],
        |r| r.get::<_, bool>(0),
    )? {
        return Ok(vec![]);
    }
    let current = review(tx, ws, &i.personal_id, tx.now, by)?;
    if (!matches!(c.actor, chausar_kernel::Actor::Owner) && !current.invites.is_empty())
        || current.revision != i.revision
        || i.limits.len() != current.agents.len()
        || current.agents.iter().any(|a| i.limits.get(&a.id).is_none_or(|level| *level > a.maximum))
    {
        return Err(stale());
    }
    let mut affected = Vec::new();
    for d in current.devices {
        let id = d.device.id;
        let mut limits = d.levels;
        limits.retain(|agent, level| {
            *level = (*level).min(i.limits[agent]);
            *level != AgentLevel::None
        });
        let mut access = direct(tx, &id)?;
        if access.get(ws) == Some(&limits) {
            continue;
        }
        let before = agent_access::scope(tx, &id, ws)?;
        access.insert(ws.into(), limits);
        tx.execute(
            "UPDATE devices SET agent_access=? WHERE id=?",
            params![serde_json::to_string(&access)?, id],
        )?;
        agent_access::changed_with_limit(c, tx, &id, ws, before.as_ref(), Some(DeviceLimitChange::Set))?;
        affected.push(id);
    }
    if affected.is_empty() {
        return Err(stale());
    }
    // Changing limits retires sponsored codes. Retire the rest of this reviewed roster too.
    for invite in current.invites {
        if tx.execute(
            "UPDATE pairings SET expires_at=?1 WHERE id=?2 AND expires_at>?1",
            params![tx.now, invite.id],
        )? > 0
        {
            teams::changed(tx, "cancelled", &invite.id)?;
        }
    }
    teams::changed(tx, LIMITED, &receipt)?;
    Ok(affected)
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReviewDelegatedAccess {
    target: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct LimitDelegatedAccess {
    target: Option<String>,
    revision: String,
    limits: Levels,
}

// Keep owner-only fields out of the delegated contract, including fields added later.
#[derive(Serialize, JsonSchema)]
struct DelegatedAgentReview {
    target: Option<String>,
    targets: Option<Vec<scoped::DelegatedTarget>>,
    revision: String,
    workspace_id: String,
    workspace_name: String,
    member_name: String,
    agents: Vec<TeamAgentChoice>,
    devices: Vec<DelegatedAgentDevice>,
}

#[derive(Serialize, JsonSchema)]
struct DelegatedAgentDevice {
    device: TeamDeviceLabel,
    roles: Vec<String>,
    levels: Levels,
    includes_future: bool,
    fixed: bool,
}

#[derive(Serialize, JsonSchema)]
struct TeamDeviceLabel {
    /// Short display suffix. Never accepted as a target.
    id: String,
    name: String,
    role: Role,
    created_at: i64,
}

fn shared_only(review: TeamAgentReview) -> Result<DelegatedAgentReview> {
    // An owner has to resolve outstanding invitations before a delegate can act.
    if !review.invites.is_empty() {
        return Err(stale());
    }
    let mut devices = Vec::new();
    for d in review.devices {
        let id = d.device.id;
        devices.push(DelegatedAgentDevice {
            device: TeamDeviceLabel {
                id: id.get(id.len().saturating_sub(6)..).ok_or_else(stale)?.to_owned(),
                name: review.member_name.clone(),
                role: d.device.role,
                created_at: d.device.created_at,
            },
            roles: d.roles,
            levels: d.levels,
            includes_future: d.includes_future,
            fixed: d.fixed,
        });
    }
    Ok(DelegatedAgentReview {
        target: None,
        targets: None,
        revision: review.revision,
        workspace_id: review.workspace_id,
        workspace_name: review.workspace_name,
        member_name: review.member_name,
        agents: review.agents,
        devices,
    })
}

pub(super) fn register(s: &mut Setup, sessions: Arc<Sessions>) {
    s.ops.add(
        Op::read("team_access.review", "Review a teammate’s access to shared agents").ui_only().owner_only(),
        |c: Ctx, i: ReviewDelegatedAccess| async move {
            let ws = c.workspace()?;
            c.read(|db| {
                let db = db.unchecked_transaction()?;
                let grant = team_admin::delegation(&c, &db)?;
                if grant.targets.is_some() {
                    return scoped::review(&db, ws, c.k.now(), &grant, i.target.as_deref());
                }
                if i.target.is_some() {
                    return Err(stale());
                }
                shared_only(review(&db, ws, &grant.other_room, c.k.now(), &grant.revision)?)
            })
        },
    );
    let delegated = sessions.clone();
    s.ops.add(
        Op::new(Effect::Admin, "team_access.limit", "Reduce a teammate’s access to shared agents").ui_only(),
        move |c: Ctx, i: LimitDelegatedAccess| {
            let sessions = delegated.clone();
            async move {
                let ws = c.workspace()?;
                let affected = c.write(|tx| {
                    let grant = team_admin::delegation(&c, tx)?;
                    if grant.targets.is_some() {
                        return scoped::apply(&c, tx, ws, &grant, i);
                    }
                    if i.target.is_some() {
                        return Err(stale());
                    }
                    let (by, personal_id) = (grant.revision, grant.other_room);
                    let change = LimitTeamAgents { personal_id, revision: i.revision, limits: i.limits };
                    apply_reviewed(&c, tx, ws, &change, &by)
                })?;
                for id in affected {
                    sessions.drop_device(&id);
                }
                Ok(DONE)
            }
        },
    );
    let live = sessions.clone();
    s.ops.add(
        Op::read("devices.review_team_agents", "Review a teammate's agent access").ui_only().owner_only(),
        move |c: Ctx, i: ReviewTeamAgents| {
            let live = live.clone();
            async move {
                let ws = c.workspace()?;
                let mut result = c.read(|db| {
                    let snapshot = db.unchecked_transaction()?;
                    let now = c.k.now();
                    let by = reviewer(&c, &snapshot, now)?;
                    review(&snapshot, ws, &i.personal_id, now, &by)
                })?;
                for d in &mut result.devices {
                    d.live = live.count(&d.device.id);
                }
                Ok(result)
            }
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "devices.limit_team_agents", "Limit a teammate's agent access")
            .ui_only()
            .owner_only(),
        move |c: Ctx, i: LimitTeamAgents| {
            let sessions = sessions.clone();
            async move {
                let ws = c.workspace()?;
                for id in c.write(|tx| apply(&c, tx, ws, &i))? {
                    sessions.drop_device(&id);
                }
                Ok(DONE)
            }
        },
    );
}
