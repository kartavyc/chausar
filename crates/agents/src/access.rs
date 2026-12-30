//! What the owner's choice of agents for a paired person means here: whose each record is, and how
//! far work goes that such a person set going, changed or joined.
//!
//! The kernel turns away calls that name an agent they may not use (`chausar_kernel::people::agents`).
//! An agent has no such door, and would read or pass on for them what they cannot reach themselves.
//! So every device with a hand in a run is written down with it, a run starts only if they may all
//! write to its agent, and it has only the tools in [`TOOLS`].

use crate::agent::{self, Agent};
use crate::hand::Hand;
use crate::queue::openai;
use crate::run::{self, flow};
use chausar_kernel::people::agents::{AgentInWorkspace, AgentLevel, AgentsNarrowed, Tie, too_far};
use chausar_kernel::{Autonomy, Error, Event, Kernel, Result, Setup, Subscriber, Tx};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::BTreeSet;
use std::sync::Arc;

pub(crate) const ACCESS_CHANGED: &str = "The owner changed which agents this person can use.";
pub(crate) const MIGRATION: &str = include_str!("access.sql");

/// Run tools and new tasks for teammates the requesters can use.
pub(crate) const TOOLS: &[&str] =
    &["messages.ask", "runs.goal", "runs.plan", "runs.report", "tasks.delegate"];

/// The least these people may do with `agent`. Without any choice it is everything.
fn level(tx: &Tx, ws: &str, people: &[String], agents: &[String]) -> Result<AgentLevel> {
    let mut least = AgentLevel::Manage;
    for device in people {
        if let Some(scope) = tx.agent_scope(device, ws)? {
            least = least.min(scope.least(agents));
        }
    }
    Ok(least)
}
/// Whether the owner chose agents for any of these people here.
pub(crate) fn limited(tx: &Tx, ws: &str, people: &[String]) -> Result<bool> {
    for device in people {
        if tx.agent_scope(device, ws)?.is_some() {
            return Ok(true);
        }
    }
    Ok(false)
}
/// Whether they may all give work to `agent`.
pub(crate) fn may_give(tx: &Tx, ws: &str, people: &[String], agent: &str) -> Result<bool> {
    Ok(level(tx, ws, people, &[agent.to_string()])? >= AgentLevel::Chat)
}
/// Refuse work for an agent that one of them may not write to.
pub(crate) fn check(tx: &Tx, ws: &str, people: &[String], agent: &str) -> Result<()> {
    match level(tx, ws, people, &[agent.to_string()])? {
        AgentLevel::None => Err(Error::not_found("agent", agent)),
        AgentLevel::View => Err(too_far(AgentLevel::Chat)),
        _ => Ok(()),
    }
}
fn chat_level(tx: &Tx, ws: &str, people: &[String], chat: &str) -> Result<AgentLevel> {
    if !limited(tx, ws, people)? {
        return Ok(AgentLevel::Manage);
    }
    let Some(Tie::Agents(agents)) = conversation(tx, chat)? else { return Ok(AgentLevel::None) };
    level(tx, ws, people, &agents.into_iter().collect::<Vec<_>>())
}
/// Whether they may still write in this chat, which belongs to everyone in it.
pub(crate) fn may_write(tx: &Tx, ws: &str, people: &[String], chat: &str) -> Result<bool> {
    Ok(chat_level(tx, ws, people, chat)? >= AgentLevel::Chat)
}
pub(crate) fn check_chat(tx: &Tx, ws: &str, people: &[String], chat: &str) -> Result<()> {
    match chat_level(tx, ws, people, chat)? {
        AgentLevel::None => Err(chausar_kernel::people::nothing_here()),
        AgentLevel::View => Err(too_far(AgentLevel::Chat)),
        _ => Ok(()),
    }
}

pub(crate) fn run_is_allowed(tx: &Tx, r: &run::Run) -> Result<bool> {
    let people = of_run(tx, &r.id)?;
    let model_chat = openai::private_chat(tx, &r.conversation_id)?;
    if model_chat
        && (r.autonomy > Autonomy::Suggest
            || !openai::mcp::run_current(tx, r)?
            || !r.computer_blocked
            || !openai::accepts_run(tx, &r.workspace_id, &r.conversation_id, &r.agent_id, r.kind, &r.actor)?)
    {
        return Ok(false);
    }
    for device in &people {
        if !tx.member_can_write(device, &r.workspace_id)?
            || (model_chat && !openai::current_reader(tx, &r.conversation_id, device)?)
        {
            return Ok(false);
        }
    }
    Ok(may_give(tx, &r.workspace_id, &people, &r.agent_id)?
        && may_write(tx, &r.workspace_id, &people, &r.conversation_id)?)
}

/// The person whose own call this is.
pub(crate) fn caller(tx: &Tx) -> Vec<String> {
    tx.actor().strip_prefix("person:").map(str::to_string).into_iter().collect()
}
/// The caller may give work to these agents.
pub(crate) fn check_caller(tx: &Tx, ws: &str, agents: &[String]) -> Result<()> {
    let who = caller(tx);
    agents.iter().try_for_each(|a| check(tx, ws, &who, a))
}
/// An agent by id or name, for work the caller gives it. The kernel only sees ids go by.
pub(crate) fn find(tx: &Tx, ws: &str, who: &str, people: &[String]) -> Result<Agent> {
    let a = agent::find(tx, ws, who)?;
    if let Err(e) = check(tx, ws, people, &a.id) {
        // A name the member cannot use must have the same response as a missing one.
        if e.code == chausar_kernel::Code::NotFound {
            return Err(Error::not_found("agent", who).recovery("See who is here with agents.list."));
        }
        return Err(e);
    }
    Ok(a)
}

/// Include people who joined ancestors after this run started. The initiating actor
/// also links a delayed task to its source when that source has already ended.
pub(crate) fn of_run(c: &Connection, run_id: &str) -> Result<Vec<String>> {
    let mut q = c.prepare_cached(
        "WITH RECURSIVE line(id, workspace, parent, actor, people) AS (
            SELECT id, workspace_id, parent_run_id, actor, people FROM runs WHERE id=?1
            UNION SELECT r.id, r.workspace_id, r.parent_run_id, r.actor, r.people
              FROM line JOIN runs r ON r.workspace_id=line.workspace
               AND (r.id=line.parent OR (line.actor->>'$.kind'='agent' AND r.id=line.actor->>'$.run_id'))
        ) SELECT person.value FROM line, json_each(line.people) person
          UNION SELECT actor->>'$.device_id' FROM line WHERE actor->>'$.kind'='person'
          ORDER BY 1",
    )?;
    Ok(q.query_map([run_id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
}

pub(crate) struct RunContributor {
    pub id: String,
    /// Whether the agent runs this work or an ancestor, and can require a plan for it.
    pub in_line: bool,
    pub autonomy: Autonomy,
}

fn contributor_query(seeds: &str, select: &str) -> String {
    format!(
        "WITH RECURSIVE line(run, agent, parent, hands) AS (
            SELECT id, agent_id, parent_run_id, hands FROM runs WHERE workspace_id=?1 AND ({seeds})
            UNION SELECT p.run, r.agent_id, r.parent_run_id, r.hands
              FROM line p JOIN runs r ON r.id=p.parent WHERE r.workspace_id=?1
        ), contributors(run, agent, in_line) AS (
            SELECT run, agent, 1 FROM line
            UNION ALL SELECT run, h.value, 0 FROM line, json_each(line.hands) h WHERE h.type='text'
        ) {select}"
    )
}

/// Local contributors retain a ceiling after deletion. Historical hand lists can also contain
/// imported references, so a missing hand alone does not establish that it was local.
pub(crate) fn run_contributors(c: &Connection, ws: &str, run: &str) -> Result<Vec<RunContributor>> {
    let mut q = c.prepare_cached(&contributor_query(
        "id=?2",
        "SELECT c.agent, max(c.in_line), CASE WHEN a.workspace_id=?1 THEN a.profile->>'$.autonomy' END
         FROM contributors c LEFT JOIN agents a ON a.id=c.agent
         WHERE a.workspace_id=?1 OR (a.id IS NULL AND c.in_line=1) OR EXISTS (
             SELECT 1 FROM events e WHERE e.entity_id=c.agent AND e.workspace_id=?1
                 AND e.topic='agents' AND e.kind='deleted'
         ) GROUP BY c.agent",
    ))?;
    let contributors = q.query_map([ws, run], |r| {
        let raw: Option<String> = r.get(2)?;
        Ok(RunContributor {
            id: r.get(0)?,
            in_line: r.get(1)?,
            autonomy: raw
                .and_then(|s| serde_json::from_value(serde_json::Value::String(s)).ok())
                .unwrap_or(Autonomy::Suggest),
        })
    })?;
    Ok(contributors.collect::<rusqlite::Result<_>>()?)
}

/// Work affected by removing a local contributor. With lease IDs, include ended runs that are draining.
pub(crate) fn contributor_work(
    c: &Connection,
    ws: &str,
    agent: &str,
    leased: Option<&BTreeSet<String>>,
) -> Result<Vec<(String, String)>> {
    let mut q = c.prepare_cached(&contributor_query(
        &format!("(?3 IS NULL AND state IN {}) OR id IN (SELECT value FROM json_each(?3))", run::OPEN),
        "SELECT id,title FROM runs WHERE id IN (SELECT run FROM contributors WHERE agent=?2) ORDER BY id",
    ))?;
    let leased = leased.map(serde_json::to_string).transpose()?;
    let rows = q.query_map(params![ws, agent, leased], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// They may do less than before: what they had going ends. A message still in line is looked at
/// again when its turn comes (`queue::deliver_next`).
fn narrowed(tx: &Tx, device: &str, ws: &str) -> Result<()> {
    openai::member::narrow(tx, device, ws)?;
    end_runs(tx, device, Some(ws), false)
}

fn end_runs(tx: &Tx, device: &str, ws: Option<&str>, recheck: bool) -> Result<()> {
    let theirs = run::many(
        tx,
        &format!(
            "(?1 IS NULL OR workspace_id=?1) AND state IN {}
             AND EXISTS(SELECT 1 FROM json_each(runs.people) WHERE value=?2)",
            run::OPEN
        ),
        params![ws, device],
    )?;
    for r in theirs {
        // An earlier one may have taken it along.
        if run::get(tx, &r.id)?.state.is_open() && (!recheck || !run_is_allowed(tx, &r)?) {
            flow::stop(tx, &r.id, ACCESS_CHANGED, false)?;
        }
    }
    Ok(())
}

struct DeviceChanged;
#[async_trait::async_trait]
impl Subscriber for DeviceChanged {
    async fn on_event(&self, k: &Kernel, e: &Event) -> Result<()> {
        if matches!(e.kind.as_str(), "updated" | "revoked") {
            k.db().write(|tx| end_runs(tx, &e.entity_id, None, true))?;
        }
        Ok(())
    }
}

fn conversation_agents(c: &Connection, id: &str, ancestors: bool) -> Result<BTreeSet<String>> {
    let mut q = c.prepare_cached(
        "WITH RECURSIVE line(id) AS (
           SELECT id FROM conversations WHERE id=?1
           UNION SELECT p.value FROM line JOIN conversations c ON c.id=line.id,
             json_each(json_array(c.parent_id, c.channel_id)) p WHERE ?2 AND p.value IS NOT NULL)
         SELECT a.agent_id FROM line JOIN conversation_agents a ON a.conversation_id=line.id
         UNION SELECT p.value FROM line JOIN conversations c ON c.id=line.id, json_each(c.agent_access_history) p
         UNION SELECT m.agent_id FROM line JOIN messages m ON m.conversation_id=line.id WHERE m.agent_id IS NOT NULL
         UNION SELECT r.agent_id FROM line JOIN runs r ON r.conversation_id=line.id",
    )?;
    Ok(q.query_map(params![id, ancestors], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn conversation(c: &Connection, id: &str) -> Result<Option<Tie>> {
    // Who has a seat, in a discussion through its channel; who ever wrote here, also after leaving;
    // and the same for the chat it was taken from or sits beside.
    let agents = conversation_agents(c, id, true)?;
    let there = c.prepare_cached("SELECT 1 FROM conversations WHERE id=?")?.exists([id])?;
    // A chat with nobody in it cannot say whose it was.
    Ok(Some(if there && !agents.is_empty() { Tie::Agents(agents) } else { Tie::Gone }))
}

/// Preserve the audience for a deletion event before its transcript and seats are removed.
pub(crate) fn deletion_agents(c: &Connection, chat: &str) -> Result<BTreeSet<String>> {
    Ok(match conversation(c, chat)? {
        Some(Tie::Agents(agents)) => agents,
        _ => BTreeSet::new(),
    })
}

/// Both records must require the same agent grants, including their past participants.
pub(crate) fn same_chat_readers(c: &Connection, ws: &str, a: &str, b: &str) -> Result<bool> {
    let a = chat_readers(c, ws, a)?;
    Ok(a.is_some() && a == chat_readers(c, ws, b)?)
}

pub(crate) fn chat_readers(c: &Connection, ws: &str, id: &str) -> Result<Option<BTreeSet<String>>> {
    let Some(Tie::Agents(agents)) = conversation(c, id)? else {
        return Ok(None);
    };
    let mut visible =
        c.prepare_cached("SELECT 1 FROM agents WHERE workspace_id=? AND id=? AND NOT hidden")?;
    for id in &agents {
        if !visible.exists(params![ws, id])? {
            return Ok(None);
        }
    }
    Ok(Some(agents))
}

pub(crate) fn private_side_has_agent(c: &Connection, ws: &str, id: &str, agent: &str) -> Result<bool> {
    // Only the branch's own participants determine who may reply. Its parent
    // still contributes to chat_readers and to the caller's chat grant.
    let own = conversation_agents(c, id, false)?;
    Ok(own.len() == 1 && own.contains(agent) && chat_readers(c, ws, id)?.is_some())
}
fn both(a: Option<Tie>, b: Option<Tie>) -> Option<Tie> {
    match (a, b) {
        (Some(Tie::Gone), _) | (_, Some(Tie::Gone)) => Some(Tie::Gone),
        (Some(Tie::Agents(mut a)), Some(Tie::Agents(b))) => {
            a.extend(b);
            Some(Tie::Agents(a))
        }
        (Some(Tie::Agents(a)), _) | (_, Some(Tie::Agents(a))) => Some(Tie::Agents(a)),
        (a, b) => a.or(b),
    }
}
fn work(c: &Connection, id: &str) -> Result<Option<Tie>> {
    let row: Option<(String, String)> = c
        .prepare_cached("SELECT agent_id, conversation_id FROM runs WHERE id=?")?
        .query_row([id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let Some((agent, chat)) = row else { return Ok(Some(Tie::Gone)) };
    Ok(both(Some(Tie::Agents([agent].into())), conversation(c, &chat)?))
}
fn task(c: &Connection, id: &str) -> Result<Option<Tie>> {
    type Row = (Option<String>, Option<String>, Option<String>, Option<String>, Option<String>, String);
    let row: Option<Row> = c
        .prepare_cached(
            "SELECT agent_id, conversation_id, run_id, parent_run_id,
               CASE WHEN about->>'$.type'='conversation' THEN about->>'$.id' END, agent_access_history FROM tasks WHERE id=?",
        )?
        .query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))
        .optional()?;
    let Some((agent, chat, run, parent, about, history)) = row else { return Ok(Some(Tie::Gone)) };
    let mut agents: BTreeSet<String> = serde_json::from_str(&history)?;
    agents.extend(agent);
    let mut tie = if agents.is_empty() { Tie::Apart } else { Tie::Agents(agents) };
    for part in [
        chat.map(|x| conversation(c, &x)),
        about.map(|x| conversation(c, &x)),
        run.map(|x| work(c, &x)),
        parent.map(|x| work(c, &x)),
    ] {
        tie = both(Some(tie), part.transpose()?.flatten()).unwrap_or(Tie::Gone);
    }
    Ok(Some(tie))
}
/// Whose a record of this module is. Without an answer it is another module's id.
fn tie(c: &Connection, id: &str) -> Result<Option<Tie>> {
    let one = |sql: &str| -> Result<Option<Option<String>>> {
        Ok(c.prepare_cached(sql)?.query_row([id], |r| r.get(0)).optional()?)
    };
    let of_run = |sql: &str| match one(sql)? {
        Some(Some(run)) => work(c, &run),
        _ => Ok(Some(Tie::Gone)),
    };
    match id.split('_').next().unwrap_or_default() {
        "cnv" => conversation(c, id),
        "cmem" => match one("SELECT conversation_id FROM channel_memories WHERE id=?")? {
            Some(Some(chat)) => conversation(c, &chat),
            _ => Ok(Some(Tie::Gone)),
        },
        // The shared inbox has messages of its own, under the same name.
        "msg" => match one("SELECT conversation_id FROM messages WHERE id=?1
             UNION ALL SELECT conversation_id FROM queued_messages WHERE id=?1 LIMIT 1")?
        {
            Some(Some(chat)) => conversation(c, &chat),
            _ => Ok(None),
        },
        "run" => work(c, id),
        "tsk" => task(c, id),
        "call" => of_run("SELECT run_id FROM run_calls WHERE id=?"),
        "wait" => of_run("SELECT run_id FROM run_waits WHERE id=?"),
        "rwk" => of_run("SELECT run_id FROM routine_wakes WHERE id=?"),
        "mem" => Ok(Some(match one("SELECT agent_id FROM memories WHERE id=?")? {
            Some(Some(agent)) => Tie::Agents([agent].into()),
            Some(None) => Tie::Apart,
            None => Tie::Gone,
        })),
        _ => Ok(None),
    }
}

pub(crate) fn register(s: &mut Setup) {
    s.ties(tie);
    s.subscribe("agents.device_access", &["devices"], DeviceChanged);
    s.provide(Arc::new(chausar_kernel::kernel::ComputerAgentName(|db, ws, id| {
        Ok(db
            .query_row("SELECT name FROM agents WHERE workspace_id=? AND id=?", [ws, id], |row| row.get(0))
            .optional()?)
    })));
    s.provide(Arc::new(AgentInWorkspace(|c, ws, id| {
        Ok(c.prepare_cached("SELECT 1 FROM agents WHERE workspace_id=? AND id=?")?.exists([ws, id])?)
    })));
    s.provide(Arc::new(AgentsNarrowed(narrowed)));
    s.provide(Arc::new(chausar_kernel::policy::AgentEmailAccess(email_access)));
    s.provide(Arc::new(chausar_kernel::policy::ReplyLibraryAccess(agent::management::reply_library)));
    s.provide(Arc::new(chausar_kernel::kernel::BusinessNoteOrigin(agent::management::business_note)));
}

fn email_access(tx: &Tx, ws: &str, id: &str, run_id: Option<&str>) -> Result<bool> {
    let tool = "inbox.send";
    let agent = match agent::in_workspace(tx, ws, id) {
        Ok(a) => a,
        Err(e) if e.code == chausar_kernel::Code::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    if agent.hidden
        || agent.state != agent::AgentState::Active
        || (!agent.profile.tools.is_empty() && !crate::only::within(Some(&agent.profile.tools), tool))
    {
        return Ok(false);
    }
    let Some(run_id) = run_id else { return Ok(true) };
    let run = match run::in_workspace(tx, ws, run_id) {
        Ok(r) => r,
        Err(e) if e.code == chausar_kernel::Code::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    Ok(run.agent_id == id
        && run.state != run::RunState::Stopped
        && crate::only::within(run.tools.as_deref(), tool)
        && crate::hand::of_run(tx, id, run_id)?.iter().all(|agent| agent == id)
        && !limited(tx, ws, &of_run(tx, run_id)?)?
        && run_is_allowed(tx, &run)?
        && crate::queue::owner_origin::inputs_are_current(tx, &run)?)
}

impl Hand {
    /// The same hand with no more tools than work for someone with chosen agents has.
    pub(crate) fn for_chosen(self) -> Hand {
        let only: Vec<String> = TOOLS.iter().map(|t| t.to_string()).collect();
        Hand {
            tools: crate::only::narrow(self.tools, Some(&only)),
            computer_blocked: true,
            mcp_blocked: true,
            ..self
        }
    }
    /// This hand as it counts in `ws` now.
    pub(crate) fn here(self, tx: &Tx, ws: &str) -> Result<Hand> {
        Ok(if limited(tx, ws, &self.people())? { self.for_chosen() } else { self })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chausar_kernel::{Actor, Clock, Role, testkit};
    use serde_json::json;

    #[test]
    fn narrowing_twice_is_narrowing_once() {
        // Otherwise a person could not join work of their own.
        let once = Hand::owner().for_chosen();
        assert_eq!(once.clone().for_chosen(), once);
    }
    #[test]
    fn work_for_someone_limited_can_only_delegate_via_a_task() {
        let hand = Hand::owner().for_chosen();
        for t in [
            "tasks.create",
            "tasks.update",
            "tasks.list",
            "agents.message",
            "agents.list",
            "agents.ask",
            "messages.search",
            "memory.search",
            "files.read",
            "runs.get",
            "workflows.run",
            "activity.list",
            "mcp.any",
        ] {
            assert!(!crate::only::within(hand.tools.as_deref(), t), "{t}");
        }
        assert!(crate::only::within(hand.tools.as_deref(), "tasks.delegate"));
        assert!(crate::only::within(hand.tools.as_deref(), "runs.report"));
        assert!(!crate::only::within(hand.tools.as_deref(), "objects.query"));
    }

    #[tokio::test]
    async fn unrestricted_member_loses_run_write_access_when_downgraded_to_viewer() {
        let k = testkit::open(
            testkit::temp_home(),
            Clock::manual(testkit::START),
            vec![Box::new(crate::Agents), Box::new(chausar_server::ServerModule::default())],
        );
        let device = "dev_fixture";
        let owner = testkit::owner(&k);
        let ws = owner.workspace().unwrap();
        let agent = owner.call("agents.create", json!({"name":"Sample agent"})).await.unwrap();
        let chat = owner.call("conversations.create", json!({"agent_ids":[agent["id"]]})).await.unwrap();
        let starter = Actor::Person { device_id: device.into(), role: Role::Member };
        let saved = k
            .db()
            .write(|tx| {
                tx.execute(
                    "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces)
                 VALUES(?1,'Fixture','member','synthetic',0,?2)",
                    params![device, json!([ws]).to_string()],
                )?;
                let id = flow::start(
                    tx,
                    ws,
                    flow::NewRun::new(
                        chat["id"].as_str().unwrap(),
                        agent["id"].as_str().unwrap(),
                        run::RunKind::Chat,
                        "Sample work",
                        &starter,
                    ),
                )?;
                let saved = run::get(tx, &id)?;
                assert_eq!(of_run(tx, &id)?, vec![device.to_string()]);
                assert!(tx.agent_scope(device, ws)?.is_none());
                assert!(run_is_allowed(tx, &saved)?);
                Ok(saved)
            })
            .unwrap();
        k.db()
            .write(|tx| {
                tx.execute("UPDATE devices SET role='viewer' WHERE id=?", [device])?;
                Ok(())
            })
            .unwrap();
        k.db()
            .write(|tx| {
                assert!(tx.agent_scope(device, ws)?.is_none());
                assert!(!run_is_allowed(tx, &saved)?);
                Ok(())
            })
            .unwrap();
    }
}
