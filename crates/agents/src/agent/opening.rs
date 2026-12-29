//! Optional opening outlines. The server supplies the reading pause, never a
//! decision on an approval. A profile's own on/off choice travels with it.
use super::{AgentState, Profile, in_workspace};
use crate::run::{Run, RunKind};
use chausar_kernel::{Code, Ctx, Effect, Error, NewEvent, Op, Result, Setup, base, new_id};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Clone, Copy, Default, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
enum PlanPause {
    #[default]
    None,
    FiveSeconds,
    TenSeconds,
}

#[derive(Default, Deserialize, Serialize)]
struct Server {
    enabled: bool,
    pause: PlanPause,
    revision: String,
}

fn server(db: &Connection) -> Result<Server> {
    // The key used to be available to generic settings callers. Ignore any
    // unrelated old value rather than prevent a workspace from starting work.
    Ok(base::setting(db, base::OPENING_PLANS)?
        .and_then(|v| serde_json::from_value::<Server>(v).ok())
        .filter(|v| v.revision.starts_with("plans_"))
        .unwrap_or_default())
}

impl Profile {
    pub(crate) fn own_plan(&self) -> Option<bool> {
        // Older profiles wrote false even when no choice had been made.
        (self.brief_plan || self.brief_plan_off).then_some(self.brief_plan)
    }
}

pub(crate) fn pause(db: &Connection, run: &Run, p: &Profile) -> Result<Option<u64>> {
    if p.plan_first
        || run.plan_gate.is_some()
        || !matches!(run.kind, RunKind::Chat | RunKind::Task)
        || run.parent_run_id.is_some()
        || run.tools.is_some()
    {
        return Ok(None);
    }
    let host = server(db)?;
    Ok(p.own_plan().unwrap_or(host.enabled).then_some(match host.pause {
        PlanPause::None => 0,
        PlanPause::FiveSeconds => 5,
        PlanPause::TenSeconds => 10,
    }))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct GetOpeningPlans {
    agent_id: Option<String>,
}

#[derive(PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct OpeningPlans {
    #[serde(deserialize_with = "Deserialize::deserialize")]
    agent_id: Option<String>,
    default_on: bool,
    pause: PlanPause,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    override_on: Option<bool>,
    plan_first: bool,
    revision: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, tag = "scope", rename_all = "snake_case")]
enum SetOpeningPlans {
    Server {
        previous: OpeningPlans,
        enabled: bool,
        pause: PlanPause,
    },
    Agent {
        previous: OpeningPlans,
        #[serde(deserialize_with = "Deserialize::deserialize")]
        override_on: Option<bool>,
    },
}

fn denied() -> Error {
    Error::new(Code::Denied, "Only the owner can manage agent defaults.")
}

fn view(c: &Ctx, db: &Connection, agent_id: Option<String>) -> Result<OpeningPlans> {
    if !c.is_host_owner() || c.approval().is_some() {
        return Err(denied());
    }
    let mut override_on = None;
    let mut plan_first = false;
    if let Some(id) = agent_id.as_deref() {
        let a = in_workspace(db, c.workspace()?, id)?;
        if a.state == AgentState::Archived {
            return Err(Error::not_found("agent", id));
        }
        override_on = a.profile.own_plan();
        plan_first = a.profile.plan_first;
    }
    let host = server(db)?;
    Ok(OpeningPlans {
        agent_id,
        default_on: host.enabled,
        pause: host.pause,
        override_on,
        plan_first,
        revision: host.revision,
    })
}

fn save(c: &Ctx, i: SetOpeningPlans) -> Result<OpeningPlans> {
    c.write(|tx| {
        let previous = match &i {
            SetOpeningPlans::Server { previous, .. } | SetOpeningPlans::Agent { previous, .. } => previous,
        };
        let id = previous.agent_id.clone();
        if view(c, tx, id.clone())? != *previous {
            return Err(Error::conflict("The settings or the selected agents changed. Reopen agent defaults and check again."));
        }
        match (&id, i) {
            (None, SetOpeningPlans::Server { enabled, pause, .. }) => {
                let next = Server { enabled, pause, revision: new_id("plans") };
                base::set_setting(tx, base::OPENING_PLANS, &json!(next))?;
            }
            (Some(agent), SetOpeningPlans::Agent { override_on, .. }) => {
                let ws = c.workspace()?;
                // Only update the two plan preference keys. In particular never
                // rewrite plan_first, tool grants or network access here.
                tx.execute(
                    "UPDATE agents SET profile=json_set(profile,'$.brief_plan',json(?),'$.brief_plan_off',json(?)),updated_at=? WHERE id=? AND workspace_id=?",
                    params![(override_on == Some(true)).to_string(), (override_on == Some(false)).to_string(), tx.now, agent, ws],
                )?;
                tx.emit(NewEvent::new(ws, "agents", "updated", agent, json!({})))?;
            }
            _ => return Err(denied()),
        }
        view(c, tx, id)
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("agents.opening_plans", "See opening plan preferences").ui_only().owner_only(),
        |c: Ctx, i: GetOpeningPlans| async move { c.read(|db| view(&c, db, i.agent_id)) },
    );
    s.ops.add(
        Op::new(Effect::Admin, "agents.set_opening_plans", "Change opening plan preferences")
            .ui_only()
            .owner_only(),
        |c: Ctx, i: SetOpeningPlans| async move { save(&c, i) },
    );
}
