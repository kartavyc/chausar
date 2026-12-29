//! Resolve the proposed route locally. A saved account ID can outlive the connection
//! behind it, and a workspace default can move without editing this agent.
use super::{Agent, AgentUpdate, ProfileProposal};
use crate::agent::{required_ai, yes};
use chausar_kernel::{Ctx, Error, Result, db::enum_str, shown::Shown};
use chausar_providers::{Choice, ProviderHub, Resolved};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct Route {
    primary: Option<Resolved>,
    backups: Vec<Resolved>,
    pub(super) stamps: Vec<Value>,
}

impl Route {
    pub(super) fn read(c: &Ctx, db: &Connection, old: &Agent, patch: &AgentUpdate) -> Result<Self> {
        let before = &old.profile;
        let backups = patch.fallbacks.as_ref().unwrap_or(&before.fallbacks);
        let enabling = before.wait_for_ai && patch.wait_for_ai == Some(false);
        if patch.ai.is_none() && !enabling && (backups.is_empty() || backups == &before.fallbacks) {
            let mut route = Self::default();
            if super::access::separate(old, &mut patch.clone()).is_some() {
                route.stamps = configured_stamps(c, db, old)?;
            }
            return Ok(route);
        }
        if old.required_ai.is_some() {
            return Err(required_ai::refused());
        }
        if backups.len() > 12 || backups.iter().any(|choice| choice.provider_id.is_none()) {
            return Err(Error::invalid("Choose up to 12 backups and name the AI account for each."));
        }
        let hub =
            c.k.ext::<ProviderHub>().ok_or_else(|| Error::unavailable("No AI account is available."))?;
        let ws = &old.workspace_id;
        let resolve = |pick: &Choice| -> Result<Resolved> {
            let account = hub.resolve_in(db, ws, pick)?;
            hub.check_pick(
                db,
                ws,
                &Choice {
                    provider_id: Some(account.provider_id.clone()),
                    model: account.model.clone(),
                    effort: account.effort,
                },
            )?;
            Ok(account)
        };
        let primary = patch.ai.clone().unwrap_or_else(|| ProfileProposal::configured_ai(old));
        // A disconnected primary must not prevent repairing the backup list.
        let primary = if patch.ai.is_none() || primary == Choice::default() {
            resolve(&primary).ok()
        } else {
            Some(resolve(&primary)?)
        };
        let backups = backups.iter().map(resolve).collect::<Result<Vec<_>>>()?;
        // The failover loop skips accounts already tried, regardless of model.
        let mut seen = HashSet::new();
        if primary.iter().chain(&backups).any(|r| !seen.insert(&r.provider_id)) {
            return Err(Error::invalid("Choose each AI account only once."));
        }
        let stamps = primary.iter().chain(&backups).map(|r| stamp(db, &hub, ws, r)).collect::<Result<_>>()?;
        Ok(Self { primary, backups, stamps })
    }

    fn account(&self, choice: &Choice) -> String {
        let Some(id) = choice.provider_id.as_deref() else { return String::new() };
        match self.primary.iter().chain(&self.backups).find(|r| r.provider_id == id) {
            Some(r) if r.provider_name != id && !r.provider_name.contains(['\r', '\n']) => {
                format!("{} ({id})", r.provider_name)
            }
            _ => id.to_owned(),
        }
    }

    pub(super) fn show(&self, old: &Agent, patch: &AgentUpdate, lines: &mut Vec<Shown>) -> Result<()> {
        let previous = ProfileProposal::configured_ai(old);
        let effort = |c: &Choice| -> Result<String> {
            Ok(c.effort.map(|e| enum_str(&e)).transpose()?.unwrap_or_default())
        };
        if let Some(primary) = &patch.ai {
            lines.extend([
                Shown::change("AI account", self.account(&previous), self.account(primary)),
                Shown::change(
                    "AI model",
                    previous.model.as_deref().unwrap_or_default(),
                    primary.model.as_deref().unwrap_or_default(),
                ),
                Shown::change("Reasoning effort", effort(&previous)?, effort(primary)?),
                Shown::new(
                    "Profile note",
                    "Running turns keep their current AI. New turns that follow the agent use this choice.",
                ),
            ]);
        }
        let before = &old.profile;
        let backups = patch.fallbacks.as_ref().unwrap_or(&before.fallbacks);
        let wait = patch.wait_for_ai.unwrap_or(before.wait_for_ai);
        if backups != &before.fallbacks || wait != before.wait_for_ai {
            let list = |choices: &[Choice]| -> Result<String> {
                let mut rows = vec![];
                for choice in choices {
                    rows.push(format!(
                        "{} / {} / {}",
                        self.account(choice),
                        choice.model.as_deref().unwrap_or_default(),
                        effort(choice)?
                    ));
                }
                Ok(rows.join("\n"))
            };
            lines.push(Shown::change(
                "Backup AI accounts, models and reasoning",
                list(&before.fallbacks)?,
                list(backups)?,
            ));
            if wait == before.wait_for_ai {
                lines.push(Shown::new("Automatic AI backups", yes::backup_setting(wait)));
            }
        }
        Ok(())
    }
}

// A grant removed and restored under the same ID still needs a fresh review.
fn stamp(db: &Connection, hub: &ProviderHub, ws: &str, r: &Resolved) -> Result<Value> {
    let changed = hub.review_account_revision(db, r)?;
    let revoked: Option<i64> = db.query_row(
        "SELECT max(seq) FROM events WHERE workspace_id=? AND topic='providers' AND kind='access_revoked' AND entity_id=?",
        [ws, &r.provider_id], |row| row.get(0),
    )?;
    Ok(json!([r.provider_id, r.provider_name, r.client_id, r.model, r.effort, changed, revoked]))
}

pub(super) fn configured_stamps(c: &Ctx, db: &Connection, agent: &Agent) -> Result<Vec<Value>> {
    let configured = ProfileProposal::configured_ai(agent);
    let ws = &agent.workspace_id;
    let Some(hub) = c.k.ext::<ProviderHub>() else { return Ok(Vec::new()) };
    std::iter::once(agent.required_ai.as_ref().unwrap_or(&configured))
        .chain(&agent.profile.fallbacks)
        .map(|pick| match hub.resolve_in(db, ws, pick) {
            Ok(r) => stamp(db, &hub, ws, &r),
            Err(_) => Ok(Value::Null),
        })
        .collect()
}
