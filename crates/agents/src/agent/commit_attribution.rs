//! The host's preference is separate from portable profiles and from Git's author identity.
use super::{Agent, AgentState, in_workspace};
use crate::{only, plan::PlanGate, run::Run, toolbox};
use chausar_kernel::{Actor, Autonomy, Code, Ctx, Effect, Error, Op, Result, Setup, base};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    default_on: bool,
    overrides: BTreeMap<String, bool>,
}

impl Saved {
    fn read(db: &Connection) -> Result<Self> {
        Ok(base::setting(db, base::COMMIT_ATTRIBUTION)?
            .map(serde_json::from_value)
            .transpose()?
            .unwrap_or_default())
    }

    fn view(&self, agent_id: Option<String>) -> CommitAttribution {
        let choice = match agent_id.as_ref() {
            Some(id) => self.overrides.get(id).copied(),
            None => Some(self.default_on),
        };
        CommitAttribution {
            agent_id,
            default_on: self.default_on,
            choice: match choice {
                None => CommitCredit::Default,
                Some(true) => CommitCredit::On,
                Some(false) => CommitCredit::Off,
            },
        }
    }
}

pub(crate) fn applies(db: &Connection, run: &Run, agent: &Agent) -> Result<bool> {
    if run.autonomy == Autonomy::Suggest
        || run.desktop_question.is_some()
        || matches!(run.plan_gate, Some(PlanGate::Needed | PlanGate::Asked))
        || !["files.git_commit", "terminals.run", "terminals.input"].iter().any(|name| {
            only::within(run.tools.as_deref(), name) && toolbox::profile_allows(&agent.profile.tools, name)
        })
    {
        return Ok(false);
    }
    let saved = Saved::read(db)?;
    Ok(*saved.overrides.get(&agent.id).unwrap_or(&saved.default_on))
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum CommitCredit {
    Default,
    On,
    Off,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct GetCommitAttribution {
    agent_id: Option<String>,
}

#[derive(PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CommitAttribution {
    /// Null explicitly targets the server. An incomplete agent edit must never change the default.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    agent_id: Option<String>,
    default_on: bool,
    choice: CommitCredit,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetCommitAttribution {
    previous: CommitAttribution,
    choice: CommitCredit,
}

fn check(c: &Ctx, db: &Connection, agent: Option<&str>) -> Result<()> {
    if c.actor != Actor::Owner || c.approval().is_some() {
        return Err(Error::new(Code::Denied, "Only the owner can manage agent defaults."));
    }
    if let Some(id) = agent
        && in_workspace(db, c.workspace()?, id)?.state == AgentState::Archived
    {
        return Err(Error::not_found("agent", id));
    }
    Ok(())
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("agents.commit_attribution", "See Git commit credit").ui_only().owner_only(),
        |c: Ctx, i: GetCommitAttribution| async move {
            c.read(|db| {
                check(&c, db, i.agent_id.as_deref())?;
                Ok(Saved::read(db)?.view(i.agent_id))
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "agents.set_commit_attribution", "Change Git commit credit")
            .ui_only()
            .owner_only(),
        |c: Ctx, i: SetCommitAttribution| async move {
            c.write(|tx| {
                let id = i.previous.agent_id.clone();
                check(&c, tx, id.as_deref())?;
                let mut saved = Saved::read(tx)?;
                if saved.view(id.clone()) != i.previous {
                    return Err(Error::conflict("Git commit credit changed. Reload it before saving."));
                }
                match (&id, i.choice) {
                    (None, CommitCredit::Default) => {
                        return Err(Error::invalid("Choose on or off for this server."));
                    }
                    (None, choice) => saved.default_on = choice == CommitCredit::On,
                    (Some(id), CommitCredit::Default) => {
                        saved.overrides.remove(id);
                    }
                    (Some(id), choice) => {
                        saved.overrides.insert(id.clone(), choice == CommitCredit::On);
                    }
                }
                base::set_setting(tx, base::COMMIT_ATTRIBUTION, &json!(saved))?;
                Ok(saved.view(id))
            })
        },
    );
}
