//! Facts reviewed for one room and one audience. A new reader or agent
//! needs a fresh owner review before seeing an older fact, even via AI.
use super::{Conversation, ConversationState, clear_channel, in_workspace};
use crate::queue::openai::member;
use crate::run::{Run, RunKind};
use chausar_kernel::people::{agents::AgentLevel, nothing_here};
use chausar_kernel::{
    Actor, ById, Ctx, Effect, Error, Ms, NewEvent, Op, Result, Role, Setup, Tx, base, new_id,
};
use chausar_providers::runtime::PromptGuard;
use chausar_server::devices::{team_access, workspace_reader};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::sync::{Arc, Mutex};

mod messaging;
mod sources;
use sources::{ChannelMemoryReference, ChannelMemorySource};

const LIMIT: usize = 32;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ChannelMemoryQuery {
    id: String,
    #[serde(default)]
    include_sources: bool,
}

#[derive(Serialize, JsonSchema)]
struct ChannelMemory {
    id: String,
    text: String,
    active: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<ChannelMemorySource>,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_unavailable: Option<bool>,
}

#[derive(Serialize, JsonSchema)]
struct ChannelMemories {
    entries: Vec<ChannelMemory>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sources: Option<Vec<ChannelMemorySource>>,
    revision: String,
    #[serde(skip)]
    #[schemars(skip)]
    audience: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SaveChannelMemory {
    id: String,
    revision: String,
    memory_id: Option<String>,
    source: Option<ChannelMemoryReference>,
    text: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ForgetChannelMemory {
    id: String,
    revision: String,
    memory_id: String,
}

fn changed() -> Error {
    Error::conflict("The chat or its memories changed. Review them and try again.")
}

fn digest(value: impl Serialize) -> Result<String> {
    Ok(hex::encode(Sha256::digest(serde_json::to_vec(&value)?)))
}

fn audience(db: &Connection, chat: &Conversation, now: Ms) -> Result<String> {
    let ws = &chat.workspace_id;
    if !clear_channel::eligible(chat)
        || chat.state != ConversationState::Open
        || chat.agent_ids.is_empty()
        || crate::queue::openai::private_chat(db, &chat.id)?
        || base::workspace(db, ws)?.state != base::WorkspaceState::Active
    {
        return Err(nothing_here());
    }
    // The agents module can also run without a pairing service.
    let mut access = None;
    let mut readers = Vec::<String>::new();
    if db.prepare_cached("SELECT 1 FROM sqlite_schema WHERE type='table' AND name='devices'")?.exists([])? {
        let team = team_access(db, ws, &Actor::Owner, now)?;
        access = Some(team.revision);
        readers.extend(team.readers.into_iter().map(|p| p.device_id));
    }
    // Removing and then restoring the same grants must not revive old access.
    let epoch: i64 = db.query_row(
        "SELECT coalesce(max(seq),0) FROM events WHERE
         (topic='devices' AND kind='updated' AND entity_id IN (SELECT value FROM json_each(?)))
         OR (topic='conversations' AND entity_id=? AND kind='updated' AND data->>'$.audience_changed'=1)",
        params![serde_json::to_string(&readers)?, chat.id],
        |r| r.get(0),
    )?;
    digest((ws, &chat.id, &chat.agent_ids, access, epoch))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Channel,
    Member,
}

fn current(c: &Ctx, db: &Connection, id: &str, now: Ms, scope: Scope) -> Result<ChannelMemories> {
    match &c.actor {
        Actor::Owner if c.is_host_owner() || c.authenticated_device().is_some() => {}
        Actor::Person { device_id, .. } if c.authenticated_device().is_none_or(|id| id == device_id) => {}
        _ => return Err(nothing_here()),
    }
    if c.approval().is_some() || c.model_request().is_some() {
        return Err(nothing_here());
    }
    let ws = c.workspace()?;
    let grant = workspace_reader(c, db, ws)?;
    c.k.check_agent_access(db, &c.actor, ws, id, AgentLevel::View)?;
    let chat = in_workspace(db, ws, id)?;
    let audience = match scope {
        Scope::Channel => audience(db, &chat, now)?,
        Scope::Member => member::audience(c, db, &chat)?,
    };
    let (entries, versions) = entries(c, db, ws, id, &audience, c.actor == Actor::Owner)?;
    // A stale editor must not recreate a forgotten entry, even after the
    // collection has returned to the same (possibly empty) state.
    let last_change: i64 = db.query_row(
        "SELECT coalesce(max(seq),0) FROM events WHERE entity_id=? AND topic='conversations'
         AND (kind IN ('cleared','state') OR data->>'$.memory_changed'=1)",
        [id],
        |r| r.get(0),
    )?;
    let revision = digest((
        id,
        &audience,
        chat.title,
        &c.actor,
        c.authenticated_device(),
        grant,
        versions,
        last_change,
    ))?;
    Ok(ChannelMemories { entries, revision, audience, sources: None })
}

fn entries(
    c: &Ctx,
    db: &Connection,
    ws: &str,
    id: &str,
    audience: &str,
    owner: bool,
) -> Result<(Vec<ChannelMemory>, Vec<String>)> {
    let mut q = db.prepare_cached(
        "SELECT id,text,audience=?1,revision,source_id,source_updated_at FROM channel_memories
         WHERE workspace_id=?2 AND conversation_id=?3 AND (?4 OR audience=?1)
         ORDER BY updated_at DESC,revision DESC,id LIMIT 32",
    )?;
    let mut rows = q.query(params![audience, ws, id, owner])?;
    let mut entries = Vec::new();
    let mut versions = Vec::<String>::new();
    while let Some(row) = rows.next()? {
        let source_id: Option<String> = row.get(4)?;
        let updated_at: Option<Ms> = row.get(5)?;
        let linked = source_id.is_some() || updated_at.is_some();
        let source = match (source_id, updated_at) {
            (Some(message_id), Some(updated_at)) => {
                sources::resolve(c, db, ws, id, ChannelMemoryReference { message_id, updated_at })?
            }
            _ => None,
        };
        let unavailable = linked && source.is_none();
        if unavailable && !owner {
            continue;
        }
        entries.push(ChannelMemory {
            id: row.get(0)?,
            text: if unavailable { String::new() } else { row.get(1)? },
            active: !unavailable && row.get(2)?,
            source,
            source_unavailable: unavailable.then_some(true),
        });
        let version: String = row.get(3)?;
        versions.push(if unavailable { format!("hidden:{version}") } else { version });
    }
    Ok((entries, versions))
}

fn check_note(db: &Connection, ws: &str, text: &str, previous: Option<&str>) -> Result<()> {
    if text.is_empty()
        || text.encode_utf16().count() > 500
        || text.chars().any(|ch| ch.is_control() && !matches!(ch, '\t' | '\n' | '\r'))
    {
        return Err(Error::invalid("Write a memory of up to 500 characters."));
    }
    if crate::memory::secret(text) || !crate::redact::safe_to_share(text) {
        return Err(Error::invalid("Passwords, codes and keys are not kept in memory."));
    }
    crate::memory::check_chat_text(db, ws, text, previous)
}

fn change(
    c: Ctx,
    id: String,
    revision: String,
    target: Option<String>,
    text: Option<String>,
    source: Option<ChannelMemoryReference>,
    scope: Scope,
) -> Result<ChannelMemories> {
    if scope == Scope::Channel && c.actor != Actor::Owner {
        return Err(nothing_here());
    }
    let ws = c.workspace()?;
    c.write(|tx| {
        let before = current(&c, tx, &id, tx.now, scope)?;
        if revision != before.revision || target.as_ref().is_some_and(|id| !before.entries.iter().any(|e| &e.id == id)) {
            return Err(changed());
        }
        if !crate::session::open_turns(tx, &id, None)?.is_empty() {
            return Err(Error::conflict("Wait for the current reply to finish before changing memories."));
        }
        if let Some(memory) = &target
            && tx.execute(
                "DELETE FROM channel_memories WHERE workspace_id=? AND conversation_id=? AND id=?",
                params![ws, id, memory],
            )? != 1
        {
            return Err(changed());
        }
        if let Some(text) = text {
            let text = text.trim();
            if target.is_none() && before.entries.len() >= LIMIT {
                return Err(Error::conflict("This chat has 32 memories. Forget one before adding another."));
            }
            let previous = before.entries.iter().find(|e| Some(&e.id) == target.as_ref());
            // Editing a linked note can never silently turn it into an independent copy.
            if previous.is_some_and(|e| {
                e.source_unavailable.is_some() || e.source.as_ref().map(|s| &s.reference) != source.as_ref()
            })
                || (scope == Scope::Member && source.is_some())
            {
                return Err(changed());
            }
            let origin = match source {
                Some(reference) => Some(sources::resolve(&c, tx, ws, &id, reference)?.ok_or_else(changed)?),
                None => None,
            };
            check_note(tx, ws, text, previous.map(|e| e.text.as_str()))?;
            let memory = target.unwrap_or_else(|| new_id("cmem"));
            tx.execute(
                "INSERT INTO channel_memories(id,workspace_id,conversation_id,text,audience,revision,updated_at,source_id,source_updated_at)
                 VALUES(?,?,?,?,?,?,?,?,?)",
                params![memory, ws, id, text, before.audience, new_id("rev"), tx.now,
                    origin.as_ref().map(|s| &s.reference.message_id),origin.as_ref().map(|s| s.reference.updated_at)],
            )?;
        }
        crate::session::drop_all(tx, &id, None, None)?;
        notify(tx, ws, &id)?;
        current(&c, tx, &id, tx.now, scope)
    })
}

pub(crate) fn notify(tx: &Tx, ws: &str, id: &str) -> Result<()> {
    tx.emit(NewEvent::new(ws, "conversations", "updated", id, json!({"memory_changed":true})))?;
    Ok(())
}

/// Only a human's chat turn, never a workflow, side chat, delegated job or agent lookup.
pub(crate) fn recall(ctx: &Ctx, db: &Tx, run: &Run, route: Option<&str>) -> Result<Vec<String>> {
    if let Some(route) = route {
        let audience = member::for_turn(ctx, db, run, route)?;
        let agent = crate::agent::in_workspace(db, &run.workspace_id, &run.agent_id)?;
        if !crate::toolbox::profile_allows(&agent.profile.tools, "memory.search") {
            return Ok(vec![]);
        }
        let mut notes = recent(db, run, &audience)?
            .into_iter()
            .map(|text| crate::mark::untrusted("private memory for this member only", &text))
            .collect::<Vec<_>>();
        let mut left = crate::memory::chat_recall_chars(db, &run.workspace_id)?;
        notes.retain(|text| {
            let size = text.chars().count() + 2;
            if size > left {
                return false;
            }
            left -= size;
            true
        });
        return Ok(notes);
    }
    if run.kind == RunKind::Ask {
        return messaging::recall(ctx, db, run);
    }
    if run.kind != RunKind::Chat
        || run.parent_run_id.is_some()
        || !matches!(run.actor, Actor::Owner | Actor::Person { role: Role::Member, .. })
        || run.root_run_id != run.id
        || !db
            .prepare_cached("SELECT 1 FROM channel_memories WHERE conversation_id=? AND workspace_id=?")?
            .exists([&run.conversation_id, &run.workspace_id])?
        || !db
            .prepare_cached("SELECT 1 FROM run_inputs WHERE run_id=? AND kind='message' AND ref IS NOT NULL")?
            .exists([&run.id])?
        || !crate::queue::owner_origin::inputs_are_current(db, run)?
    {
        return Ok(Vec::new());
    }
    let chat = in_workspace(db, &run.workspace_id, &run.conversation_id)?;
    if !clear_channel::eligible(&chat) || chat.state != ConversationState::Open {
        return Ok(Vec::new());
    }
    if !crate::only::within(run.tools.as_deref(), "memory.search")
        || !crate::memory::provider::allows_recall(ctx, db, &run.agent_id)?
    {
        return Ok(vec![]);
    }
    let mut left = crate::memory::chat_recall_chars(db, &run.workspace_id)?;
    if left == 0 {
        return Ok(vec![]);
    }
    let access = audience(db, &chat, db.now)?;
    let (notes, _) = entries(ctx, db, &run.workspace_id, &chat.id, &access, false)?;
    let mut notes: Vec<_> = notes.into_iter().map(|e| e.text).collect();
    sources::rank(db, run, &mut notes)?;
    notes.truncate(8);
    notes.retain(|text| {
        let size = crate::mark::untrusted("shared memory for this chat only", text).chars().count() + 2;
        if size > left {
            return false;
        }
        left -= size;
        true
    });
    Ok(notes)
}

fn recent(db: &Connection, run: &Run, audience: &str) -> Result<Vec<String>> {
    let mut q = db.prepare_cached(
        "SELECT text FROM channel_memories WHERE workspace_id=? AND conversation_id=? AND audience=?
           AND source_id IS NULL AND source_updated_at IS NULL
         ORDER BY updated_at DESC,revision DESC LIMIT 8",
    )?;
    Ok(q.query_map(params![run.workspace_id, run.conversation_id, audience], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// A slow attachment or provider setup can outlive the grants used to assemble
/// this turn. Recheck at dispatch, including retries and streamed uploads.
pub(crate) fn guard(
    ctx: &Ctx,
    run: &Run,
    facts: Vec<String>,
    route: Option<String>,
    guard: &mut Option<PromptGuard>,
) -> Result<()> {
    if facts.is_empty() && route.is_none() {
        return Ok(());
    }
    let reader = ctx.clone();
    let prior = guard.take();
    let observer = Mutex::new((ctx.k.db().observe_commits()?, None));
    let (k, cancel, id, turn) = (ctx.k.clone(), ctx.cancel.clone(), run.id.clone(), run.turn);
    *guard = Some(Arc::new(move || {
        if let Some(check) = &prior {
            check()?;
        }
        if cancel.is_cancelled() {
            return Err(changed());
        }
        let mut seen = observer.lock().unwrap_or_else(|e| e.into_inner());
        // A policy window or invitation can expire between two dispatches
        // without any writer touching the database.
        let version = (seen.0.version()?, k.now());
        if seen.1 != Some(version) {
            k.db().write(|tx| {
                if !crate::run::holds(tx, &id, turn)? {
                    return Err(changed());
                }
                let live = crate::run::get(tx, &id)?;
                if !crate::access::run_is_allowed(tx, &live)?
                    || recall(&reader, tx, &live, route.as_deref())? != facts
                {
                    return Err(changed());
                }
                Ok(())
            })?;
            seen.1 = Some(version);
        }
        Ok(())
    }));
    Ok(())
}

pub(super) fn register(s: &mut Setup) {
    s.provide(Arc::new(chausar_kernel::kernel::CheckBusinessNote(check_note)));
    messaging::register(s);
    s.ops.add(
        Op::read("conversations.channel_memories", "See team chat memories").ui_only(),
        |c: Ctx, i: ChannelMemoryQuery| async move {
            if i.include_sources && c.actor != Actor::Owner {
                return Err(nothing_here());
            }
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                let mut review = current(&c, &snapshot, &i.id, c.k.now(), Scope::Channel)?;
                if i.include_sources {
                    review.sources = Some(sources::candidates(&c, &snapshot, &i.id)?);
                }
                Ok(review)
            })
        },
    );
    s.ops.add(
        Op::write("conversations.save_channel_memory", "Save a team chat memory").ui_only().owner_only(),
        |c: Ctx, i: SaveChannelMemory| async move {
            change(c, i.id, i.revision, i.memory_id, Some(i.text), i.source, Scope::Channel)
        },
    );
    s.ops.add(
        Op::new(Effect::Delete, "conversations.forget_channel_memory", "Forget a team chat memory")
            .ui_only()
            .owner_only(),
        |c: Ctx, i: ForgetChannelMemory| async move {
            change(c, i.id, i.revision, Some(i.memory_id), None, None, Scope::Channel)
        },
    );
    s.ops.add(
        Op::read("conversations.member_memories", "See my private chat memories").ui_only(),
        |c: Ctx, i: ById| async move {
            c.read(|db| {
                let snapshot = db.unchecked_transaction()?;
                current(&c, &snapshot, &i.id, c.k.now(), Scope::Member)
            })
        },
    );
    s.ops.add(
        Op::write("conversations.save_member_memory", "Save a private chat memory").ui_only().for_team(),
        |c: Ctx, i: SaveChannelMemory| async move {
            change(c, i.id, i.revision, i.memory_id, Some(i.text), i.source, Scope::Member)
        },
    );
    s.ops.add(
        Op::new(Effect::Delete, "conversations.forget_member_memory", "Forget a private chat memory")
            .ui_only()
            .for_team(),
        |c: Ctx, i: ForgetChannelMemory| async move {
            change(c, i.id, i.revision, Some(i.memory_id), None, None, Scope::Member)
        },
    );
}
