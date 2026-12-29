//! A chat request uses the settings form's write path, after an exact, one-time owner review.

mod access;
mod ai;
pub(super) mod picture;
pub(crate) use picture::can_offer as can_offer_picture;

use super::{
    Agent, AgentState, AgentUpdate, Avatar, Notify, ai_choice, in_workspace, update, validated_patch, yes,
};
use crate::conversation::{self, ConversationKind, ConversationState};
use crate::run::{self, Run, RunState};
use chausar_kernel::approval::{self, Approval, ApprovalState, RecoverCommittedApproval};
use chausar_kernel::shown::Shown;
use chausar_kernel::{Actor, Autonomy, Code, Ctx, DONE, Effect, Error, Facts, NewEvent, Op, Result, Setup};
use chausar_providers::Choice;
use chausar_providers::runtime::Effort;
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub(crate) const OP: &str = "agents.propose_profile";
const COMMITTED: &str = "profile_proposal_committed";
const REMAINING: &str = "Still to do";

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ProfileProposal {
    /// Use the exact agent ID returned by agents.list.
    id: String,
    /// Only fields the owner asked to change. Empty text clears a text field.
    changes: ProfileChanges,
    /// Requested changes that need a separate owner action. Leave out if all changes can be proposed.
    #[serde(default)]
    deferred: Vec<DeferredProfileChange>,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum DeferredProfileChange {
    /// A picture the owner still needs to choose or generate.
    Portrait,
    /// Access beyond the agent’s level, internet and tool list, including grants and folders.
    FurtherAccess,
    /// A member's own notifications, as distinct from the workspace default.
    PersonalNotifications,
}

impl DeferredProfileChange {
    fn shown(self) -> Shown {
        match self {
            Self::Portrait => Shown::new(REMAINING, "Choose or generate a picture here after saving."),
            Self::FurtherAccess => Shown::new(REMAINING, "Review other access changes here after saving."),
            Self::PersonalNotifications => Shown::new(
                REMAINING,
                "Choose your own notifications here after saving. Other members keep their choices.",
            ),
        }
    }
}

#[derive(Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ProfileAi {
    provider_id: Option<String>,
    model: Option<String>,
    effort: Option<Effort>,
}

impl From<ProfileAi> for Choice {
    fn from(ai: ProfileAi) -> Self {
        Self { provider_id: ai.provider_id, model: ai.model, effort: ai.effort }
    }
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
    /// Only the exact file_id and version attached by the owner to this request.
    portrait: Option<picture::ProfilePictureSelection>,
    /// Restore the original icon or initials.
    #[serde(default)]
    remove_portrait: bool,
    /// Replace the complete AI choice. An empty object follows the workspace default. Omit effort
    /// to follow the default thinking level. Do not combine with the individual AI fields.
    ai: Option<ProfileAi>,
    /// The connected AI account ID. Empty uses the workspace default.
    provider_id: Option<String>,
    /// The model ID. Empty uses the account default.
    model: Option<String>,
    effort: Option<Effort>,
    /// The complete ordered list of backups, each with a connected AI account ID.
    fallbacks: Option<Vec<ProfileAi>>,
    wait_for_ai: Option<bool>,
    autonomy: Option<Autonomy>,
    /// Whether the teammate's commands may use the internet.
    network: Option<bool>,
    /// Replace the tool list with exact Chausar operation names. Empty follows existing permissions.
    tools: Option<Vec<String>>,
    /// The workspace default for this teammate. Personal notification choices are separate.
    notify: Option<Notify>,
}

impl ProfileProposal {
    fn configured_ai(old: &Agent) -> Choice {
        old.next_ai.clone().unwrap_or_else(|| ai_choice(&old.profile))
    }

    fn patch(&self, old: &Agent) -> AgentUpdate {
        let ch = &self.changes;
        let configured = Self::configured_ai(old);
        let ai = ch
            .ai
            .clone()
            .map(Choice::from)
            .or_else(|| {
                if ch.provider_id.is_none() && ch.model.is_none() && ch.effort.is_none() {
                    return None;
                }
                let mut ai = configured.clone();
                crate::types::patch(&mut ai.provider_id, ch.provider_id.clone());
                crate::types::patch(&mut ai.model, ch.model.clone());
                ai.effort = ch.effort.or(ai.effort);
                Some(ai)
            })
            .filter(|ai| *ai != configured);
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
            ai,
            fallbacks: ch
                .fallbacks
                .as_ref()
                .map(|choices| choices.iter().cloned().map(Choice::from).collect()),
            wait_for_ai: ch.wait_for_ai,
            autonomy: ch.autonomy,
            network: ch.network,
            tools: ch.tools.clone(),
            notify: ch.notify,
            ..Default::default()
        }
    }
}

fn source(c: &Ctx, db: &Connection, ws: &str, reviewing: bool) -> Result<Run> {
    super::management::eligible(c, db, OP, reviewing)?;
    let denied = || Error::new(Code::Denied, "Ask for profile changes from an owner chat.");
    let Actor::Agent { agent_id, run_id } = &c.actor else { return Err(denied()) };
    let r = run::in_workspace(db, ws, run_id)?;
    let chat = conversation::in_workspace(db, ws, &r.conversation_id)?;
    let a = in_workspace(db, ws, agent_id)?;
    if chausar_kernel::base::workspace(db, ws)?.state != chausar_kernel::base::WorkspaceState::Active
        || r.agent_id != *agent_id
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

fn revision(a: &Agent, route: &ai::Route, file: Option<&chausar_files::model::File>) -> String {
    let mut before = vec![
        json!(a.id),
        json!(a.name),
        json!(a.profile),
        json!(a.portrait),
        json!(a.state),
        json!(a.updated_at),
    ];
    before.extend(a.next_ai.as_ref().map(|ai| json!(ai)));
    if let Some(required) = &a.required_ai {
        before.push(json!({"required_ai": required}));
    }
    before.extend(route.stamps.iter().cloned());
    if let Some(f) = file {
        before.push(json!([f.id, f.version, f.sha256, f.path, f.mime, f.size]));
    }
    let before = Value::Array(before);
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
    let r = source(c, db, ws, false)?;
    if !run::holds(db, &r.id, r.turn)? {
        return Err(stale());
    }
    if !is_safe(v) {
        return Err(Error::invalid("Use up to 16,000 characters per proposed field and leave out secrets."));
    }
    let i: ProfileProposal = chausar_kernel::op::parse(v.clone())?;
    let ch = &i.changes;
    if ch.ai.is_some() && (ch.provider_id.is_some() || ch.model.is_some() || ch.effort.is_some()) {
        return Err(Error::invalid("Choose either a complete AI choice or individual AI changes."));
    }
    if i.deferred.len() > 3
        || i.deferred.iter().enumerate().any(|(at, change)| i.deferred[..at].contains(change))
    {
        return Err(Error::invalid("List each remaining profile change once."));
    }
    let a = target(db, ws, &i.id)?;
    if (ch.remove_portrait && (a.portrait.is_none() || ch.portrait.is_some()))
        || ((ch.remove_portrait || ch.portrait.is_some())
            && i.deferred.contains(&DeferredProfileChange::Portrait))
    {
        return Err(Error::invalid("Choose one picture change for this profile."));
    }
    if let Some(selection) = &ch.portrait {
        selection.current(c, db, &r)?;
    }
    let patch = i.patch(&a);
    validate(c, db, ws, &a, &patch, ch.remove_portrait || ch.portrait.is_some())?;
    ai::Route::read(c, db, &a, &patch)?;
    Ok(())
}

fn target(db: &Connection, ws: &str, id: &str) -> Result<Agent> {
    let a = in_workspace(db, ws, id)?;
    if a.hidden || a.state == AgentState::Archived {
        return Err(Error::not_found("agent", id));
    }
    Ok(a)
}

fn validate(c: &Ctx, db: &Connection, ws: &str, old: &Agent, i: &AgentUpdate, picture: bool) -> Result<()> {
    let (name, _, mut next) = validated_patch(db, ws, old, i)?;
    let changed_primary = i.ai.is_some();
    let before = &old.profile;
    // A pending choice is what the owner can replace, even when reverting to the active choice.
    super::set_ai(&mut next, &ai_choice(before));
    if name == old.name && next == *before && !changed_primary && !picture {
        return Err(Error::invalid("This proposal would leave the agent profile as it is."));
    }
    if let Some(tools) = &i.tools
        && (tools.len() > 64
            || tools.iter().enumerate().any(|(at, name)| {
                tools[..at].contains(name) || !c.k.ops().get(name).is_some_and(|op| op.spec.agent)
            }))
    {
        return Err(Error::invalid("Choose up to 64 distinct tool names listed by Chausar."));
    }
    Ok(())
}

fn review(
    old: &Agent,
    i: &AgentUpdate,
    route: &ai::Route,
    proposal: &ProfileProposal,
    picture: Option<&picture::Picture>,
) -> Result<Vec<Shown>> {
    let (_, _, next) = super::patched(old, i);
    let before = &old.profile;
    let mut lines = yes::change(old, i, &Default::default());
    lines.retain(|line| !matches!(line.label.as_str(), "AI account" | "Change"));
    route.show(old, i, &mut lines)?;
    if let Some(picture) = picture {
        lines.push(picture.shown());
        lines.push(Shown::new("Picture version", picture.file.version.to_string()));
        lines.push(Shown::new("Profile note", "Everyone in this workspace will see this square crop."));
    } else if proposal.changes.remove_portrait {
        lines.push(Shown::new(
            "Profile note",
            "Remove the picture and show the original icon or initials to everyone in this workspace.",
        ));
    }
    if before.avatar != next.avatar {
        lines.push(Shown::change(
            if picture.is_some() || (old.portrait.is_some() && !proposal.changes.remove_portrait) {
                "Colour without a picture"
            } else {
                "Icon colour"
            },
            before.avatar.color.as_deref().unwrap_or_default(),
            next.avatar.color.as_deref().unwrap_or_default(),
        ));
    }
    if (!before.tools.is_empty() || before.autonomy == Autonomy::Suggest)
        && next.tools.is_empty()
        && next.autonomy > Autonomy::Suggest
    {
        lines.push(Shown::new(
            "Profile note",
            "A program such as Codex or Claude Code may use its own tools without asking Chausar.",
        ));
    }
    if before.notify != next.notify {
        lines.push(Shown::new("Profile note", "Members who use the workspace default follow this choice."));
    }
    if access::separate(old, &mut i.clone()).is_some() {
        lines.push(Shown::new("Access needs your permission",
            "Save the profile first. Allow more access separately here. Pending requests still need their own answers."));
    }
    lines.extend(proposal.deferred.iter().copied().map(DeferredProfileChange::shown));
    Ok(lines)
}

pub(super) fn register(s: &mut Setup) {
    access::register(s);
    s.provide(Arc::new(RecoverCommittedApproval(OP, committed)));
    s.ops.add(
        Op::new(Effect::Admin, OP, "Review agent profile changes")
            .describe("Propose one review for all requested profile edits, including your own profile. Use agents.list for the ID and providers.list for connected account IDs and models. Job title is role. Use ai for a complete account, model and reasoning choice, fallbacks in requested order with distinct accounts, wait_for_ai false to enable backups. Use autonomy, network and tools for access and notify for the workspace notification level. Include only requested edits. For an explicitly requested picture use changes.portrait with file_id and version from the current owner attachment (PNG, JPEG or WebP up to 512 KB), or remove_portrait true to restore initials. Never use paths, substitute files or generate a picture. Ask for a missing attachment. Keep unchosen pictures (portrait), further_access and personal_notifications in deferred when requested. Increased access always needs a separate owner decision after saving. Never report that access was granted or personal settings changed based on profile approval. If all changes are deferred, explain where to review them instead.")
            .owners_yes("The owner reviews each profile change before saving it.")
            .fixed_approval()
            .discover_when(|c| super::management::available(c, OP))
            .ready(|c, v| async move { c.read(|db| ready(&c, db, c.workspace()?, &v)) })
            .facts_in(|c, v| async move {
                let facts = c.read(|db| {
                    let ws = c.workspace()?;
                    let run = source(&c, db, ws, true)?;
                    let i: ProfileProposal = chausar_kernel::op::parse(v)?;
                    let a = in_workspace(db, ws, &i.id).map_err(|e| if e.code == Code::NotFound { stale() } else { e })?;
                    let route = ai::Route::read(&c, db, &a, &i.patch(&a)).map_err(|_| stale())?;
                    let file = i.changes.portrait.as_ref().map(|p| p.current(&c, db, &run)).transpose()?;
                    Ok(Facts { content: Some(revision(&a, &route, file.as_ref())), object_id: Some(a.id), ..Default::default() })
                });
                facts.unwrap_or_else(|e| Facts { unread: Some(e), ..Default::default() })
            })
            .shows_or(|c, v| async move {
                let i: ProfileProposal = chausar_kernel::op::parse(v)?;
                let picture = picture::prepare(&c, &i).await?;
                c.read(|db| {
                    let ws = c.workspace()?;
                    source(&c, db, ws, true)?;
                    let a = in_workspace(db, ws, &i.id).map_err(|e| if e.code == Code::NotFound { stale() } else { e })?;
                    let patch = i.patch(&a);
                    let route = ai::Route::read(&c, db, &a, &patch).map_err(|_| stale())?;
                    review(&a, &patch, &route, &i, picture.as_ref())
                })
            }),
        |c: Ctx, i: ProfileProposal| async move {
            let id = c.approval().ok_or_else(|| Error::new(Code::Denied, "Save profile changes from the owner review."))?;
            let ws = c.workspace()?;
            let picture = picture::prepare(&c, &i).await?;
            crate::run::revocation::save(&c, &i.id, i.changes.autonomy.is_some() || i.changes.tools.is_some(), |tx| {
                let a = approval::get(tx, id)?;
                if a.tool != OP || a.state != ApprovalState::Approved || a.actor != c.actor || a.workspace_id != ws {
                    return Err(stale());
                }
                let Some(review) = a.facts.bound.as_deref() else { return Err(stale()) };
                if a.facts.object_id.as_deref() != Some(i.id.as_str()) {
                    return Err(stale());
                }
                let run = source(&c, tx, ws, true)?;
                let file = i.changes.portrait.as_ref().map(|p| p.current(&c, tx, &run)).transpose()?;
                let old = target(tx, ws, &i.id)?;
                let mut patch = i.patch(&old);
                let route = ai::Route::read(&c, tx, &old, &patch).map_err(|_| stale())?;
                if a.facts.content.as_deref() != Some(revision(&old, &route, file.as_ref()).as_str()) {
                    return Err(stale());
                }
                validate(&c, tx, ws, &old, &patch, picture.is_some() || i.changes.remove_portrait)?;
                if let Some(picture) = &picture {
                    picture.check(&a)?;
                    super::portrait::replace(tx, &i.id, Some(&picture.rgba))?;
                } else if i.changes.remove_portrait {
                    super::portrait::replace(tx, &i.id, None)?;
                }
                let grant = access::separate(&old, &mut patch);
                let agent = update(tx, ws, patch, None)?;
                let access = grant.map(|_| access::revision(&c, tx, &agent)).transpose()?;
                // Commit the approval proof with the settings and turn fences. The approval stays
                // open through the drain, and startup can settle it from this proof after a stop.
                tx.emit(NewEvent::new(ws, "approvals", COMMITTED, id, json!({
                    "agent_id": agent.id,
                    "request": request_digest(&a)?,
                    "review": review,
                    "access": access,
                })))?;
                Ok((old, agent))
            }).await?;
            Ok(DONE)
        },
    );
}
