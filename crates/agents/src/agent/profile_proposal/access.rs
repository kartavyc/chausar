//! The shared save may restrict access. Only the owner can subsequently apply the
//! exact increases, once, to the same saved profile and AI connections.
use super::*;
use chausar_kernel::base::{WorkspaceState, workspace};

const ALLOWED: &str = "profile_access_allowed";

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AllowProfileAccess {
    id: String,
    approval_id: String,
    seen: String,
}

/// Keep reductions in the first save. A replacement tool list that also adds tools
/// needs a decision as a whole: an empty intersection would mean *every* tool.
pub(super) fn separate(old: &Agent, patch: &mut AgentUpdate) -> Option<AgentUpdate> {
    let before = &old.profile;
    let mut grant = AgentUpdate { id: old.id.clone(), ..Default::default() };
    if patch.autonomy.is_some_and(|level| level > before.autonomy) {
        grant.autonomy = patch.autonomy.take();
    }
    if patch.network == Some(true) && !before.network {
        grant.network = patch.network.take();
    }
    if !crate::toolbox::unrestricted(&before.tools)
        && patch.tools.as_ref().is_some_and(|tools| {
            tools.is_empty() || tools.iter().any(|name| !crate::only::within(Some(&before.tools), name))
        })
    {
        grant.tools = patch.tools.take();
    }
    (grant.autonomy.is_some() || grant.network.is_some() || grant.tools.is_some()).then_some(grant)
}

/// A portrait and private notices can be finished in either order. Neither changes
/// authority. A scheduled AI becoming active is still the same reviewed choice.
pub(super) fn revision(c: &Ctx, db: &Connection, agent: &Agent) -> Result<String> {
    let mut profile = agent.profile.clone();
    let configured = ProfileProposal::configured_ai(agent);
    super::super::set_ai(&mut profile, &configured);
    let connections = ai::configured_stamps(c, db, agent)?;
    // A settings edit followed by a reversal is still a different review.
    let edit: Option<i64> = db.query_row(
        "SELECT max(seq) FROM events WHERE workspace_id=? AND topic='agents' AND entity_id=?
           AND (kind<>'updated' OR json_type(data,'$.name') IS NOT NULL)",
        params![agent.workspace_id, agent.id],
        |row| row.get(0),
    )?;
    let scope = json!([
        agent.workspace_id,
        agent.id,
        agent.name,
        agent.state,
        profile,
        agent.required_ai,
        connections,
        edit
    ]);
    Ok(hex::encode(Sha256::digest(scope.to_string())))
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(Effect::Admin, "agents.allow_profile_access", "Allow the reviewed increase in agent access")
            .ui_only(),
        |c: Ctx, i: AllowProfileAccess| async move {
            super::super::management::owner(&c)?;
            let ws = c.workspace()?;
            crate::run::revocation::save(&c, &i.id, true, |tx| {
                let a = approval::get(tx, &i.approval_id)?;
                if a.workspace_id != ws
                    || a.tool != OP
                    || a.state != ApprovalState::Done
                    || a.facts.object_id.as_deref() != Some(&i.id)
                    || a.facts.bound.as_deref() != Some(&i.seen)
                    || a.expires_at <= tx.now
                    || workspace(tx, ws)?.state != WorkspaceState::Active
                {
                    return Err(stale());
                }
                let old = target(tx, ws, &i.id)?;
                let proof = tx
                    .prepare_cached(
                        "SELECT 1 FROM events e WHERE workspace_id=?1 AND entity_id=?2 AND topic='approvals'
                      AND kind=?3 AND data->>'$.agent_id'=?4 AND data->>'$.request'=?5
                      AND data->>'$.review'=?6 AND data->>'$.access'=?7
                      AND NOT EXISTS (SELECT 1 FROM events WHERE workspace_id=?1 AND entity_id=?2
                         AND topic='approvals' AND kind=?8)",
                    )?
                    .exists(params![
                        ws,
                        a.id,
                        COMMITTED,
                        i.id,
                        request_digest(&a)?,
                        i.seen,
                        revision(&c, tx, &old)?,
                        ALLOWED
                    ])?;
                if !proof {
                    return Err(stale());
                }
                let proposal: ProfileProposal = chausar_kernel::op::parse(a.input)?;
                let grant = separate(&old, &mut proposal.patch(&old)).ok_or_else(stale)?;
                validate(&c, tx, ws, &old, &grant, false)?;
                let saved = update(tx, ws, grant, None)?;
                tx.emit(NewEvent::new(ws, "approvals", ALLOWED, &a.id, json!({"agent_id":i.id})))?;
                Ok((old, saved))
            })
            .await?;
            Ok(DONE)
        },
    );
}
