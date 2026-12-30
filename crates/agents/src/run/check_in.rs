//! A routine's choice is late-bound after waiting for a turn. Keep it in the
//! existing choice JSON so a crash or another turn cannot silently unpin it.
use super::{Run, RunKind, RunState, flow, get};
use crate::agent::Agent;
use chausar_kernel::check_in::{CheckInChoice, CheckInModel, ResolveCheckIn};
use chausar_kernel::{Actor, Error, Kernel, Result, rusqlite::Connection};
use chausar_providers::{Choice, ProviderHub, Resolved};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Mode {
    FollowAgent,
    Selected,
}

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Saved {
    #[serde(flatten)]
    pub choice: Choice,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backups: Option<Vec<Choice>>,
    /// The original agent preference for this run. Explicit chat and request choices omit it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_choice: Option<Choice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pool: Option<super::pool::Route>,
    /// Set aside while the owner has one AI for every agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own: Option<super::required_ai::Own>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check_in: Option<Mode>,
    /// Account reviewed for a single tool-free chat reply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_account: Option<String>,
    /// The conversation the owner agreed to share, including earlier edits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_history: Option<String>,
    /// Client that returned a limit. The retry stays on this provider even if
    /// it was selected implicitly and the default has since changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limited: Option<String>,
    /// Digest of the original routine handoff. Never put the session or login in a run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reopen: Option<String>,
    /// Display only. A locally scheduled retry is not a provider reset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_at: Option<chausar_kernel::Ms>,
}

pub(super) fn unavailable() -> Error {
    Error::conflict("The AI account, model or thinking level for this check-in is unavailable.")
        .recovery("Check access in AI settings or change the AI for this check-in.")
}

pub(super) fn choice(pick: &CheckInChoice) -> Result<Choice> {
    if pick.provider_id.trim().is_empty() || pick.model.trim().is_empty() {
        return Err(unavailable());
    }
    serde_json::from_value(serde_json::to_value(pick)?).map_err(|_| unavailable())
}

pub(super) fn validate(k: &Kernel, db: &Connection, ws: &str, pick: &CheckInChoice) -> Result<()> {
    let hub = k.ext::<ProviderHub>().ok_or_else(unavailable)?;
    hub.check_pick(db, ws, &choice(pick)?).map_err(|_| unavailable())
}

/// A replacement login or a revoked and re-granted account must not inherit
/// a workflow's review, even when the provider and model IDs are unchanged.
pub(super) fn revision(k: &Kernel, db: &Connection, ws: &str, pick: &CheckInChoice) -> Result<String> {
    use sha2::{Digest, Sha256};
    let hub = k.ext::<ProviderHub>().ok_or_else(unavailable)?;
    let want = choice(pick)?;
    hub.check_pick(db, ws, &want).map_err(|_| unavailable())?;
    let r = hub.resolve_in(db, ws, &want).map_err(|_| unavailable())?;
    let changed = hub.review_account_revision(db, &r)?;
    let revoked: Option<i64> = db.query_row(
        "SELECT max(seq) FROM events WHERE workspace_id=? AND topic='providers' AND kind='access_revoked' AND entity_id=?",
        [ws, pick.provider_id.as_str()], |row| row.get(0),
    )?;
    Ok(hex::encode(Sha256::digest(serde_json::to_vec(&(ws, pick, r.client_id, changed, revoked))?)))
}

/// How the AI was picked, which one is asked for, and the one set aside while the owner has one AI for
/// every agent.
type Requested = (Mode, Choice, Option<Choice>);

fn requested(k: &Kernel, db: &Connection, run: &Run, a: &Agent) -> Result<Option<Requested>> {
    let Some(lookup) = k.ext::<ResolveCheckIn>() else { return Ok(None) };
    Ok(match lookup.0(db, &run.workspace_id, &run.actor, k.now())? {
        None => None,
        Some(asked) => {
            let (mode, own) = match asked {
                CheckInModel::Selected(pick) => (Mode::Selected, choice(&pick)?),
                CheckInModel::ReviewedStep(pick, seen) => {
                    if revision(k, db, &run.workspace_id, &pick)? != seen {
                        return Err(unavailable());
                    }
                    (Mode::Selected, choice(&pick)?)
                }
                CheckInModel::FollowAgent => (Mode::FollowAgent, crate::agent::ai_choice(&a.profile)),
            };
            Some(match &a.required_ai {
                Some(rule) => (mode, rule.clone(), Some(own)),
                None => (mode, own, None),
            })
        }
    })
}

pub(super) fn resolve(k: &Kernel, hub: &ProviderHub, run: &Run, a: &Agent) -> Result<Option<Resolved>> {
    if run.kind != RunKind::Ask || !matches!(run.actor, Actor::Workflow { .. }) {
        return Ok(None);
    }
    let ws = &run.workspace_id;
    let (mode, want, own) = if let Some(mode) = run.check_in {
        (mode, run.choice.clone(), None)
    } else {
        if run.turn != 0 {
            return Ok(None);
        }
        let Some(pick) = k.db().read(|db| requested(k, db, run, a))? else { return Ok(None) };
        pick
    };
    let mut r = hub.resolve(k, ws, &want).map_err(|_| unavailable())?;
    // An omitted thinking level on a specific model means its own default,
    // even if this account is also the workspace or agent default.
    if mode == Mode::Selected || a.required_ai.is_some() {
        r.effort = want.effort;
    }
    let pick = Choice { provider_id: Some(r.provider_id.clone()), model: r.model.clone(), effort: r.effort };
    let saved = Saved {
        choice: pick,
        check_in: Some(mode),
        own: own.clone().map(super::required_ai::Own::of),
        ..Default::default()
    };
    let check = |db: &Connection| hub.check_pick(db, ws, &saved.choice).map_err(|_| unavailable());
    if run.check_in.is_some() {
        k.db().read(|db| {
            if matches!(&run.actor, Actor::Workflow { workflow_id, .. } if workflow_id.starts_with("wfl_"))
                && requested(k, db, run, a)?.is_none_or(|(_, current, _)| current != want)
            {
                return Err(unavailable());
            }
            check(db)
        })?;
    } else {
        k.db().write(|tx| {
            // The account and the work must still match at the point we bind them.
            let current = crate::agent::get(tx, &a.id)?;
            if requested(k, tx, run, &current)? != Some((mode, want, own)) {
                return Err(unavailable());
            }
            check(tx)?;
            if get(tx, &run.id)?.state == RunState::Working {
                flow::set_json(tx, &run.id, "choice", &saved)?;
            }
            Ok(())
        })?;
    }
    Ok(Some(r))
}
