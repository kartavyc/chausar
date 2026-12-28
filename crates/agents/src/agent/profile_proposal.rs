//! A chat request uses the settings form's write path, after an exact, one-time owner review.

use super::{Agent, AgentState, AgentUpdate, Avatar, Notify, in_workspace, update, validated_patch, yes};
use crate::conversation::{self, ConversationKind, ConversationState};
use crate::run::{self, Run, RunState};
use chausar_kernel::approval::{self, Approval, ApprovalState, RecoverCommittedApproval};
use chausar_kernel::shown::Shown;
use chausar_kernel::{Actor, Autonomy, Code, Ctx, DONE, Effect, Error, Facts, NewEvent, Op, Result, Setup};
use chausar_providers::runtime::Effort;
use chausar_providers::{Choice, ProviderHub};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub(crate) const OP: &str = "agents.propose_profile";
const COMMITTED: &str = "profile_proposal_committed";

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ProfileProposal {
    /// Use the exact agent ID returned by agents.list.
    id: String,
    /// Only fields the owner asked to change. Empty text clears a text field.
    changes: ProfileChanges,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ProfileChanges {
    name: Option<String>,
    /// The teammate's job title.
    role: Option<String>,
    description: Option<String>,
    /// Standing profile instructions, as a complete replacement.
    instructions: Option<String>,
    personality: Option<String>,
    /// A colour for the default icon, as #rrggbb. Empty restores its default colour.
    avatar_color: Option<String>,
    /// The connected AI account ID. Empty uses the workspace default.
    provider_id: Option<String>,
    /// The model ID. Empty uses the account default.
    model: Option<String>,
    effort: Option<Effort>,
    /// The complete ordered list of backups, each with a connected AI account ID.
    fallbacks: Option<Vec<Choice>>,
    wait_for_ai: Option<bool>,
    autonomy: Option<Autonomy>,
    /// Whether the teammate's commands may use the internet.
    network: Option<bool>,
    notify: Option<Notify>,
}

impl ProfileProposal {
    fn patch(&self, old: &Agent) -> AgentUpdate {
        let ch = &self.changes;
        AgentUpdate {
            id: self.id.clone(),
            name: ch.name.clone(),
            role: ch.role.clone(),
            description: ch.description.clone(),
            instructions: ch.instructions.clone(),
            personality: ch.personality.clone(),
            avatar: ch.avatar_color.as_ref().map(|color| Avatar {
                icon: old.profile.avatar.icon.clone(),
                color: (!color.is_empty()).then(|| color.clone()),
            }),
            provider_id: ch.provider_id.clone(),
            model: ch.model.clone(),
            effort: ch.effort,
            fallbacks: ch.fallbacks.clone(),
            wait_for_ai: ch.wait_for_ai,
            autonomy: ch.autonomy,
            network: ch.network,
            notify: ch.notify,
            ..Default::default()
        }
    }
}

fn source(c: &Ctx, db: &Connection, ws: &str) -> Result<Run> {
    let denied = || Error::new(Code::Denied, "Ask for profile changes from an owner chat.");
    let Actor::Agent { agent_id, run_id } = &c.actor else { return Err(denied()) };
    let r = run::in_workspace(db, ws, run_id)?;
    let chat = conversation::in_workspace(db, ws, &r.conversation_id)?;
    let a = in_workspace(db, ws, agent_id)?;
    if r.agent_id != *agent_id
        || !crate::side_work::source_kind(&r)
        || !matches!(r.state, RunState::Working | RunState::Waiting)
        || !crate::access::of_run(db, &r.id)?.is_empty()
        || crate::queue::request::restricted(db, &r.id)?
        || !crate::only::within(r.tools.as_deref(), OP)
        || !crate::only::within((!a.profile.tools.is_empty()).then_some(a.profile.tools.as_slice()), OP)
        || a.hidden
        || a.state != AgentState::Active
        || !matches!(chat.kind, ConversationKind::Direct | ConversationKind::Group)
        || chat.state != ConversationState::Open
        || chat.channel_id.is_some()
        || chat.parent_id.is_some()
        || chat.origin != "owner"
        || !chat.agent_ids.contains(agent_id)
    {
        return Err(denied());
    }
    Ok(r)
}

fn stale() -> Error {
    Error::conflict("The profile proposal is out of date. Ask the agent for a new proposal.")
}

fn request_digest(a: &Approval) -> Result<String> {
    Ok(approval::request_digest(&a.workspace_id, &serde_json::to_string(&a.actor)?, OP, &a.input))
}

fn committed(db: &Connection, a: &Approval) -> Result<Option<Value>> {
    let (Some(target), Some(review)) = (a.input["id"].as_str(), a.facts.bound.as_deref()) else {
        return Ok(None);
    };
    if a.facts.object_id.as_deref() != Some(target) {
        return Ok(None);
    }
    let found = db
        .prepare_cached(
            "SELECT 1 FROM events WHERE entity_id=? AND workspace_id=? AND topic='approvals' AND kind=?
               AND data->>'$.agent_id'=? AND data->>'$.request'=? AND data->>'$.review'=?",
        )?
        .exists(params![a.id, a.workspace_id, COMMITTED, target, request_digest(a)?, review])?;
    found.then(|| serde_json::to_value(DONE).map_err(Into::into)).transpose()
}

fn revision(a: &Agent) -> String {
    let before = json!([a.id, a.name, a.profile, a.portrait, a.state, a.updated_at]);
    hex::encode(Sha256::digest(before.to_string()))
}

fn is_safe(v: &Value) -> bool {
    match v {
        Value::String(text) => text.chars().count() <= 16_000 && crate::redact::safe_to_share(text),
        Value::Object(fields) => fields.values().all(is_safe),
        Value::Array(items) => items.iter().all(is_safe),
        _ => true,
    }
}

fn ready(c: &Ctx, db: &Connection, ws: &str, v: &Value) -> Result<()> {
    let r = source(c, db, ws)?;
    if !run::holds(db, &r.id, r.turn)? {
        return Err(stale());
    }
    if !is_safe(v) {
        return Err(Error::invalid("Use up to 16,000 characters per proposed field and leave out secrets."));
    }
    let i: ProfileProposal = chausar_kernel::op::parse(v.clone())?;
    let a = target(db, ws, &i.id)?;
    validate(c, db, ws, &a, &i.patch(&a))
}

fn target(db: &Connection, ws: &str, id: &str) -> Result<Agent> {
    let a = in_workspace(db, ws, id)?;
    if a.hidden || a.state == AgentState::Archived {
        return Err(Error::not_found("agent", id));
    }
    Ok(a)
}

fn validate(c: &Ctx, db: &Connection, ws: &str, old: &Agent, i: &AgentUpdate) -> Result<()> {
    let (name, _, next) = validated_patch(db, ws, old, i)?;
    let before = &old.profile;
    if name == old.name && next == *before {
        return Err(Error::invalid("This proposal would leave the agent profile as it is."));
    }
    if before.avatar != next.avatar && old.portrait.is_some() {
        return Err(Error::invalid("Change a custom agent picture in its settings."));
    }
    let primary =
        Choice { provider_id: next.provider_id.clone(), model: next.model.clone(), effort: next.effort };
    let previous = Choice {
        provider_id: before.provider_id.clone(),
        model: before.model.clone(),
        effort: before.effort,
    };
    let changed_primary = primary != previous;
    let changed_backups = next.fallbacks != before.fallbacks;
    if changed_primary || changed_backups {
        let hub =
            c.k.ext::<ProviderHub>().ok_or_else(|| Error::unavailable("No AI account is available."))?;
        if changed_primary && primary != Choice::default() {
            let account = hub.resolve_in(db, ws, &primary)?;
            hub.check_pick(db, ws, &Choice { provider_id: Some(account.provider_id), ..primary })?;
        }
        if changed_backups {
            if next.fallbacks.len() > 12 || next.fallbacks.iter().any(|choice| choice.provider_id.is_none()) {
                return Err(Error::invalid("Choose up to 12 backups and name the AI account for each."));
            }
            for choice in &next.fallbacks {
                hub.check_pick(db, ws, choice)?;
            }
        }
    }
    Ok(())
}

fn review(old: &Agent, i: &AgentUpdate) -> Result<Vec<Shown>> {
    let (_, _, next) = super::patched(old, i);
    let before = &old.profile;
    let mut lines = yes::change(old, i, &Default::default());
    lines.retain(|line| !matches!(line.label.as_str(), "AI account" | "Change"));
    let choice = |c: &Choice| -> Result<String> {
        Ok(format!(
            "{} / {} / {}",
            c.provider_id.as_deref().unwrap_or_default(),
            c.model.as_deref().unwrap_or_default(),
            c.effort.map(|e| chausar_kernel::db::enum_str(&e)).transpose()?.unwrap_or_default()
        ))
    };
    let backups = |choices: &[Choice]| -> Result<String> {
        Ok(choices.iter().map(choice).collect::<Result<Vec<_>>>()?.join("\n"))
    };
    if before.provider_id != next.provider_id {
        lines.push(Shown::change(
            "AI account",
            before.provider_id.as_deref().unwrap_or_default(),
            next.provider_id.as_deref().unwrap_or_default(),
        ));
    }
    if before.model != next.model {
        lines.push(Shown::change(
            "AI model",
            before.model.as_deref().unwrap_or_default(),
            next.model.as_deref().unwrap_or_default(),
        ));
    }
    if before.effort != next.effort {
        lines.push(Shown::change(
            "Reasoning effort",
            before.effort.map(|e| chausar_kernel::db::enum_str(&e)).transpose()?.unwrap_or_default(),
            next.effort.map(|e| chausar_kernel::db::enum_str(&e)).transpose()?.unwrap_or_default(),
        ));
    }
    if before.fallbacks != next.fallbacks {
        lines.push(Shown::change(
            "Backup AI accounts, models and reasoning",
            backups(&before.fallbacks)?,
            backups(&next.fallbacks)?,
        ));
    }
    if before.avatar != next.avatar {
        lines.push(Shown::change(
            "Icon colour",
            before.avatar.color.as_deref().unwrap_or_default(),
            next.avatar.color.as_deref().unwrap_or_default(),
        ));
    }
    Ok(lines)
}

pub(super) fn register(s: &mut Setup) {
    s.provide(Arc::new(RecoverCommittedApproval(OP, committed)));
    s.ops.add(
        Op::new(Effect::Admin, OP, "Review agent profile changes")
            .describe("Propose an exact edit to a teammate's profile at the owner's request in chat. Use agents.list for the agent ID and providers.list for connected AI accounts and their models. Include only the requested fields. The owner decides whether to save the proposal.")
            .owners_yes("The owner reviews each profile change before saving it.")
            .fixed_approval()
            .ready(|c, v| async move { c.read(|db| ready(&c, db, c.workspace()?, &v)) })
            .facts_in(|c, v| async move {
                let facts = c.read(|db| {
                    let ws = c.workspace()?;
                    source(&c, db, ws)?;
                    let i: ProfileProposal = chausar_kernel::op::parse(v)?;
                    let a = in_workspace(db, ws, &i.id).map_err(|e| if e.code == Code::NotFound { stale() } else { e })?;
                    Ok(Facts { content: Some(revision(&a)), object_id: Some(a.id), ..Default::default() })
                });
                facts.unwrap_or_else(|e| Facts { unread: Some(e), ..Default::default() })
            })
            .shows_or(|c, v| async move {
                c.read(|db| {
                    let ws = c.workspace()?;
                    source(&c, db, ws)?;
                    let i: ProfileProposal = chausar_kernel::op::parse(v)?;
                    let a = in_workspace(db, ws, &i.id).map_err(|e| if e.code == Code::NotFound { stale() } else { e })?;
                    review(&a, &i.patch(&a))
                })
            }),
        |c: Ctx, i: ProfileProposal| async move {
            let id = c.approval().ok_or_else(|| Error::new(Code::Denied, "Save profile changes from the owner review."))?;
            let ws = c.workspace()?;
            crate::run::revocation::save(&c, &i.id, i.changes.autonomy.is_some(), |tx| {
                let a = approval::get(tx, id)?;
                if a.tool != OP || a.state != ApprovalState::Approved || a.actor != c.actor || a.workspace_id != ws {
                    return Err(stale());
                }
                let Some(review) = a.facts.bound.as_deref() else { return Err(stale()) };
                if a.facts.object_id.as_deref() != Some(i.id.as_str()) {
                    return Err(stale());
                }
                source(&c, tx, ws)?;
                let old = target(tx, ws, &i.id)?;
                if a.facts.content.as_deref() != Some(revision(&old).as_str()) {
                    return Err(stale());
                }
                let patch = i.patch(&old);
                validate(&c, tx, ws, &old, &patch)?;
                let agent = update(tx, ws, patch, None)?;
                // Commit the approval proof with the settings and turn fences. The approval stays
                // open through the drain, and startup can settle it from this proof after a stop.
                tx.emit(NewEvent::new(ws, "approvals", COMMITTED, id, json!({
                    "agent_id": agent.id,
                    "request": request_digest(&a)?,
                    "review": review,
                })))?;
                Ok((old, agent))
            }).await?;
            Ok(DONE)
        },
    );
}
