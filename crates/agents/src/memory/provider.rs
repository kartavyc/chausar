//! One owner-authored search per agent. Nothing about the chat is used to
//! construct it. The provider's answer lives only in this turn's input.
use crate::agent::{self, AgentState};
use crate::conversation::{self, ConversationState};
use crate::run::{self, Run, RunKind};
use crate::toolbox::profile_allows;
use chausar_kernel::kernel::SharedWorkspace;
use chausar_kernel::policy::{self, Question, Rule};
use chausar_kernel::tool_choice::{MemoryProviderSearch, MemoryProviderSource, MemoryProviders};
use chausar_kernel::{
    Actor, Autonomy, Code, Ctx, Effect, Error, Facts, NewEvent, Op, Result, Setup, Tx, base, new_id,
};
use chausar_providers::runtime::{Input, PromptGuard};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MemoryProviderFor {
    agent_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct MemoryProviderChange {
    agent_id: String,
    revision: String,
    search: Option<MemoryProviderSearch>,
    #[serde(default)]
    outside_only: bool,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct MemoryProviderSetting {
    revision: String,
    search: Option<MemoryProviderSearch>,
    #[serde(default)]
    outside_only: bool,
}

#[derive(Serialize, JsonSchema)]
struct MemoryProviderReview {
    setting: MemoryProviderSetting,
    sources: Vec<MemoryProviderSource>,
    shared: bool,
    recall_off: bool,
}

fn changed() -> Error {
    Error::conflict("The memory search or its access changed. Review it again.")
}

fn key(ws: &str, id: &str) -> String {
    format!("experiments.memory.provider.{ws}.{id}")
}

fn saved(db: &Connection, ws: &str, id: &str) -> Result<MemoryProviderSetting> {
    Ok(base::setting(db, &key(ws, id))?.map(serde_json::from_value).transpose()?.unwrap_or_else(|| {
        MemoryProviderSetting { revision: "off".into(), search: None, outside_only: false }
    }))
}

pub(crate) fn remove(tx: &Tx, ws: &str, id: &str) -> Result<()> {
    tx.execute("DELETE FROM settings WHERE key=?", [key(ws, id)])?;
    Ok(())
}

fn owner(c: &Ctx) -> Result<&str> {
    if !super::ops::direct_owner(c) {
        return Err(Error::new(Code::Denied, "Only the owner on this computer can set up memory searches."));
    }
    c.workspace()
}

fn shared(c: &Ctx, db: &Connection) -> Result<bool> {
    let ws = c.workspace()?;
    c.k.ext::<SharedWorkspace>().map_or(Ok(true), |check| (check.0)(db, ws, c.k.now()))
}

fn sources(c: &Ctx, db: &Connection, id: &str) -> Result<Vec<MemoryProviderSource>> {
    let ws = c.workspace()?;
    let a = agent::in_workspace(db, ws, id)?;
    let Some(providers) = c.k.ext::<MemoryProviders>() else { return Ok(vec![]) };
    if a.state != AgentState::Active || a.hidden || !profile_allows(&a.profile.tools, "memory.search") {
        return Ok(vec![]);
    }
    let mut choices = Vec::new();
    for source in providers.0.sources(db, ws)? {
        if profile_allows(&a.profile.tools, &source.tool) && permitted(c, db, id, &source)? {
            choices.push(source);
        }
    }
    Ok(choices)
}

fn review(c: &Ctx, db: &Connection, id: &str) -> Result<MemoryProviderReview> {
    let ws = owner(c)?;
    let sources = sources(c, db, id)?;
    Ok(MemoryProviderReview {
        setting: saved(db, ws, id)?,
        sources,
        shared: shared(c, db)?,
        recall_off: super::budget::lengths(db, ws)?.recall_chars == 0,
    })
}

fn valid(search: &MemoryProviderSearch) -> bool {
    let scope = &search.scope_id;
    let query = &search.query;
    !scope.is_empty()
        && scope.chars().count() <= 128
        && scope.chars().all(|c| c.is_alphanumeric() || "._-:@".contains(c))
        && scope.chars().any(char::is_alphanumeric)
        && !query.is_empty()
        && query.trim() == query
        && query.chars().count() <= 500
        && !query.chars().any(char::is_control)
        && !super::secret(query)
        && [scope, query].iter().all(|v| crate::redact::safe_to_share(v))
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("memory.provider", "Review an agent’s memory search").ui_only().owner_only(),
        |c: Ctx, i: MemoryProviderFor| async move {
            owner(&c)?;
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                review(&c, &snapshot, &i.agent_id)
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "memory.set_provider", "Set an agent’s memory search").ui_only().owner_only(),
        |c: Ctx, i: MemoryProviderChange| async move {
            let ws = owner(&c)?;
            c.write(|tx| {
                agent::in_workspace(tx, ws, &i.agent_id)?;
                if saved(tx, ws, &i.agent_id)?.revision != i.revision {
                    return Err(changed());
                }
                if let Some(search) = &i.search {
                    if !valid(search) {
                        return Err(Error::invalid(
                            "Check the search words and bank or user ID. Leave out secrets.",
                        ));
                    }
                    if shared(&c, tx)?
                        || super::budget::lengths(tx, ws)?.recall_chars == 0
                        || !sources(&c, tx, &i.agent_id)?.iter().any(|s| s.revision == search.source)
                    {
                        return Err(changed());
                    }
                }
                let next = MemoryProviderSetting {
                    revision: new_id("rev"),
                    outside_only: i.outside_only && i.search.is_some(),
                    search: i.search,
                };
                tx.execute(
                    "INSERT INTO settings(key,value,updated_at) VALUES(?,?,?)
                     ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_at=excluded.updated_at",
                    params![key(ws, &i.agent_id), serde_json::to_string(&next)?, tx.now],
                )?;
                tx.emit(NewEvent::new(ws, "memories", "provider", &i.agent_id, json!({})))?;
                Ok(next)
            })
        },
    );
}

// A fetch consumes no allowance. An ask or denial skips optional recall.
// The MCP transport repeats its own policy check at the actual handoff.
fn permitted(c: &Ctx, db: &Connection, id: &str, source: &MemoryProviderSource) -> Result<bool> {
    let facts = Facts {
        connector: Some("mcp".into()),
        object_id: Some(source.access_id.clone()),
        ..Default::default()
    };
    Ok(allows_recall(c, db, id)? && allowed(c, db, id, &source.tool, source.effect, facts)?)
}

pub(crate) fn allows_recall(c: &Ctx, db: &Connection, id: &str) -> Result<bool> {
    allowed(c, db, id, "memory.search", Effect::Read, Facts::default())
}

fn allowed(c: &Ctx, db: &Connection, id: &str, tool: &str, effect: Effect, facts: Facts) -> Result<bool> {
    let ws = c.workspace()?;
    let authors = if c.actor == Actor::Owner { vec![id.to_owned()] } else { c.hands(db)? };
    let timezone: String = db.query_row("SELECT timezone FROM workspaces WHERE id=?", [ws], |r| r.get(0))?;
    let q = Question {
        workspace_id: ws,
        agent_id: Some(id),
        workflow_id: None,
        authors: &authors,
        tool,
        usual: effect,
        effect,
        facts: &facts,
        autonomy: Autonomy::Suggest,
        timezone: &timezone,
    };
    Ok(policy::recheck(db, c.k.now(), &q)?.rule == Rule::Allow)
}

/// Only ordinary direct messages from the host owner. In particular a tool
/// choice, client request, delegated job or a teammate's steering cannot opt in.
fn check(c: &Ctx, db: &Connection, grant: &MemoryProviderSetting, limit: usize) -> Result<()> {
    let Actor::Agent { agent_id, run_id } = &c.actor else { return Err(changed()) };
    let ws = c.workspace()?;
    let search = grant.search.as_ref().ok_or_else(changed)?;
    if c.cancel.is_cancelled()
        || !valid(search)
        || saved(db, ws, agent_id)? != *grant
        || chausar_kernel::hold::is_held(db, ws)?
        || shared(c, db)?
        || !run::holds(db, run_id, 1)?
        || (super::budget::lengths(db, ws)?.recall_chars as usize) < limit
    {
        return Err(changed());
    }
    let run = run::in_workspace(db, ws, run_id)?;
    let chat = conversation::in_workspace(db, ws, &run.conversation_id)?;
    if run.agent_id != *agent_id
        || run.kind != RunKind::Chat
        || run.actor != Actor::Owner
        || run.parent_run_id.is_some()
        || run.task_id.is_some()
        || run.root_run_id != run.id
        || run.tools.is_some()
        || run.desktop_question.is_some()
        || !super::allows_private(db, &run)?
        || !crate::access::of_run(db, run_id)?.is_empty()
        || chat.state != ConversationState::Open
        || !conversation::direct_context(db, &chat)?
        || chat.parent_id.is_some()
        || chat.agent_ids.as_slice() != std::slice::from_ref(agent_id)
        || !db
            .prepare_cached(
                "SELECT count(*) FROM run_inputs i LEFT JOIN messages m ON i.ref=m.id
             LEFT JOIN channel_owner_origins o ON o.message_id=m.id WHERE i.run_id=?1
             HAVING count(*)>0 AND count(*)=sum(CASE WHEN i.kind='message' AND m.conversation_id=?2
                AND m.workspace_id=?3 AND m.sender='owner' AND m.state='complete' AND o.devices='[]'
                THEN 1 ELSE 0 END)",
            )?
            .exists(params![run_id, chat.id, ws])?
    {
        return Err(changed());
    }
    if !sources(c, db, agent_id)?.iter().any(|s| s.revision == search.source) {
        return Err(changed());
    }
    Ok(())
}

/// The choice governs automatic note injection, including continuation turns.
/// A paused provider must not silently switch the owner back to local recall.
pub(crate) fn outside_only(db: &Connection, run: &Run) -> Result<bool> {
    if run.kind != RunKind::Chat
        || run.actor != Actor::Owner
        || run.tools.is_some()
        || run.parent_run_id.is_some()
        || run.task_id.is_some()
        || run.desktop_question.is_some()
        || !saved(db, &run.workspace_id, &run.agent_id)?.outside_only
    {
        return Ok(false);
    }
    let chat = conversation::in_workspace(db, &run.workspace_id, &run.conversation_id)?;
    Ok(chat.parent_id.is_none() && conversation::direct_context(db, &chat)?)
}

pub(crate) fn prepare(c: &Ctx, db: &Connection, run: &Run) -> Option<MemoryProviderSetting> {
    if run.turn != 0
        || run.kind != RunKind::Chat
        || run.actor != Actor::Owner
        || run.tools.is_some()
        || run.parent_run_id.is_some()
        || run.task_id.is_some()
        || run.desktop_question.is_some()
    {
        return None;
    }
    let grant = saved(db, &run.workspace_id, &run.agent_id).ok()?;
    let search = grant.search.as_ref()?;
    let chat = conversation::in_workspace(db, &run.workspace_id, &run.conversation_id).ok()?;
    if chat.parent_id.is_some()
        || !conversation::direct_context(db, &chat).ok()?
        || super::budget::lengths(db, &run.workspace_id).ok()?.recall_chars == 0
        || shared(c, db).ok()?
        || !sources(c, db, &run.agent_id).ok()?.iter().any(|s| s.revision == search.source)
    {
        return None;
    }
    Some(grant)
}

pub(crate) async fn recall(
    c: &Ctx,
    grant: MemoryProviderSetting,
    used: usize,
    guard: &mut Option<PromptGuard>,
) -> Option<Input> {
    let limit = c.read(|db| super::budget::lengths(db, c.workspace()?)).ok()?.recall_chars as usize;
    let room = limit.saturating_sub(used);
    if room == 0 {
        return None;
    }
    let providers = c.k.ext::<MemoryProviders>()?;
    let origin = c.clone();
    let expected = grant.clone();
    let checked = c.clone().with_write_check(move |db| {
        if db.is_autocommit() {
            let snapshot = db.unchecked_transaction()?;
            check(&origin, &snapshot, &expected, limit)
        } else {
            check(&origin, db, &expected, limit)
        }
    });
    checked.before_acting().ok()?;
    let search = grant.search.as_ref()?;
    let output = tokio::time::timeout(Duration::from_secs(6), providers.0.search(&checked, search))
        .await
        .ok()?
        .ok()?;
    checked.before_acting().ok()?;
    let text = excerpts(&output, room.min(1500), &search.scope_id)?;
    // Uploads can call the guard for each chunk. Re-read the grant only
    // after a commit, or when the clock changes for expiring permissions.
    let observer = Mutex::new((c.k.db().observe_commits().ok()?, None));
    let prior = guard.take();
    *guard = Some(Arc::new(move || {
        if let Some(prior) = &prior {
            prior()?;
        }
        if checked.cancel.is_cancelled() {
            return Err(changed());
        }
        let mut seen = observer.lock().unwrap_or_else(|e| e.into_inner());
        let now = (seen.0.version()?, checked.k.now());
        if seen.1 != Some(now) {
            checked.before_acting()?;
            seen.1 = Some(now);
        }
        Ok(())
    }));
    Some(Input::Text { text })
}

fn excerpts(output: &Value, room: usize, scope: &str) -> Option<String> {
    if output["untrusted"] != true {
        return None;
    }
    let raw = if output["structured"].is_null() { &output["text"] } else { &output["structured"] };
    let parsed;
    let raw = if let Some(text) = raw.as_str() {
        let text = text.trim();
        if text.starts_with(['{', '[']) {
            parsed = serde_json::from_str::<Value>(text).ok()?;
            &parsed
        } else {
            raw
        }
    } else {
        raw
    };
    let matches =
        |row: &Value| ["bank_id", "user_id"].iter().all(|key| row.get(*key).is_none_or(|id| id == scope));
    if !matches(raw) {
        return None;
    }
    let rows = raw.get("results").or_else(|| raw.get("memories")).unwrap_or(raw);
    let list = rows.as_array().map_or_else(|| std::slice::from_ref(rows), Vec::as_slice);
    let mut notes = Vec::new();
    for row in list.iter().take(10) {
        let Some(text) = row.as_str().or_else(|| row["memory"].as_str()).or_else(|| row["text"].as_str())
        else {
            continue;
        };
        let text = text.trim();
        if !matches(row)
            || text.is_empty()
            || text.chars().count() > 1000
            || notes.contains(&text)
            || super::secret(text)
            || !crate::redact::safe_to_share(text)
        {
            continue;
        }
        notes.push(text);
        if crate::mark::untrusted("outside memory", &notes.join("\n")).chars().count() > room {
            notes.pop();
        }
        if notes.len() == 3 {
            break;
        }
    }
    (!notes.is_empty()).then(|| crate::mark::untrusted("outside memory", &notes.join("\n")))
}
