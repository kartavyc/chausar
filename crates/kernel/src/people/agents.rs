//! Which agents a paired person may use inside a workspace they already have.
//!
//! The owner's choice for one device in one workspace is an [`AgentScope`]: a level for each agent
//! named, and nothing for every other one, also those added later. It only takes away. The role and
//! the workspaces of the device stay the ceiling, and without a choice nothing changes.
//!
//! It is kept at the one door every call goes through, on top of the workspace rule:
//! 1. **What is open.** With a choice, only the operations in [`WITH_CHOSEN_AGENTS`] run. Anything
//!    else is refused until somebody decides it here, because it could be about any agent.
//! 2. **What goes in.** An id belonging to a hidden agent is indistinguishable from a missing one.
//!    One they may see but may not write to or manage is refused.
//! 3. **What comes out.** Whatever carries the id of a hidden agent, or of anything of its, is left
//!    out. A record that was only made or changed by one keeps its place with the name taken off.
//!
//! A chat belongs to everyone in it and everyone who ever wrote in it, so a group is open only as far
//! as the least of them. Work a person sets going is limited where runs start (the agents module).

use super::{Door, nothing_here};
use crate::error::{Code, Error, Result};
use crate::kernel::{Actor, Ctx, Kernel};
use crate::{Event, Signal};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// How far a person may go with one agent. Each level includes the ones before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AgentLevel {
    /// The agent does not exist for them.
    None,
    /// See it, its chats and its work.
    View,
    /// Also write to it and give it work.
    Chat,
    /// Also pause it, put it or its chats away, and change how it looks in the list.
    Manage,
}

/// The owner's choice for one device in one workspace. An agent that is not named is hidden.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentScope(pub BTreeMap<String, AgentLevel>);
impl AgentScope {
    pub fn level(&self, agent: &str) -> AgentLevel {
        self.0.get(agent).copied().unwrap_or(AgentLevel::None)
    }
    /// The least of these agents' levels: what someone may do with something they share.
    pub fn least<'a>(&self, agents: impl IntoIterator<Item = &'a String>) -> AgentLevel {
        agents.into_iter().map(|a| self.level(a)).min().unwrap_or(AgentLevel::Manage)
    }
}

/// The server's answer for a device in a workspace; `None` when the owner has not chosen agents.
pub type AgentScopeFn = fn(&Connection, &str, &str) -> Result<Option<AgentScope>>;

/// Whose a record is, among the agents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tie {
    /// Nobody's in particular.
    Apart,
    /// These agents', all of them.
    Agents(BTreeSet<String>),
    /// It was one of an agent's records, and is no longer there to say whose.
    Gone,
}
/// A module's answer about ids it made; `None` for anyone else's.
pub type TieFn = fn(&Connection, &str) -> Result<Option<Tie>>;

/// What an operation does for someone with chosen agents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum With {
    /// About agents, and needs at least this level for each one it touches.
    Agents(AgentLevel),
    /// The workspace's own records. A hidden agent's id in the answer is taken off.
    Records,
}

/// Operations open to a device limited to chosen agents. Other operations are closed.
pub const WITH_CHOSEN_AGENTS: &[(&str, With)] = {
    use AgentLevel::{Chat, Manage, View};
    use With::{Agents, Records};
    &[
        ("agents.list", Agents(View)),
        ("agents.get", Agents(View)),
        ("agents.notification_preference", Agents(View)),
        ("agents.set_notification_preference", Agents(View)),
        ("agents.lead", Agents(View)),
        ("agents.portrait", Agents(View)),
        ("agents.templates", Agents(View)),
        ("agents.ask", Agents(Chat)),
        ("agents.update", Agents(Manage)),
        ("agents.arrange", Agents(Manage)),
        ("agents.pause", Agents(Manage)),
        ("agents.archive", Agents(Manage)),
        ("conversations.list", Agents(View)),
        ("conversations.get", Agents(View)),
        ("conversations.cart", Agents(View)),
        ("conversations.cart_quantity", Agents(Chat)),
        ("conversations.channel", Agents(View)),
        ("conversations.channel_memories", Agents(View)),
        ("conversations.channel_alerts", Agents(View)),
        ("conversations.set_channel_alerts", Agents(View)),
        ("conversations.alert_pause", Agents(View)),
        ("conversations.set_alert_pause", Agents(View)),
        ("conversations.catch_up", Agents(View)),
        ("conversations.recap", Agents(View)),
        ("conversations.digest_senders", Agents(View)),
        ("conversations.team_chat", Agents(View)),
        ("conversations.suggestion", Agents(View)),
        // A reader's own place in a chat, which says nothing to the agent.
        ("conversations.read", Agents(View)),
        ("conversations.visit", Agents(View)),
        ("conversations.create", Agents(Chat)),
        ("conversations.update", Agents(Chat)),
        ("conversations.branch", Agents(Chat)),
        ("conversations.reset_context", Agents(Chat)),
        ("conversations.context", Agents(View)),
        ("conversations.compact", Agents(Chat)),
        ("conversations.compact_now", Agents(Chat)),
        ("conversations.discuss", Agents(Chat)),
        ("conversations.side_question", Agents(Chat)),
        ("conversations.open_message_side", Agents(Chat)),
        ("conversations.open_member_chat", Agents(Chat)),
        ("conversations.start_member_thread", Agents(Chat)),
        ("conversations.member_threads", Agents(Chat)),
        ("conversations.member_thread_source", Agents(Chat)),
        ("conversations.member_memories", Agents(Chat)),
        ("conversations.save_member_memory", Agents(Chat)),
        ("conversations.forget_member_memory", Agents(Chat)),
        ("conversations.message_sides", Agents(View)),
        ("conversations.pause", Agents(Manage)),
        ("conversations.resume", Agents(Manage)),
        ("conversations.archive", Agents(Manage)),
        ("conversations.restore", Agents(Manage)),
        ("messages.list", Agents(View)),
        ("messages.record_revision", Agents(Chat)),
        ("messages.get", Agents(View)),
        ("messages.products", Agents(View)),
        ("messages.product_photo", Agents(View)),
        ("messages.side_result", Agents(View)),
        ("messages.digest_entries", Agents(View)),
        ("messages.history", Agents(View)),
        ("messages.search", Agents(View)),
        ("messages.queue", Agents(View)),
        ("messages.send", Agents(Chat)),
        ("messages.start_with_skills", Agents(Chat)),
        ("messages.post_to_team", Agents(Chat)),
        ("messages.forward_preview", Agents(View)),
        ("messages.forward", Agents(View)),
        ("messages.answer", Agents(Chat)),
        ("messages.local_file_request", Agents(Chat)),
        ("messages.answer_local_file", Agents(Chat)),
        ("messages.edit", Agents(Chat)),
        ("messages.remove", Agents(Chat)),
        ("messages.react", Agents(Chat)),
        ("messages.pin", Agents(Chat)),
        ("messages.heard", Agents(Chat)),
        ("messages.exclude_image", Agents(Chat)),
        ("messages.queue_hold", Agents(Chat)),
        ("messages.queue_release", Agents(Chat)),
        ("messages.queue_continue", Agents(Chat)),
        ("messages.queue_cancel", Agents(Chat)),
        ("messages.queue_edit", Agents(Chat)),
        ("messages.queue_reorder", Agents(Chat)),
        ("messages.queue_now", Agents(Chat)),
        ("messages.queue_steer", Agents(Chat)),
        ("messages.queue_new_chat", Agents(Chat)),
        ("messages.queue_side_chat", Agents(Chat)),
        ("runs.list", Agents(View)),
        ("runs.get", Agents(View)),
        ("runs.helpers", Agents(View)),
        ("runs.notices", Agents(View)),
        ("notices.list", Agents(View)),
        ("runs.stop", Agents(Chat)),
        ("runs.steer", Agents(Chat)),
        ("runs.guide", Agents(Chat)),
        ("runs.resume", Agents(Chat)),
        ("tasks.list", Agents(View)),
        ("tasks.get", Agents(View)),
        ("tasks.follow_ups", Agents(View)),
        ("follow_ups.state", Records),
        ("follow_ups.decide", Agents(View)),
        ("tasks.people", Agents(View)),
        ("tasks.scratchpad", Records),
        ("tasks.save_scratchpad", Records),
        ("tasks.assigned", Agents(View)),
        ("tasks.create", Agents(Chat)),
        ("tasks.update", Agents(Chat)),
        ("tasks.delegate", Agents(Chat)),
        ("tasks.handoff_options", Agents(Chat)),
        ("tasks.handoff", Agents(Chat)),
        ("tasks.assign_person", Agents(Chat)),
        ("tasks.create_for_person", Agents(Chat)),
        ("direct.people", Agents(View)),
        ("direct.page", Agents(View)),
        ("direct.send", Agents(View)),
        ("direct.share", Agents(View)),
        ("direct.resolve", Agents(View)),
        ("direct.read", Agents(View)),
        ("direct.pulse", Agents(View)),
        ("people.me", Agents(View)),
        ("people.list", Agents(View)),
        ("people.chat_colours", Agents(View)),
        ("people.set_chat_colour", Agents(View)),
        ("people.audiences", Agents(View)),
        ("people.team_rooms", Agents(View)),
        ("team_names.status", Records),
        ("team_names.request_code", Records),
        ("team_names.accept", Records),
        ("team_names.decline", Records),
        ("team_names.rename", Records),
        ("devices.preview_leave_server", Agents(View)),
        ("devices.leave_server", Agents(View)),
        ("devices.sign_out", Agents(View)),
        ("workspaces.list", Records),
        ("workspaces.sync_collections", Records),
        ("workspaces.get", Records),
        ("system.operations", Agents(View)),
        ("system.machines", Agents(View)),
        ("view.check", Agents(View)),
        // The named tool is a call of its own, with every check.
        ("tools.call", Agents(View)),
        ("approvals.mail_confirmation", Records),
        ("approvals.confirm_mail", Agents(Chat)),
        ("objects.get", Records),
        ("objects.query", Records),
        ("objects.types", Records),
    ]
};

/// What `WITH_CHOSEN_AGENTS` says about `op`; `None` keeps it closed.
pub fn with_chosen(op: &str) -> Option<With> {
    WITH_CHOSEN_AGENTS.iter().find(|(n, _)| *n == op).map(|(_, w)| *w)
}

/// News someone with chosen agents may hear. The first kind only when it is known whose it is.
const AGENT_TOPICS: &[&str] = &["agents", "conversations", "messages", "queued_messages", "runs", "tasks"];
const RECORD_TOPICS: &[&str] =
    &["workspaces", "objects", "object_types", "money", "calendar", "inbox", "settings", "providers"];

pub fn unavailable() -> Error {
    Error::new(Code::Denied, "Agent assignments do not include this action.")
        .recovery("Ask the owner if you need it.")
}
/// The answer for an agent they may see, and may not use this way.
pub fn too_far(need: AgentLevel) -> Error {
    let error = match need {
        AgentLevel::Manage => Error::new(Code::Denied, "You need permission to manage this agent."),
        _ => Error::new(Code::Denied, "You need permission to chat with this agent."),
    };
    error.recovery("Ask the owner to change your access to this agent.")
}

/// What the door found out about the agents a call touches.
pub(crate) struct Chosen {
    scope: AgentScope,
    records: bool,
    need: AgentLevel,
    ids: BTreeSet<String>,
}

type Seen = HashMap<String, bool>;

impl Kernel {
    /// The owner's choice of agents for `actor` in `ws`, read as it is now. `None` is no choice.
    pub fn agent_scope(&self, actor: &Actor, ws: Option<&str>) -> Result<Option<AgentScope>> {
        match (actor, ws) {
            (Actor::Person { device_id, .. }, Some(ws)) => {
                self.db().read(|c| self.scope_in(c, device_id, ws))
            }
            _ => Ok(None),
        }
    }
    /// Resolve the grant from the same snapshot as the records it protects.
    pub fn scope_in(&self, c: &Connection, device: &str, ws: &str) -> Result<Option<AgentScope>> {
        self.db().agent_scope.map_or(Ok(None), |f| f(c, device, ws))
    }
    /// Whose `id` is. An error counts as an agent nobody was given.
    fn tie_in(&self, c: &Connection, id: &str) -> Result<Tie> {
        // An agent answers for itself, also once it is gone.
        if id.starts_with("agt_") {
            return Ok(Tie::Agents([id.to_string()].into()));
        }
        for f in self.ties() {
            if let Some(t) = f(c, id)? {
                return Ok(t);
            }
        }
        Ok(Tie::Apart)
    }
    fn tie(&self, id: &str) -> Tie {
        self.db().read(|c| self.tie_in(c, id)).unwrap_or(Tie::Gone)
    }
    fn level_of(&self, scope: &AgentScope, id: &str) -> AgentLevel {
        level_of(scope, self.tie(id))
    }
    /// Check an id discovered after input decoding, such as a shared message or work selected by a query.
    pub fn check_agent_access(
        &self,
        c: &Connection,
        actor: &Actor,
        ws: &str,
        id: &str,
        need: AgentLevel,
    ) -> Result<()> {
        if let Actor::Person { device_id, .. } = actor
            && let Some(scope) = self.scope_in(c, device_id, ws)?
        {
            require(level_of(&scope, self.tie_in(c, id)?), need)?;
        }
        Ok(())
    }
    fn hides(&self, scope: &AgentScope, id: &str, seen: &mut Seen) -> bool {
        if let Some(h) = seen.get(id) {
            return *h;
        }
        let h = self.level_of(scope, id) == AgentLevel::None;
        seen.insert(id.into(), h);
        h
    }
    fn hidden_in(&self, scope: &AgentScope, v: &Value, seen: &mut Seen) -> bool {
        match v {
            Value::String(s) => super::ids_in(s).into_iter().any(|id| self.hides(scope, id, seen)),
            Value::Array(a) => a.iter().any(|x| self.hidden_in(scope, x, seen)),
            Value::Object(m) => m.iter().any(|(k, x)| {
                super::ids_in(k).into_iter().any(|id| self.hides(scope, id, seen))
                    || self.hidden_in(scope, x, seen)
            }),
            _ => false,
        }
    }
    fn prune_hidden(&self, scope: &AgentScope, v: Value, seen: &mut Seen) -> Value {
        match v {
            Value::Array(a) => {
                Value::Array(a.into_iter().filter(|x| !self.hidden_in(scope, x, seen)).collect())
            }
            Value::Object(m) => {
                Value::Object(m.into_iter().map(|(k, x)| (k, self.prune_hidden(scope, x, seen))).collect())
            }
            v => v,
        }
    }
    /// Someone's news, once their workspace is known to be right.
    pub(super) fn event_for_scope(&self, scope: &AgentScope, e: &Event) -> bool {
        let deleted = scoped_deletion(scope, e);
        let mut seen = Seen::new();
        if deleted {
            // The deletion records the agent audience before the entity row goes away.
            seen.insert(e.entity_id.clone(), false);
        }
        let whole = serde_json::to_value(e).unwrap_or(Value::Null);
        if self.hidden_in(scope, &whole, &mut seen) {
            return false;
        }
        if AGENT_TOPICS.contains(&e.topic.as_str()) {
            return deleted
                || matches!(self.tie(&e.entity_id), Tie::Agents(a) if scope.least(&a) >= AgentLevel::View);
        }
        RECORD_TOPICS.contains(&e.topic.as_str())
    }
    /// Chat content follows the chat's access. The empty colour refresh follows the workspace.
    pub(super) fn signal_for_scope(&self, scope: &AgentScope, s: &Signal) -> bool {
        if s.kind == "chat_colours_changed" && s.data.is_null() && s.workspace_id.as_ref() == Some(&s.channel)
        {
            return true;
        }
        let theirs = matches!(self.tie(&s.channel), Tie::Agents(a) if scope.least(&a) >= AgentLevel::View);
        theirs && !self.hidden_in(scope, &s.data, &mut Seen::new())
    }
}

fn scoped_deletion(scope: &AgentScope, e: &Event) -> bool {
    if e.kind != "deleted" {
        return false;
    }
    // Private side deletions still go through the reader and workspace checks in may_hear.
    let supported = match e.topic.as_str() {
        "conversations" => {
            e.entity_id.starts_with("cnv_")
                && e.data["model_client"] == true
                && e.data["side_reader"].is_string()
        }
        "messages" => {
            e.entity_id.starts_with("msg_")
                && e.data["conversation_id"].as_str().is_some_and(|id| id.starts_with("cnv_"))
        }
        _ => false,
    };
    supported
        && e.data["deleted_agent_ids"].as_array().is_some_and(|ids| {
            !ids.is_empty()
                && ids.iter().all(|id| id.as_str().is_some_and(|id| scope.level(id) >= AgentLevel::View))
        })
}

fn level_of(scope: &AgentScope, tie: Tie) -> AgentLevel {
    match tie {
        Tie::Agents(a) => scope.least(&a),
        Tie::Apart => AgentLevel::Manage,
        Tie::Gone => AgentLevel::None,
    }
}

fn require(have: AgentLevel, need: AgentLevel) -> Result<()> {
    if have == AgentLevel::None {
        Err(nothing_here())
    } else if have < need {
        Err(too_far(need))
    } else {
        Ok(())
    }
}

/// The second half of the door, for someone whose agents the owner chose.
pub(super) fn door(c: &Ctx, name: &str, door: &mut Door, input: Value) -> Result<Value> {
    let Some(scope) = c.k.agent_scope(&c.actor, c.workspace_opt().as_deref())? else { return Ok(input) };
    let (need, records) = match with_chosen(name) {
        Some(With::Agents(need)) => (need, false),
        Some(With::Records) => (AgentLevel::View, true),
        None => return Err(unavailable()),
    };
    if name == "runs.stop" && input["all"].as_bool() == Some(true) {
        return Err(unavailable());
    }
    let ids: BTreeSet<String> = super::ids_in(&input.to_string()).into_iter().map(str::to_string).collect();
    // Check all ids together so a hidden id masks a lower-level refusal.
    let have = ids.iter().map(|id| c.k.level_of(&scope, id)).min().unwrap_or(AgentLevel::Manage);
    require(have, need)?;
    door.chosen = Some(Chosen { scope, records, need, ids });
    Ok(input)
}
pub(super) fn check_current(c: &Ctx, db: &Connection, chosen: Option<&Chosen>) -> Result<()> {
    if let (Actor::Person { device_id, role: crate::Role::Member }, Some(ws), Some(can_write)) =
        (&c.actor, c.workspace_opt(), c.k.db().member_write)
        && !can_write(db, device_id, &ws)?
    {
        return Err(nothing_here());
    }
    let current = check_grant(c, db, chosen)?;
    if let (Some(scope), Some(chosen)) = (current, chosen) {
        for id in &chosen.ids {
            require(level_of(&scope, c.k.tie_in(db, id)?), chosen.need)?;
        }
    }
    Ok(())
}

pub(super) fn check_grant(c: &Ctx, db: &Connection, chosen: Option<&Chosen>) -> Result<Option<AgentScope>> {
    let (Actor::Person { device_id, .. }, Some(ws)) = (&c.actor, c.workspace_opt()) else { return Ok(None) };
    let current = c.k.scope_in(db, device_id, &ws)?;
    if current.as_ref() != chosen.map(|x| &x.scope) {
        return Err(nothing_here());
    }
    Ok(current)
}

/// The second half of the answer.
pub(super) fn answer(k: &Kernel, chosen: &Chosen, v: Value) -> Result<Value> {
    let (scope, mut seen) = (&chosen.scope, Seen::new());
    if chosen.records {
        let mut text = v.to_string();
        let all = text.clone();
        let mut hid = false;
        for id in super::ids_in(&all).into_iter().collect::<BTreeSet<_>>() {
            if k.hides(scope, id, &mut seen) {
                text = text.replace(id, &crate::db::new_id(id.split('_').next().unwrap_or("id")));
                hid = true;
            }
        }
        return if hid { Ok(serde_json::from_str(&text)?) } else { Ok(v) };
    }
    let v = k.prune_hidden(scope, v, &mut seen);
    if k.hidden_in(scope, &v, &mut seen) { Err(nothing_here()) } else { Ok(v) }
}

/// Whether this list row would be dropped. Workspace records keep their place with ids taken off.
pub(super) fn hides_list_item(k: &Kernel, chosen: &Chosen, item: &Value) -> bool {
    !chosen.records && k.hidden_in(&chosen.scope, item, &mut Seen::new())
}

/// Whether an error speaks of something hidden.
pub(super) fn tells(k: &Kernel, chosen: &Chosen, words: &Value) -> bool {
    k.hidden_in(&chosen.scope, words, &mut Seen::new())
}

/// Told, in the same step, that a device may do less with agents in a workspace than before, so the
/// work it had going can end.
pub struct AgentsNarrowed(pub fn(&crate::Tx, &str, &str) -> Result<()>);

/// Check a grant against the current agent table, including archived agents.
pub struct AgentInWorkspace(pub fn(&Connection, &str, &str) -> Result<bool>);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_least_agent_decides_and_a_stranger_is_nobody() {
        let s = AgentScope([("agt_a".into(), AgentLevel::Manage), ("agt_b".into(), AgentLevel::View)].into());
        let of = |ids: &[&str]| s.least(&ids.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(of(&["agt_a"]), AgentLevel::Manage);
        assert_eq!(of(&["agt_a", "agt_b"]), AgentLevel::View);
        assert_eq!(of(&["agt_a", "agt_new"]), AgentLevel::None);
    }
    #[test]
    fn what_nobody_decided_is_closed() {
        assert_eq!(with_chosen("messages.send"), Some(With::Agents(AgentLevel::Chat)));
        assert_eq!(with_chosen("objects.query"), Some(With::Records));
        for op in
            ["workflows.run", "routines.run_now", "activity.list", "memory.search", "files.list", "tasks.new"]
        {
            assert_eq!(with_chosen(op), None, "{op}");
        }
    }
}
