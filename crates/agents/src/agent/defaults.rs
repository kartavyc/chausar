//! Owner-selected starting values. Existing profiles keep explicit values, even across transfer,
//! a change of defaults, duplication or import. This list cannot contain grants or tool choices.
use super::{AgentCreate, AgentState, AgentUpdate, Notify, Profile, in_workspace, update};
use crate::plan::free::Bar;
use chausar_kernel::{Actor, Code, Ctx, Effect, Empty, Error, NewEvent, Op, Result, Setup, base::workspace};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NewAgentDefaults {
    plan_first: bool,
    steer: bool,
    notify: Notify,
}
impl From<&Profile> for NewAgentDefaults {
    fn from(p: &Profile) -> Self {
        Self { plan_first: p.plan_first, steer: p.steer, notify: p.notify }
    }
}

fn read(db: &Connection, ws: &str) -> Result<NewAgentDefaults> {
    // Settings travel with the workspace. A missing value preserves pre-default behaviour.
    let settings = workspace(db, ws)?.settings;
    Ok(serde_json::from_value(settings["new_agent_defaults"].clone()).unwrap_or(NewAgentDefaults {
        plan_first: false,
        steer: true,
        notify: Notify::NeedsYou,
    }))
}

pub(super) fn prefill(db: &Connection, ws: &str, i: &mut AgentCreate) -> Result<()> {
    let d = read(db, ws)?;
    i.plan_first.get_or_insert(d.plan_first);
    i.steer.get_or_insert(d.steer);
    i.notify.get_or_insert(d.notify);
    Ok(())
}

#[derive(Deserialize, JsonSchema)]
struct SetAgentDefaults {
    previous: NewAgentDefaults,
    defaults: NewAgentDefaults,
}

#[derive(Deserialize, JsonSchema)]
struct DefaultsTarget {
    id: String,
    current: NewAgentDefaults,
}

#[derive(Deserialize, JsonSchema)]
struct ApplyAgentDefaults {
    expected: NewAgentDefaults,
    agents: Vec<DefaultsTarget>,
    /// Apply each selected setting once. An existing plan requirement is never removed here.
    plan_first: bool,
    steer: bool,
    notify: bool,
}

fn owner(c: &Ctx) -> Result<&str> {
    if c.actor != Actor::Owner {
        return Err(Error::new(Code::Denied, "Only the owner can manage agent defaults."));
    }
    c.workspace()
}

fn changed() -> Error {
    Error::conflict("The settings or the selected agents changed. Reopen agent defaults and check again.")
}

fn save(c: &Ctx, i: SetAgentDefaults) -> Result<NewAgentDefaults> {
    let ws = owner(c)?;
    c.write(|tx| {
        if read(tx, ws)? != i.previous {
            return Err(changed());
        }
        tx.execute(
            "UPDATE workspaces SET settings=json_set(settings,'$.new_agent_defaults',json(?)),
             updated_at=? WHERE id=?",
            params![json!(i.defaults).to_string(), tx.now, ws],
        )?;
        tx.emit(NewEvent::new(ws, "workspaces", "updated", ws, json!({})))?;
        Ok(i.defaults)
    })
}

fn apply(c: &Ctx, i: ApplyAgentDefaults) -> Result<u32> {
    let ws = owner(c)?;
    let mut seen = HashSet::new();
    // Hold every guard through COMMIT. A conflict rolls back all changes and leaves live work alone.
    let mut guards = Vec::new();
    c.write(|tx| {
        let defaults = read(tx, ws)?;
        if defaults != i.expected {
            return Err(changed());
        }
        let mut count = 0;
        for target in i.agents {
            let agent = in_workspace(tx, ws, &target.id)?;
            if agent.state == AgentState::Archived
                || agent.run_id.is_some()
                || !seen.insert(target.id.clone())
                || NewAgentDefaults::from(&agent.profile) != target.current
            {
                return Err(changed());
            }
            let mut edit = AgentUpdate { id: target.id, ..Default::default() };
            if i.plan_first && defaults.plan_first && !target.current.plan_first {
                guards.push(Bar::when_idle(&c.k, &edit.id)?.ok_or_else(changed)?);
                edit.plan_first = Some(true);
            }
            if i.steer && defaults.steer != target.current.steer {
                edit.steer = Some(defaults.steer);
            }
            if i.notify && defaults.notify != target.current.notify {
                edit.notify = Some(defaults.notify);
            }
            if edit.plan_first.is_some() || edit.steer.is_some() || edit.notify.is_some() {
                update(tx, ws, edit, None)?;
                count += 1;
            }
        }
        Ok(count)
    })
}

pub(super) fn register(s: &mut Setup) {
    super::commit_attribution::register(s);
    s.ops.add(
        Op::read("agents.defaults", "See defaults for new agents").ui_only(),
        |c: Ctx, _: Empty| async move {
            let ws = owner(&c)?;
            c.read(|db| read(db, ws))
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "agents.set_defaults", "Set defaults for new agents").ui_only(),
        |c: Ctx, i: SetAgentDefaults| async move { save(&c, i) },
    );
    s.ops.add(
        Op::new(Effect::Admin, "agents.apply_defaults", "Apply defaults to selected agents").ui_only(),
        |c: Ctx, i: ApplyAgentDefaults| async move { apply(&c, i) },
    );
}
