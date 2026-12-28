//! An agent can ask for a fresh context in its own direct chat at the end of a successful turn.
use super::{
    Conversation, ConversationState, context_busy, direct_context, in_workspace, write_context_reset,
};
use crate::agent::{self, AgentState};
use crate::run::{self, Run, RunKind};
use chausar_kernel::{Actor, Code, Ctx, DONE, Effect, Empty, Error, NewEvent, Op, Result, Setup, Tx, base};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

const REQUEST: &str = "conversations.request_fresh_context";
const REQUESTED: &str = "fresh_context_requested";

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Choice {
    #[default]
    Default,
    On,
    Off,
}

#[derive(Default, Serialize, Deserialize)]
struct Setting {
    revision: String,
    choice: Choice,
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    server: Setting,
    agents: BTreeMap<String, Setting>,
}

impl Saved {
    fn read(db: &Connection) -> Result<Self> {
        Ok(base::setting(db, base::AGENT_STARTED_CHATS)?
            .map(serde_json::from_value)
            .transpose()?
            .unwrap_or_default())
    }

    fn view(&self, agent_id: Option<String>) -> AgentStartedChats {
        let default_on = self.server.choice == Choice::On;
        let (choice, revision) = match &agent_id {
            None => (if default_on { Choice::On } else { Choice::Off }, self.server.revision.clone()),
            Some(id) => {
                let own = self.agents.get(id);
                let revision = own.map_or("", |s| s.revision.as_str());
                (own.map_or(Choice::Default, |s| s.choice), format!("{}/{revision}", self.server.revision))
            }
        };
        AgentStartedChats { agent_id, default_on, choice, revision }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct GetAgentStartedChats {
    agent_id: Option<String>,
}

#[derive(PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AgentStartedChats {
    /// Null explicitly targets the server.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    agent_id: Option<String>,
    default_on: bool,
    choice: Choice,
    revision: String,
}

impl AgentStartedChats {
    fn allowed(&self) -> bool {
        match self.choice {
            Choice::Default => self.default_on,
            Choice::On => true,
            Choice::Off => false,
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetAgentStartedChats {
    previous: AgentStartedChats,
    choice: Choice,
}

fn check_owner(c: &Ctx, db: &Connection, id: Option<&str>) -> Result<()> {
    if c.actor != Actor::Owner || c.approval().is_some() {
        return Err(Error::new(Code::Denied, "Only the owner can manage agent defaults."));
    }
    if let Some(id) = id
        && agent::in_workspace(db, c.workspace()?, id)?.state == AgentState::Archived
    {
        return Err(Error::not_found("agent", id));
    }
    Ok(())
}

fn unavailable() -> Error {
    Error::new(Code::NotAllowedNow, "This piece of work may not use that tool.")
}

fn human_chat_run(run: &Run) -> bool {
    run.kind == RunKind::Chat
        && run.parent_run_id.is_none()
        && run.task_id.is_none()
        && matches!(run.actor, Actor::Owner | Actor::Person { .. })
}

fn own_chat(db: &Connection, run: &Run, chat: &Conversation) -> Result<bool> {
    Ok(chat.state == ConversationState::Open
        && chat.parent_id.is_none()
        && chat.agent_ids == [run.agent_id.as_str()]
        && direct_context(db, chat)?)
}

fn discover(c: &Ctx) -> bool {
    let (Some(id), Ok(run), Ok(ws)) = (c.actor.agent_id(), run::current(c), c.workspace()) else {
        return false;
    };
    if run.workspace_id != ws || id != run.agent_id.as_str() || !human_chat_run(&run) {
        return false;
    }
    c.read(|db| {
        Ok(run::holds(db, &run.id, run.turn)?
            && Saved::read(db)?.view(Some(run.agent_id.clone())).allowed()
            && own_chat(db, &run, &in_workspace(db, ws, &run.conversation_id)?)?)
    })
    .unwrap_or(false)
}

fn authorized(tx: &Tx, run: &Run) -> Result<bool> {
    let agent = agent::in_workspace(tx, &run.workspace_id, &run.agent_id)?;
    Ok(agent.state == AgentState::Active
        && agent.profile.autonomy >= run.autonomy
        && crate::only::within(run.tools.as_deref(), REQUEST)
        && crate::toolbox::profile_allows(&agent.profile.tools, REQUEST)
        && crate::access::run_is_allowed(tx, run)?
        && !crate::plan::closed(tx, &run.agent_id, &run.id)?
        && !chausar_kernel::hold::is_held(tx, &run.workspace_id)?)
}

fn request(c: &Ctx) -> Result<chausar_kernel::Done> {
    let Actor::Agent { agent_id, run_id } = &c.actor else { return Err(unavailable()) };
    let ws = c.workspace()?;
    c.write(|tx| {
        let run = run::in_workspace(tx, ws, run_id)?;
        let setting = Saved::read(tx)?.view(Some(agent_id.clone()));
        let chat = in_workspace(tx, ws, &run.conversation_id)?;
        if c.approval().is_some()
            || c.cancel.is_cancelled()
            || &run.agent_id != agent_id
            || !human_chat_run(&run)
            || !run::holds(tx, run_id, run.turn)?
            || !setting.allowed()
            || !own_chat(tx, &run, &chat)?
            || !authorized(tx, &run)?
        {
            return Err(unavailable());
        }
        if pending_revision(tx, &run)?.as_deref() != Some(setting.revision.as_str()) {
            tx.emit(NewEvent::new(
                ws,
                "runs",
                REQUESTED,
                run_id,
                json!({ "turn": run.turn, "revision": setting.revision }),
            ))?;
        }
        Ok(DONE)
    })
}

fn pending_revision(db: &Connection, run: &Run) -> Result<Option<String>> {
    // Changes to the standing permissions or approval defaults expire the original request.
    Ok(db
        .prepare_cached(
            "SELECT e.data->>'$.revision' FROM events e
         WHERE e.entity_id=?1 AND e.workspace_id=?2 AND e.topic='runs' AND e.kind=?3 AND e.data->>'$.turn'=?4
         AND NOT EXISTS (SELECT 1 FROM events p WHERE p.workspace_id=e.workspace_id AND p.seq>e.seq
             AND p.topic='policies')
         AND NOT EXISTS (SELECT 1 FROM events p WHERE p.entity_id='account:approval_defaults' AND p.seq>e.seq
             AND p.topic='settings')
         ORDER BY e.seq DESC LIMIT 1",
        )?
        .query_row(params![run.id, run.workspace_id, REQUESTED, run.turn], |row| row.get(0))
        .optional()?)
}

pub(crate) fn after_turn(tx: &Tx, run: &Run) -> Result<()> {
    if !human_chat_run(run) {
        return Ok(());
    }
    let Some(revision) = pending_revision(tx, run)? else { return Ok(()) };
    let setting = Saved::read(tx)?.view(Some(run.agent_id.clone()));
    if !setting.allowed() || setting.revision != revision {
        return Ok(());
    }
    let chat = in_workspace(tx, &run.workspace_id, &run.conversation_id)?;
    // The request can end only this turn's context. Leave other work and anything
    // still awaiting a retry in the chat as they are.
    if own_chat(tx, run, &chat)?
        && authorized(tx, run)?
        && !context_busy(tx, &chat)?
        && !tx
            .prepare_cached(
                "SELECT 1 FROM runs WHERE conversation_id=? AND state IN ('failed','over_budget')",
            )?
            .exists([&chat.id])?
    {
        write_context_reset(tx, &run.workspace_id, &chat.id)?;
    }
    Ok(())
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("agents.agent_started_chats", "See whether agents can start fresh chats")
            .ui_only()
            .owner_only(),
        |c: Ctx, i: GetAgentStartedChats| async move {
            c.read(|db| {
                check_owner(&c, db, i.agent_id.as_deref())?;
                Ok(Saved::read(db)?.view(i.agent_id))
            })
        },
    );
    s.ops.add(
        Op::new(
            Effect::Admin,
            "agents.set_agent_started_chats",
            "Choose whether agents can start fresh chats",
        )
        .ui_only()
        .owner_only(),
        |c: Ctx, i: SetAgentStartedChats| async move {
            c.write(|tx| {
                let id = i.previous.agent_id.clone();
                check_owner(&c, tx, id.as_deref())?;
                let mut saved = Saved::read(tx)?;
                if saved.view(id.clone()) != i.previous {
                    return Err(Error::conflict("The fresh chat setting changed. Reload it before saving."));
                }
                if i.choice != i.previous.choice {
                    let setting =
                        Setting { revision: chausar_kernel::new_id("chat_choice"), choice: i.choice };
                    match &id {
                        None if i.choice == Choice::Default => {
                            return Err(Error::invalid("Choose on or off for this server."));
                        }
                        None => saved.server = setting,
                        Some(id) => {
                            saved.agents.insert(id.clone(), setting);
                        }
                    }
                    base::set_setting(tx, base::AGENT_STARTED_CHATS, &json!(saved))?;
                }
                Ok(saved.view(id))
            })
        },
    );
    s.ops.add(
        Op::write(REQUEST, "Request a fresh chat after this reply")
            .describe("Use when your direct chat has grown long. Ask for fresh context after this reply is finished. Earlier messages stay visible. If there is other work waiting, the request is dropped.")
            .idempotent()
            .discover_when(discover)
            .ready(|c, _| async move { if discover(&c) { Ok(()) } else { Err(unavailable()) } })
            .shows_or(|_, _| async { Err(unavailable()) }),
        |c: Ctx, _: Empty| async move { request(&c) },
    );
}
