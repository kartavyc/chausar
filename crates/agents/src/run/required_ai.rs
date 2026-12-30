//! The owner's one AI for every agent, taken up by a run before each turn. What the run was started
//! on is set aside, so it goes back to that when the owner removes the rule.

use super::check_in::Saved;
use super::{Run, RunState, flow, get};
use crate::agent::{self, Agent};
use chausar_kernel::{Result, Tx};
use chausar_providers::Choice;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Own {
    choice: Choice,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    backups: Option<Vec<Choice>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    agent_choice: Option<Choice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pool: Option<super::pool::Route>,
}
impl Own {
    pub(super) fn of(choice: Choice) -> Self {
        Self { choice, backups: None, agent_choice: None, pool: None }
    }
}

/// Whether the rule changed since the run last took it up. The turn must not open on the old one.
pub(super) fn moved(run: &Run, a: &Agent) -> bool {
    match &a.required_ai {
        Some(rule) => run.choice != *rule,
        None => run.own_ai.is_some(),
    }
}

/// Make the run follow the rule as it is now, or its own choice when there is none.
pub(super) fn bind(tx: &Tx, id: &str) -> Result<Run> {
    let run = get(tx, id)?;
    let rule = agent::required_ai::read(tx, &run.workspace_id)?;
    if run.state != RunState::Working {
        return Ok(run);
    }
    if run.reply_account.is_some() && rule.is_some() {
        return Err(super::reply_recovery::changed());
    }
    let mut saved = match (rule, &run.own_ai) {
        (Some(rule), own) if run.choice != rule || run.agent_choice.is_some() || run.backups.is_some() => {
            let own = own.clone().unwrap_or_else(|| Own {
                choice: run.choice.clone(),
                backups: run.backups.clone(),
                agent_choice: run.agent_choice.clone(),
                pool: run.pool.clone(),
            });
            Saved { choice: rule, own: Some(own), ..Default::default() }
        }
        (None, Some(own)) => Saved {
            choice: own.choice.clone(),
            backups: own.backups.clone(),
            agent_choice: own.agent_choice.clone(),
            pool: own.pool.clone(),
            ..Default::default()
        },
        _ => return Ok(run),
    };
    saved.check_in = run.check_in;
    // A held retry is bound to its old route. Keep the proof, so it is refused and never replayed.
    saved.reopen.clone_from(&run.reopen);
    // A limit belongs to the account that reported it.
    saved.limited = run.limited.clone().filter(|_| saved.choice == run.choice);
    flow::set_json(tx, id, "choice", &saved)?;
    get(tx, id)
}
