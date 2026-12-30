//! A ceiling on the existing tools. A management choice never grants a tool or supplies a yes.
use crate::run::{self, RunKind, RunState};
use chausar_kernel::check_in::{PrivateChat, ResolveCheckIn};
use chausar_kernel::{Actor, Code, Ctx, Error, Result};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ManagementMode {
    Off,
    #[default]
    Chat,
    ChatAndCheckIns,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentManagement {
    pub mode: ManagementMode,
    /// On an edit, send the revision last read. A new revision is issued even after a reversal.
    pub revision: String,
}

pub(crate) fn managed(tool: &str) -> bool {
    matches!(
        tool,
        "agents.create"
            | "agents.update"
            | "agents.duplicate"
            | "agents.import"
            | "agents.export"
            | "agents.get"
            | "agents.lead"
            | "agents.list"
            | "agents.pause"
            | "agents.resume"
            | "agents.archive"
            | "agents.restore"
            | super::profile_proposal::OP
    )
}

fn denied() -> Error {
    Error::new(Code::Denied, crate::toolbox::REVOKED)
}

pub(super) fn owner(c: &Ctx) -> Result<()> {
    if c.is_host_owner() && c.approval().is_none() {
        Ok(())
    } else {
        Err(Error::new(Code::Denied, "Only the owner on this computer can change who manages other agents."))
    }
}

// A chat destination alone says nothing about the person who started or steered the work.
// The queue records [] only for authenticated host messages. Missing provenance fails closed.
fn direct(c: &Ctx, db: &Connection, r: &run::Run, tool: &str) -> Result<bool> {
    let Some(private) = c.k.ext::<PrivateChat>() else { return Ok(false) };
    if (private.0)(db, &r.workspace_id, &r.id, &r.agent_id)?.is_none() {
        return Ok(false);
    }
    // The origin of a wording review is scoped to further wording proposals.
    // During replay the answer is held at turn zero. Only a successful result
    // can continue the chat, and never into agent management.
    let wording = (tool == chausar_kernel::policy::PROPOSE_REPLY).then_some(tool);
    Ok(db
        .prepare_cached(
            "SELECT 1 FROM conversations c WHERE c.id=?1 AND c.parent_id IS NULL
         AND EXISTS (SELECT 1 FROM run_inputs WHERE run_id=?2 AND kind='message' AND turn IS NOT NULL)
         AND NOT EXISTS (SELECT 1 FROM run_inputs i LEFT JOIN messages m ON m.id=i.ref
           AND m.conversation_id=c.id AND m.workspace_id=c.workspace_id AND m.sender='owner'
           AND m.device_id IS NULL AND m.state='complete'
           LEFT JOIN channel_owner_origins o ON o.message_id=m.id
           WHERE i.run_id=?2 AND i.kind='message' AND (o.devices IS NULL OR o.devices<>'[]'))
         AND NOT EXISTS (SELECT 1 FROM channel_instruction_origins
           WHERE run_id=?2 AND (role<>'owner' OR device_id IS NOT NULL))
         AND NOT EXISTS (SELECT 1 FROM run_inputs i WHERE i.run_id=?2
           AND i.kind NOT IN ('message','status','resume','check')
           AND NOT EXISTS (SELECT 1 FROM channel_instruction_origins o
             WHERE o.run_id=i.run_id AND o.input_id=i.id))
         AND NOT EXISTS (SELECT 1 FROM run_inputs i WHERE i.run_id=?2
           AND i.kind IN ('approval_answer','news') AND i.ref GLOB 'approval:*'
           AND NOT EXISTS (SELECT 1 FROM approvals a
             WHERE a.id=substr(i.ref,length('approval:')+1) AND a.workspace_id=c.workspace_id AND a.tool=?3
               AND a.actor->>'$.kind'='agent' AND a.actor->>'$.run_id'=?2 AND a.actor->>'$.agent_id'=?4
               AND ((i.kind='news' AND a.state='done')
                 OR (i.kind='approval_answer' AND i.turn=0 AND a.state='approved' AND a.id=?5))))
         AND NOT EXISTS (SELECT 1 FROM runs r WHERE r.id=?2 AND r.goal IS NOT NULL
           AND coalesce(r.goal_by->>'$.by.kind','owner') IN ('owner','person')
           AND NOT EXISTS (SELECT 1 FROM channel_instruction_origins o
             WHERE o.run_id=r.id AND o.input_id IS NULL))",
        )?
        .exists(params![r.conversation_id, r.id, wording, r.agent_id, c.approval()])?)
}

// Preparing shared email copy needs a direct owner chat and both Inbox tools.
// It does not depend on permission to manage other agents.
pub(crate) fn reply_library(c: &Ctx, db: &Connection, reviewing: bool) -> Result<()> {
    inbox_proposal(c, db, reviewing, chausar_kernel::policy::PROPOSE_REPLY)
}

pub(crate) fn business_note(c: &Ctx, db: &Connection, text: Option<&str>) -> Result<()> {
    // A request for facts can be the owner reviewing a waiting approval.
    // Discovery and fresh calls also check the live turn with no text.
    inbox_proposal(c, db, text.is_some(), chausar_kernel::kernel::PROPOSE_BUSINESS_NOTE)?;
    // A model cannot offer a fact copied from another sender, a tool, an
    // earlier conversation or a private follow-up. Only plain owner text.
    if let Some(text) = text {
        let run = c.actor.run_id().ok_or_else(denied)?;
        if !db.prepare_cached(
            "SELECT 1 FROM run_inputs i JOIN message_parts p ON p.message_id=i.ref AND p.idx=0
             WHERE i.id=(SELECT max(id) FROM run_inputs WHERE run_id=? AND kind='message' AND turn IS NOT NULL)
               AND p.body->>'$.type'='text' AND p.item IS NOT 'channel-routing'
               AND instr(p.body->>'$.text',?)>0
               AND NOT EXISTS(SELECT 1 FROM message_parts x WHERE x.message_id=i.ref AND x.idx<>0)"
        )?.exists(params![run,text])? {
            return Err(denied());
        }
    }
    Ok(())
}

fn inbox_proposal(c: &Ctx, db: &Connection, reviewing: bool, tool: &str) -> Result<()> {
    let Actor::Agent { agent_id, run_id } = &c.actor else { return Err(denied()) };
    let ws = c.workspace()?;
    let r = run::in_workspace(db, ws, run_id).map_err(|_| denied())?;
    if r.agent_id != *agent_id
        || !crate::side_work::source_kind(&r)
        || r.depth != 0
        || chausar_kernel::base::workspace(db, ws)?.state != chausar_kernel::base::WorkspaceState::Active
        || r.root_run_id != r.id
        || r.task_id.is_some()
        || !matches!(r.state, RunState::Working | RunState::Waiting)
        || (!reviewing && (r.state != RunState::Working || !r.turn_open))
        || !crate::access::of_run(db, run_id)?.is_empty()
        || crate::queue::request::restricted(db, run_id)?
        || !direct(c, db, &r, tool)?
    {
        return Err(denied());
    }
    let agent = super::in_workspace(db, ws, agent_id)?;
    for tool in [tool, "inbox.thread"] {
        if !crate::only::within(r.tools.as_deref(), tool)
            || !crate::toolbox::profile_allows(&agent.profile.tools, tool)
        {
            return Err(denied());
        }
    }
    Ok(())
}

pub(crate) fn check(c: &Ctx, db: &Connection, tool: &str) -> Result<()> {
    eligible(c, db, tool, c.approval().is_some())
}

// Rebuilding the approval card and applying the owner's decision may happen while the
// requesting turn is waiting. Discovery and new calls require an open turn.
pub(super) fn eligible(c: &Ctx, db: &Connection, tool: &str, reviewing: bool) -> Result<()> {
    let Actor::Agent { agent_id, run_id } = &c.actor else {
        // A workflow shaped by another agent cannot turn that delegation into an owner chat.
        return if matches!(c.actor, Actor::Workflow { reach: Some(_), .. }) {
            Err(denied())
        } else {
            Ok(())
        };
    };
    let ws = c.workspace()?;
    let r = run::in_workspace(db, ws, run_id).map_err(|_| denied())?;
    if r.agent_id != *agent_id
        || r.parent_run_id.is_some()
        || r.root_run_id != r.id
        || r.task_id.is_some()
        || r.depth != 0
        || !matches!(r.state, RunState::Working | RunState::Waiting)
        || (!reviewing && (r.state != RunState::Working || !r.turn_open))
        || !crate::only::within(r.tools.as_deref(), tool)
        || !crate::access::of_run(db, run_id)?.is_empty()
        || crate::hand::of_run(db, agent_id, run_id)?.len() != 1
        || crate::queue::request::restricted(db, run_id)?
    {
        return Err(denied());
    }
    // Discovery asks once per operation. Do not load the agent's unread counts or activity.
    let profile: super::Profile = db
        .prepare_cached(
            "SELECT profile FROM agents WHERE workspace_id=? AND id=? AND state='active' AND hidden=0",
        )?
        .query_row([ws, agent_id.as_str()], |row| chausar_kernel::json_col(row, "profile"))
        .optional()?
        .ok_or_else(denied)?;
    let mode = profile.management.mode;
    if mode == ManagementMode::Off || !crate::toolbox::profile_allows(&profile.tools, tool) {
        return Err(denied());
    }
    let allowed = match (&r.kind, &r.actor) {
        (RunKind::Chat, Actor::Owner) => direct(c, db, &r, tool)?,
        (RunKind::Ask, Actor::Workflow { reach: None, .. })
            if mode == ManagementMode::ChatAndCheckIns && tool != super::profile_proposal::OP =>
        {
            let Some(occurrence) = crate::ask::routine_run(&r.actor) else { return Err(denied()) };
            let Some(resolve) = c.k.ext::<ResolveCheckIn>() else { return Err(denied()) };
            db.prepare_cached(
                "SELECT 1 FROM conversations WHERE id=? AND workspace_id=? AND kind='work'
                    AND state='open' AND routine_run_id=? AND parent_id IS NULL AND channel_id IS NULL",
            )?
            .exists(params![r.conversation_id, ws, occurrence])?
                && (resolve.0)(db, ws, &r.actor, c.k.now())?.is_some()
        }
        _ => false,
    };
    if allowed { Ok(()) } else { Err(denied()) }
}

pub(super) fn check_update(c: &Ctx, input: &serde_json::Value, reviewing: bool) -> Result<()> {
    if !input["management"].is_null() {
        owner(c)?;
    }
    if c.actor.agent_id().is_some_and(|id| Some(id) == input["id"].as_str()) {
        return Ok(());
    }
    if reviewing { review(c, "agents.update") } else { before(c, "agents.update") }
}

pub(crate) fn review(c: &Ctx, tool: &str) -> Result<()> {
    if !matches!(c.actor, Actor::Agent { .. } | Actor::Workflow { .. }) {
        return Ok(());
    }
    c.read(|db| eligible(c, db, tool, true))
}

pub(crate) fn available(c: &Ctx, tool: &str) -> bool {
    before(c, tool).is_ok()
}

pub(crate) fn before(c: &Ctx, tool: &str) -> Result<()> {
    if !matches!(c.actor, Actor::Agent { .. } | Actor::Workflow { .. }) {
        return Ok(());
    }
    c.read(|db| check(c, db, tool))
}

/// Approval replay calls the handler directly and may arrive long after discovery or preflight.
pub(crate) fn guarded(c: Ctx, tool: &'static str) -> Result<Ctx> {
    before(&c, tool)?;
    if !matches!(c.actor, Actor::Agent { .. }) {
        return Ok(c);
    }
    let caller = c.clone();
    Ok(c.with_write_check(move |db| check(&caller, db, tool)))
}
