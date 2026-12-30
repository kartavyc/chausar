//! Only a direct host owner can change the server ceiling or an agent exception.
use super::{AgentState, in_workspace};
use crate::run::{self, flow};
use chausar_kernel::{Code, Ctx, Effect, Error, Kernel, Op, Result, Setup, Tx};
use chausar_server::script_access::{Policy, RoutineBinding, ScriptAccess, ScriptChoice};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::Deserialize;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct GetScriptAccess {
    agent_id: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetScriptAccess {
    previous: ScriptAccess,
    choice: ScriptChoice,
}

fn policy(c: &Ctx, db: &Connection, agent: Option<&str>) -> Result<Policy> {
    if !c.is_host_owner() || c.approval().is_some() || c.is_local_script() || c.model_request().is_some() {
        return Err(Error::new(
            Code::Denied,
            "Only the owner on this computer can change local script access.",
        ));
    }
    if let Some(id) = agent
        && in_workspace(db, c.workspace()?, id)?.state == AgentState::Archived
    {
        return Err(Error::not_found("agent", id));
    }
    Policy::read(db)
}

// A script's workflow may wait for an approval before asking, then wait again for a model slot.
pub(crate) fn check_routine(k: &Kernel, tx: &Tx, ws: &str, occurrence: &str, agent: &str) -> Result<()> {
    if let Some(lookup) = k.ext::<RoutineBinding>()
        && let Some(binding) = (lookup.0)(k, tx, ws, occurrence, agent)?
    {
        binding.check(tx, agent)?;
    }
    Ok(())
}

fn stop_disabled(k: &Kernel, tx: &Tx, policy: &Policy, agent: Option<&str>) -> Result<Vec<run::Run>> {
    let candidates = run::many(
        tx,
        &format!(
            "(state IN {} OR id IN (
                SELECT child.root_run_id FROM approvals a JOIN runs child ON child.id=a.actor->>'$.run_id'
                WHERE a.actor->>'$.kind'='agent' AND a.state IN ('pending','approved')
             )) AND (?1 IS NULL OR agent_id=?1) AND
             ((kind='chat' AND key GLOB 'model-client:*' AND conversation_id IN
                (SELECT id FROM conversations WHERE origin GLOB 'model-client:*'))
              OR (kind='ask' AND actor->>'$.workflow_id' GLOB 'rtn_*'))",
            run::OPEN
        ),
        [agent],
    )?;
    let lookup = k.ext::<RoutineBinding>();
    let mut roots = Vec::new();
    let mut stop = Vec::new();
    for r in candidates {
        if policy.enabled(&r.agent_id) {
            continue;
        }
        if r.kind != run::RunKind::Chat {
            let (Some(id), Some(lookup)) = (crate::ask::routine_run(&r.actor), &lookup) else { continue };
            if matches!((lookup.0)(k, tx, &r.workspace_id, id, &r.agent_id), Ok(None)) {
                continue;
            }
        }
        roots.push(r.id.clone());
        if r.state.is_open() {
            stop.push(r);
        }
    }
    if roots.is_empty() {
        return Ok(vec![]);
    }
    run::revocation::revoke_script_approvals(tx, &roots)?;
    flow::stop_all(tx, stop, "Local scripts are off for this agent.", false)
}

fn save(c: &Ctx, input: SetScriptAccess) -> Result<ScriptAccess> {
    let agent = input.previous.agent_id.as_deref();
    let (view, stopped) = c.write(|tx| {
        let mut policy = policy(c, tx, agent)?;
        policy.change(tx, &input.previous, input.choice)?;
        let view = policy.view(agent);
        let stopped = if input.previous.effective_on && !view.effective_on {
            stop_disabled(&c.k, tx, &policy, agent)?
        } else {
            vec![]
        };
        Ok((view, stopped))
    })?;
    if let Some(live) = c.k.ext::<run::live::Live>() {
        for r in stopped {
            live.cancel(&r.id);
        }
    }
    Ok(view)
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("agents.script_access", "Review local script access").ui_only().owner_only(),
        |c: Ctx, i: GetScriptAccess| async move {
            let agent = i.agent_id.as_deref();
            c.read(|db| Ok(policy(&c, db, agent)?.view(agent)))
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "agents.set_script_access", "Change local script access")
            .ui_only()
            .owner_only(),
        |c: Ctx, i: SetScriptAccess| async move { save(&c, i) },
    );
}
