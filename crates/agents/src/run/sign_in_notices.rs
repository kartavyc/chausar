//! Resolve which connected model a scheduled agent call depends on, using
//! the same local choices and workspace grants as the agent's next turn.

use crate::{agent, conversation};
use chausar_kernel::check_in::{ModelSignInNotice, ModelSignInNotices, ScheduledAgent, ScheduledAgents};
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Code, Kernel, Ms, Result, Tx};
use chausar_providers::{Choice, ProviderHub};
use std::collections::BTreeMap;

pub(super) const NOTICES: ModelSignInNotices = ModelSignInNotices { list, claim };

fn requested(db: &Connection, ws: &str, routine: &ScheduledAgent) -> Result<Choice> {
    let agent = match routine.agent_id.as_deref().filter(|s| !s.is_empty()) {
        Some(id) => Some(agent::find(db, ws, id)?),
        None => agent::lead_id(db, ws)?.map(|id| agent::in_workspace(db, ws, &id)).transpose()?,
    };
    if let Some(chat) = &routine.conversation_id {
        let chat = conversation::in_workspace(db, ws, chat)?;
        let who = agent.as_ref().map_or("", |a| a.id.as_str());
        if chat.state == conversation::ConversationState::Archived {
            return Err(super::check_in::unavailable());
        }
        conversation::channel::check_destination(db, ws, &chat.id, who)?;
    }
    if let Some(rule) = agent::required_ai::read(db, ws)? {
        return Ok(rule);
    }
    if let Some(pick) = &routine.choice {
        return super::check_in::choice(pick);
    }
    Ok(agent.map_or_else(Choice::default, |a| Choice {
        provider_id: a.profile.provider_id,
        model: a.profile.model,
        effort: a.profile.effort,
    }))
}

fn list(k: &Kernel, db: &Connection, ws: &str, now: Ms) -> Result<Vec<ModelSignInNotice>> {
    let (Some(scheduled), Some(hub)) = (k.ext::<ScheduledAgents>(), k.ext::<ProviderHub>()) else {
        return Ok(vec![]);
    };
    let mut affected = BTreeMap::new();
    for routine in (scheduled.list)(db, ws, now)? {
        let pick = match requested(db, ws, &routine) {
            Ok(pick) => pick,
            Err(e) if e.code == Code::Internal => return Err(e),
            Err(_) => continue,
        };
        if routine.choice.is_some() && hub.check_pick(db, ws, &pick).is_err() {
            continue;
        }
        let Some((notice, expires_at)) = hub.sign_in_warning(db, ws, &pick, now)? else { continue };
        if routine.next_at < expires_at {
            if routine.once {
                continue;
            }
            if let Some(end) = routine.ends_at
                && (end <= expires_at
                    || (scheduled.next)(db, ws, &routine.id, expires_at)?.is_none_or(|due| due >= end))
            {
                continue;
            }
        }
        affected.insert(notice.provider_id.clone(), notice);
    }
    Ok(affected.into_values().collect())
}

fn claim(k: &Kernel, tx: &Tx, ws: &str, revision: &str) -> Result<Option<bool>> {
    let Some(hub) = k.ext::<ProviderHub>() else { return Ok(None) };
    let Some(current) = list(k, tx, ws, tx.now)?.into_iter().find(|n| n.revision == revision) else {
        return Ok(None);
    };
    hub.claim_sign_in_warning(tx, &current.provider_id, revision).map(Some)
}
