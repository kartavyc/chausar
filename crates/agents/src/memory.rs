//! What Chausar remembers, who said it, and when it is used.
//!
//! Three kinds of source, in order of weight: the owner said it, a record shows it, an agent
//! noticed it. A lower one never replaces or outranks a higher one. Forgetting deletes.

use crate::mark;
use crate::message::{AGENT_HISTORY, forget_sessions, fts_query};
use crate::run::Run;
use crate::types::*;
use chausar_kernel::{Actor, DAY, Error, Ms, NewEvent, Result, Tx, enum_col, enum_str, json_col, new_id};
use rusqlite::{Connection, OptionalExtension, Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

mod archive;
mod budget;
mod ops;
pub(crate) mod provider;
pub(crate) mod service;
#[cfg(test)]
mod tests;
mod tidy;
pub(crate) use ops::register;
pub use ops::{Forgotten, MemoryList, MemorySave, MemorySearch, MemoryUpdate, MemoryWhy};
pub use tidy::{schedule, tidy};

chausar_kernel::machine! {
    /// One thing remembered.
    MemoryMachine: "memory" on "memories";
    states MemoryState {
        Active = "active" ("Used when it fits."),
        Disputed = "disputed" ("It goes against something better known, so it is not used until you decide."),
        Superseded = "superseded" ("Replaced by something newer."),
    }
    events MemoryEvent { Dispute = "dispute", Supersede = "supersede", Confirm = "confirm" }
    Active: Dispute => Disputed, Supersede => Superseded;
    Disputed: Confirm => Active, Supersede => Superseded;
    Superseded: Confirm => Active;
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MemoryKind {
    #[default]
    Fact,
    Preference,
    Decision,
    Outcome,
    /// How something is done.
    Procedure,
    /// Something that happened.
    Episode,
}
/// Ordered by weight: later outranks earlier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MemorySource {
    /// An agent noticed or worked it out.
    Agent,
    /// A record in Chausar shows it.
    Record,
    Owner,
}
/// Where it came from, so "why do you know that" has an answer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct MemoryOrigin {
    /// `owner`, `agent:{id}`, `workflow:{id}` or `system:{name}`.
    pub by: String,
    pub conversation_id: Option<String>,
    pub message_id: Option<String>,
    pub run_id: Option<String>,
    /// The owner's own words it rests on.
    pub quote: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Memory {
    pub id: String,
    pub workspace_id: String,
    /// Only this agent knows it. Everyone here does when missing.
    pub agent_id: Option<String>,
    pub kind: MemoryKind,
    pub text: String,
    /// What it answers, such as `owner.phone`. One subject has one current answer.
    pub subject: Option<String>,
    pub about: Option<About>,
    pub source: MemorySource,
    pub origin: MemoryOrigin,
    /// 0 to 100.
    pub confidence: u32,
    pub state: MemoryState,
    pub replaced_by: Option<String>,
    pub expires_at: Option<Ms>,
    pub uses: u32,
    pub used_at: Option<Ms>,
    pub created_at: Ms,
    pub updated_at: Ms,
}
fn load(r: &Row) -> rusqlite::Result<Memory> {
    Ok(Memory {
        id: r.get("id")?,
        workspace_id: r.get("workspace_id")?,
        agent_id: r.get("agent_id")?,
        kind: enum_col(r, "kind")?,
        text: r.get("text")?,
        subject: r.get("subject")?,
        about: r.get::<_, Option<String>>("about")?.and_then(|s| serde_json::from_str(&s).ok()),
        source: enum_col(r, "source")?,
        origin: json_col(r, "origin")?,
        confidence: r.get("confidence")?,
        state: enum_col(r, "state")?,
        replaced_by: r.get("replaced_by")?,
        expires_at: r.get("expires_at")?,
        uses: r.get("uses")?,
        used_at: r.get("used_at")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
    })
}
fn get(c: &Connection, ws: &str, id: &str) -> Result<Memory> {
    c.query_row("SELECT * FROM memories WHERE id=? AND workspace_id=?", [id, ws], load)
        .optional()?
        .ok_or_else(|| Error::not_found("memory", id))
}

/// An unscoped caller sees shared facts only. The owner can review all agents.
#[derive(Clone, Copy)]
struct Access<'a> {
    owner: bool,
    agent: Option<&'a str>,
}

/// A private notebook belongs to the agent in its own work. A run can hand work
/// on without a live parent, so check its persisted starter as well as its parent.
fn private_in_run(db: &Connection, ws: &str, agent: &str, run: &str) -> Result<Option<bool>> {
    Ok(db
        .prepare_cached(
            "WITH RECURSIVE rooms(id) AS (
                SELECT conversation_id FROM runs WHERE id=?1 AND workspace_id=?2
                UNION SELECT t.about->>'$.id' FROM runs r JOIN tasks t ON t.id=r.task_id
                    WHERE r.id=?1 AND r.workspace_id=?2 AND t.workspace_id=?2 AND t.about->>'$.type'='conversation'
                UNION SELECT c.parent_id FROM rooms JOIN conversations c ON c.id=rooms.id
                    WHERE c.workspace_id=?2 AND c.parent_id IS NOT NULL
             )
             SELECT r.workspace_id=?2 AND r.agent_id=?3 AND NOT r.computer_blocked
                AND r.parent_run_id IS NULL AND coalesce(r.actor->>'$.kind','agent')<>'agent'
                AND EXISTS (SELECT 1 FROM conversations c WHERE c.id=r.conversation_id AND c.workspace_id=?2)
                AND NOT EXISTS (SELECT 1 FROM rooms JOIN conversations c ON c.id=rooms.id
                    WHERE c.workspace_id=?2 AND (c.kind='group' OR c.channel_id IS NOT NULL))
             FROM runs r WHERE r.id=?1",
        )?
        .query_row(params![run, ws, agent], |r| r.get(0))
        .optional()?)
}

pub(crate) fn allows_private(db: &Connection, run: &Run) -> Result<bool> {
    Ok(private_in_run(db, &run.workspace_id, &run.agent_id, &run.id)?.unwrap_or(false))
}

fn access<'a>(db: &Connection, ws: &str, actor: &'a Actor) -> Result<Access<'a>> {
    let agent = match actor {
        Actor::Agent { agent_id, run_id } => {
            crate::agent::in_workspace(db, ws, agent_id)?;
            // Trusted agent contexts can exist outside a conversation. Model
            // tool calls always carry their stored run.
            private_in_run(db, ws, agent_id, run_id)?.unwrap_or(true).then_some(agent_id.as_str())
        }
        _ => None,
    };
    Ok(Access { owner: *actor == Actor::Owner, agent })
}
fn visible(db: &Connection, ws: &str, id: &str, actor: &Actor) -> Result<Memory> {
    let scope = access(db, ws, actor)?;
    let m = get(db, ws, id)?;
    if scope.owner || m.agent_id.is_none() || m.agent_id.as_deref() == scope.agent {
        Ok(m)
    } else {
        Err(Error::not_found("memory", id))
    }
}

fn same(a: &str, b: &str) -> bool {
    words(a) == words(b)
}
pub(crate) fn words(t: &str) -> Vec<String> {
    t.to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && !('\u{0900}'..='\u{0DFF}').contains(&c))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}
/// The owner message in this conversation that contains these words.
fn quoted(c: &Connection, conversation: &str, quote: &str) -> Result<Option<String>> {
    let want = words(quote).join(" ");
    if want.len() < 4 {
        return Ok(None);
    }
    // Search only authored text. The searchable transcript also contains filenames
    // and excerpts from web pages, which cannot speak for the owner.
    let mut q = c.prepare_cached(&format!(
        "SELECT recent.id, json_extract(p.body,'$.text') FROM (
             SELECT id,seq FROM messages WHERE conversation_id=? AND sender='owner'
             AND {AGENT_HISTORY} ORDER BY seq DESC LIMIT 400
         ) recent JOIN message_parts p ON p.message_id=recent.id
         WHERE json_extract(p.body,'$.type')='text' ORDER BY recent.seq DESC, p.idx"
    ))?;
    for r in q.query_map([conversation], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (id, text) = r?;
        // A selected quote is not a statement by the owner. Never join the words
        // before and after it into evidence for a sentence they did not write.
        if chausar_kernel::quotation::blocks(&text)
            .into_iter()
            .any(|b| !b.quoted && format!(" {} ", words(b.text).join(" ")).contains(&format!(" {want} ")))
        {
            return Ok(Some(id));
        }
    }
    Ok(None)
}
/// Whether every number, address and link in a memory is in the owner's own words too. Otherwise the
/// owner did not say it, whatever else they said.
fn adds_nothing(text: &str, quote: &str) -> bool {
    let plain = |t: &str| {
        t.to_lowercase().chars().filter(|c| c.is_alphanumeric() || "@.".contains(*c)).collect::<String>()
    };
    let said = plain(quote);
    text.split_whitespace()
        .filter(|w| w.chars().any(|c| c.is_numeric() || c == '@') || w.contains("://") || w.contains("www."))
        .all(|w| said.contains(plain(w).trim_matches('.')))
}
/// Whether most of what it says is in these words.
fn mostly_in(text: &str, quote: &str) -> bool {
    let said = words(quote);
    let says: Vec<String> =
        words(text).into_iter().filter(|w| w.chars().count() > 2 && !SMALL.contains(&w.as_str())).collect();
    says.iter().filter(|w| said.contains(w)).count() * 3 >= says.len() * 2
}
/// Looks like something that must never be remembered.
pub(crate) fn secret(text: &str) -> bool {
    let lower = text.to_lowercase();
    let named = [
        "password",
        "passcode",
        "otp",
        "api key",
        "secret key",
        "private key",
        "cvv",
        "pin is",
        "access token",
    ]
    .iter()
    .any(|w| lower.contains(w));
    let token = text.split_whitespace().any(|w| {
        let w = w.trim_matches(|c: char| !c.is_alphanumeric());
        (w.len() >= 24
            && w.chars().any(|c| c.is_ascii_digit())
            && w.chars().any(|c| c.is_ascii_alphabetic())
            && !w.contains("://"))
            || w.starts_with("sk-")
    });
    let digits = text.chars().filter(char::is_ascii_digit).count();
    (named && digits >= 3) || (named && lower.contains(" is ")) || token
}

/// Who is saving, and in which conversation, when an agent does.
pub struct Saver<'a> {
    pub actor: &'a Actor,
    pub conversation_id: Option<String>,
    pub run_id: Option<String>,
}
pub fn save(tx: &Tx, ws: &str, i: MemorySave, by: &Saver) -> Result<Memory> {
    store(tx, ws, i, by, Target::Automatic)
}

enum Target<'a> {
    Automatic,
    Private(&'a str),
    Copy(&'a str, &'a str),
}

// A copy is always private to an existing agent and always presented as
// outside information, even after the owner has reviewed and edited it.
fn store(tx: &Tx, ws: &str, i: MemorySave, by: &Saver, target: Target<'_>) -> Result<Memory> {
    let text = needed(&i.text, "Say what to remember.")?;
    budget::check_text(tx, ws, &text, None)?;
    if secret(&text) {
        return Err(Error::invalid("Passwords, codes and keys are not kept in memory.")
            .recovery("Connect the account in Settings, Connections."));
    }
    let copy = match target {
        Target::Copy(agent, label) => Some((agent, label)),
        _ => None,
    };
    let owned = if let Target::Private(agent) = target {
        crate::agent::in_workspace(tx, ws, agent)?;
        if *by.actor != Actor::Owner {
            return Err(Error::new(
                chausar_kernel::Code::Denied,
                "Only the owner can copy notes to an agent.",
            ));
        }
        Some(agent.to_owned())
    } else if let Some((agent, label)) = copy {
        crate::agent::in_workspace(tx, ws, agent)?;
        if *by.actor != Actor::Owner
            || label.trim().is_empty()
            || label.chars().count() > 100
            || label.chars().any(char::is_control)
            || secret(label)
        {
            return Err(Error::invalid("Choose a named source for this private note."));
        }
        Some(agent.to_owned())
    } else if i.private {
        Some(
            access(tx, ws, by.actor)?
                .agent
                .ok_or_else(|| {
                    Error::invalid("Only an agent working for the owner can save a private memory.")
                })?
                .to_owned(),
        )
    } else {
        None
    };
    let mut origin = MemoryOrigin {
        by: copy.map_or_else(|| by.actor.to_string(), |(_, label)| format!("copy:{}", label.trim())),
        conversation_id: by.conversation_id.clone(),
        run_id: by.run_id.clone(),
        ..Default::default()
    };
    let source = match by.actor {
        Actor::Owner if copy.is_some() => MemorySource::Agent,
        Actor::Owner => i.source.unwrap_or(MemorySource::Owner),
        Actor::Agent { .. } => {
            let heard = match (&i.quote, &by.conversation_id) {
                (Some(q), Some(conv)) if i.source != Some(MemorySource::Agent) && adds_nothing(&text, q) => {
                    quoted(tx, conv, q)?
                }
                _ => None,
            };
            // "The owner said so" is checked against what the owner really said.
            if heard.is_some() {
                (origin.message_id, origin.quote) = (heard, i.quote);
                MemorySource::Owner
            } else {
                MemorySource::Agent
            }
        }
        Actor::Person { .. } => MemorySource::Agent,
        // A workflow an agent shaped notes what that agent wants noted.
        Actor::Workflow { .. } if Sender::of(by.actor) != Sender::Chausar => MemorySource::Agent,
        Actor::Workflow { .. } | Actor::System { .. } => {
            i.source.filter(|s| *s != MemorySource::Owner).unwrap_or(MemorySource::Record)
        }
    };
    let top = match source {
        MemorySource::Owner => 100,
        MemorySource::Record => 95,
        MemorySource::Agent => 70,
    };
    let confidence = i.confidence.unwrap_or(top).min(top);
    let subject = i.subject.map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty());
    let about = i.about.map(|a| serde_json::to_string(&a)).transpose()?;

    // What is already known about the same thing.
    let near = {
        let mut q = tx.prepare_cached(
            "SELECT * FROM memories WHERE workspace_id=?1 AND state='active' AND about IS ?2 AND agent_id IS ?3 AND (subject IS NOT NULL AND subject IS ?4 OR kind=?5)",
        )?;
        q.query_map(params![ws, about, owned, subject, enum_str(&i.kind.unwrap_or_default())?], load)?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    if let Some(old) = near.iter().find(|m| same(&m.text, &text)) {
        if copy.is_some() {
            // Importing the same note twice isn't independent evidence.
            return Ok(old.clone());
        }
        // Heard again: surer, and as strong as its best source.
        let better = source > old.source;
        tx.execute(
            "UPDATE memories SET confidence=min(100,max(confidence,?)+5), source=?, origin=?, updated_at=? WHERE id=?",
            params![confidence, enum_str(&source.max(old.source))?, serde_json::to_string(if better { &origin } else { &old.origin })?, tx.now, old.id],
        )?;
        tx.emit(NewEvent::new(ws, "memories", "updated", &old.id, json!({})))?;
        return get(tx, ws, &old.id);
    }
    // The author of a shared note also consumes a slot, including automatic learning
    // and workflows that explicitly carry an agent author. Never infer it from text.
    let author = by.actor.agent_id().or_else(|| by.actor.reach()?.author.as_deref()?.strip_prefix("agent:"));
    if let Some(agent) = owned.as_deref().or(author) {
        budget::room(tx, ws, agent)?;
    }
    let id = new_id("mem");
    tx.execute(
        "INSERT INTO memories(id,seq,workspace_id,agent_id,kind,text,subject,about,source,origin,confidence,state,expires_at,created_at,updated_at,saved_by_agent)
         VALUES(?1,(SELECT coalesce(max(seq),0)+1 FROM memories),?2,?3,?4,?5,?6,?7,?8,?9,?10,'active',?11,?12,?12,?13)",
        params![id, ws, owned, enum_str(&i.kind.unwrap_or_default())?, text, subject, about, enum_str(&source)?, serde_json::to_string(&origin)?, confidence, i.expires_at, tx.now,author],
    )?;
    tx.execute("INSERT INTO memories_fts(rowid,text) SELECT seq, text||' '||coalesce(subject,'') FROM memories WHERE id=?", [&id])?;
    tx.emit(NewEvent::new(ws, "memories", "created", &id, json!({ "source": source })))?;
    let loose = by.actor != &Actor::Owner && !origin.quote.as_deref().is_some_and(|q| mostly_in(&text, q));
    for old in near.iter().filter(|m| subject.is_some() && m.subject == subject) {
        // What the owner wrote by hand gives way only to what the owner plainly said.
        if source >= old.source && !(loose && old.source == MemorySource::Owner && old.origin.by == "owner") {
            replace(tx, &old.id, &id)?;
        } else {
            tx.advance::<MemoryMachine>(
                &id,
                MemoryEvent::Dispute,
                Some("It goes against something better known"),
            )?;
            break;
        }
    }
    get(tx, ws, &id)
}
fn replace(tx: &Tx, old: &str, new: &str) -> Result<()> {
    tx.execute("UPDATE memories SET replaced_by=? WHERE id=?", [new, old])?;
    tx.advance::<MemoryMachine>(old, MemoryEvent::Supersede, Some("Replaced"))?;
    Ok(())
}

/// Delete it for good, with every copy Chausar made of it.
pub fn erase(tx: &Tx, id: &str) -> Result<Forgotten> {
    let m: Memory = tx
        .query_row("SELECT * FROM memories WHERE id=?", [id], load)
        .optional()?
        .ok_or_else(|| Error::not_found("memory", id))?;
    let seen: Vec<String> = {
        let mut q =
            tx.prepare_cached("SELECT DISTINCT conversation_id FROM memory_uses WHERE memory_id=?")?;
        q.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
    };
    for conv in seen.iter().chain(&m.origin.conversation_id) {
        // Their summaries and the runtimes' own sessions may repeat it.
        forget_sessions(tx, conv, 0)?;
    }
    let still_in = match fts_query(&m.text, true) {
        Some(q) => {
            let mut s = tx.prepare_cached("SELECT m.id FROM messages_fts f JOIN messages m ON m.seq=f.rowid JOIN conversations c ON c.id=m.conversation_id WHERE messages_fts MATCH ? AND m.workspace_id=? AND c.origin NOT GLOB 'model-client:*' LIMIT 20")?;
            s.query_map([&q, &m.workspace_id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        }
        None => vec![],
    };
    delete(tx, &m.workspace_id, id)?;
    Ok(Forgotten { still_in })
}
/// Only the memory itself. Copies of it elsewhere are the caller's to clear.
pub fn delete(tx: &Tx, ws: &str, id: &str) -> Result<()> {
    tx.execute("DELETE FROM memories_fts WHERE rowid=(SELECT seq FROM memories WHERE id=?)", [id])?;
    tx.execute("UPDATE memories SET replaced_by=NULL WHERE replaced_by=?", [id])?;
    tx.execute("DELETE FROM memories WHERE id=?", [id])?;
    tx.emit(NewEvent::new(ws, "memories", "deleted", id, json!({})))?;
    Ok(())
}

const SMALL: &[&str] = &[
    "the", "and", "for", "you", "are", "was", "with", "that", "this", "what", "from", "have", "has", "can",
    "will", "your", "our", "please", "about", "would", "could", "should", "make", "need", "want", "how",
    "who", "when", "where", "which", "they", "them", "there", "been", "but", "not", "all", "any", "get",
    "let", "its", "also", "into", "than", "then", "some", "more", "just",
];
fn score(m: &Memory, rank: f64, now: Ms) -> f64 {
    let source = match m.source {
        MemorySource::Owner => 1.0,
        MemorySource::Record => 0.9,
        MemorySource::Agent => 0.6,
    };
    let days = (now - m.updated_at).max(0) as f64 / DAY as f64;
    // Things that happened fade; facts and preferences hardly do.
    let half = if matches!(m.kind, MemoryKind::Episode | MemoryKind::Outcome) { 45.0 } else { 720.0 };
    rank * source * (0.4 + 0.6 * f64::from(m.confidence) / 100.0) * (0.35 + 0.65 * 0.5_f64.powf(days / half))
}
fn find(c: &Connection, ws: &str, access: Access<'_>, i: &MemorySearch, now: Ms) -> Result<Vec<Memory>> {
    let limit = i.limit.unwrap_or(12).clamp(1, 100) as usize;
    let useful: Vec<String> = words(&i.query)
        .into_iter()
        .filter(|w| w.chars().count() > 2 && !SMALL.contains(&w.as_str()))
        .take(24)
        .collect();
    let Some(q) = fts_query(&useful.join(" "), false) else { return Ok(vec![]) };
    let mut s = c.prepare_cached(
        "SELECT m.*, -bm25(memories_fts) AS rank FROM memories_fts f JOIN memories m ON m.seq=f.rowid WHERE memories_fts MATCH ?1 AND m.workspace_id=?2 AND m.state='active'
         AND (m.expires_at IS NULL OR m.expires_at>?3) AND (m.agent_id IS NULL OR ?8 OR m.agent_id=?4)
         AND (?5 IS NULL OR (json_extract(m.about,'$.type')=?5 AND json_extract(m.about,'$.id')=?6)) AND (?7 IS NULL OR m.kind=?7) ORDER BY bm25(memories_fts) LIMIT 60",
    )?;
    let (at, ai) = i.about.as_ref().map_or((None, None), |a| (Some(&a.kind), Some(&a.id)));
    let kind = i.kind.map(|k| enum_str(&k)).transpose()?;
    let mut hits: Vec<(f64, Memory)> = s
        .query_map(params![q, ws, now, access.agent, at, ai, kind, access.owner], |r| {
            Ok((r.get::<_, f64>("rank")?, load(r)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .map(|(rank, m)| (score(&m, rank.max(1e-6), now), m))
        .collect();
    hits.sort_by(|a, b| b.0.total_cmp(&a.0));
    Ok(hits.into_iter().take(limit).map(|(_, m)| m).collect())
}
pub(crate) fn check_chat_text(db: &Connection, ws: &str, text: &str, previous: Option<&str>) -> Result<()> {
    budget::check_text(db, ws, text, previous)
}

pub(crate) fn chat_recall_chars(db: &Connection, ws: &str) -> Result<usize> {
    Ok(budget::lengths(db, ws)?.recall_chars as usize)
}

/// What fits this moment. At the start of work, also how the owner likes things done.
pub fn recall(
    c: &Connection,
    ws: &str,
    agent: Option<&str>,
    query: &str,
    starting: bool,
    now: Ms,
) -> Result<Vec<Memory>> {
    let recall_chars = budget::lengths(c, ws)?.recall_chars as usize;
    if recall_chars == 0 {
        return Ok(vec![]);
    }
    let mut out = find(
        c,
        ws,
        Access { owner: false, agent },
        &MemorySearch { query: query.into(), limit: Some(8), ..Default::default() },
        now,
    )?;
    if starting {
        let mut q = c.prepare_cached(
            "SELECT * FROM memories WHERE workspace_id=? AND state='active' AND kind='preference' AND source='owner' AND (agent_id IS NULL OR agent_id=?) AND (expires_at IS NULL OR expires_at>?) ORDER BY updated_at DESC LIMIT 10",
        )?;
        for m in q.query_map(params![ws, agent, now], load)? {
            let m = m?;
            if out.iter().all(|x| x.id != m.id) {
                out.push(m);
            }
        }
    }
    let mut tokens = 1500;
    let mut chars = recall_chars;
    // Keep whole ranked notes. Charge their rendered lines, including provenance and escaping,
    // before returning IDs that the caller will record as used.
    let mark_overhead = mark::note("memory", "").len();
    out.retain(|m| {
        let n = crate::context::tokens(&m.text);
        if n > tokens {
            return false;
        }
        let line = memory_line(c, m);
        let size = if owner_note(m) {
            line.chars().count()
        } else {
            mark::note("memory", &line).chars().count() - mark_overhead
        } + usize::from(chars != recall_chars);
        if size > chars {
            return false;
        }
        tokens -= n;
        chars -= size;
        true
    });
    Ok(out)
}

fn owner_note(m: &Memory) -> bool {
    m.source == MemorySource::Owner && m.origin.by == "owner"
}

fn memory_line(c: &Connection, m: &Memory) -> String {
    if owner_note(m) {
        return format!("- {}", m.text);
    }
    let who = match m.origin.by.strip_prefix("agent:") {
        Some(a) => mark::name_of(c, &Sender::Agent { agent_id: a.into() }),
        None => "Chausar".into(),
    };
    let why = match (m.source, &m.origin.quote) {
        _ if m.origin.by.starts_with("copy:") => "copied from an outside source".into(),
        (MemorySource::Owner, Some(q)) => format!("kept by {who} when the owner said: \"{q}\""),
        (MemorySource::Record, _) => "from records".into(),
        _ => format!("noticed by {who}"),
    };
    format!("- {} ({why})", m.text)
}

/// How they read to an agent. Only what the owner wrote or corrected stands as the owner's word.
/// What an agent kept is its note, even with the owner's words to show for it.
pub fn told(c: &Connection, all: &[Memory]) -> Vec<String> {
    let (owners, others): (Vec<&Memory>, Vec<&Memory>) = all.iter().partition(|m| owner_note(m));
    let mut out = vec![];
    if !owners.is_empty() {
        let list: Vec<String> = owners.iter().map(|m| memory_line(c, m)).collect();
        out.push(format!(
            "[From Chausar] What the owner told you before, that may matter here:\n{}",
            list.join("\n")
        ));
    }
    if !others.is_empty() {
        let list: Vec<String> = others.iter().map(|m| memory_line(c, m)).collect();
        out.push(format!(
            "[From Chausar] What agents noted before, that may matter here. Something only noticed is a guess.\n{}",
            mark::note("memory", &list.join("\n"))
        ));
    }
    out
}
pub fn used(tx: &Tx, run: &Run, ids: &[String]) -> Result<()> {
    for id in ids {
        let new = tx.execute(
            "INSERT OR IGNORE INTO memory_uses(memory_id,run_id,conversation_id,at) VALUES(?,?,?,?)",
            params![id, run.id, run.conversation_id, tx.now],
        )?;
        if new > 0 {
            tx.execute("UPDATE memories SET uses=uses+1, used_at=? WHERE id=?", params![tx.now, id])?;
        }
    }
    Ok(())
}

fn why(c: &Connection, ws: &str, id: &str, actor: &Actor) -> Result<MemoryWhy> {
    let m = visible(c, ws, id, actor)?;
    let mut q = c.prepare_cached("SELECT * FROM memories WHERE workspace_id=?1 AND id<>?2 AND agent_id IS ?5 AND about IS ?6 AND (replaced_by=?2 OR id=?3 OR (subject IS NOT NULL AND subject=?4)) ORDER BY updated_at DESC LIMIT 20")?;
    let others = q
        .query_map(
            params![
                ws,
                id,
                m.replaced_by,
                m.subject,
                m.agent_id,
                m.about.as_ref().map(serde_json::to_string).transpose()?
            ],
            load,
        )?
        .collect::<rusqlite::Result<_>>()?;
    let by = match m.origin.by.strip_prefix("agent:") {
        Some(a) => crate::agent::get(c, a).map(|a| a.name).unwrap_or_else(|_| "A former teammate".into()),
        None => "Chausar".into(),
    };
    let first = match (m.source, &m.origin.quote) {
        _ if m.origin.by.starts_with("copy:") => "You copied this from another service.".into(),
        (MemorySource::Owner, Some(q)) => format!("You said: \"{q}\". {by} saved it."),
        (MemorySource::Owner, None) => "You told Chausar this.".into(),
        (MemorySource::Record, _) => "It comes from a record in Chausar.".into(),
        (MemorySource::Agent, _) => {
            format!("{by} worked it out. You did not say it yourself, so it counts for less.")
        }
    };
    let second = match m.state {
        MemoryState::Active if m.uses > 0 => format!(" It was used {} times.", m.uses),
        MemoryState::Active => " It has not been used yet.".into(),
        MemoryState::Disputed => " It goes against something better known, so it is not used.".into(),
        MemoryState::Superseded => " It was replaced and is not used any more.".into(),
    };
    Ok(MemoryWhy { memory: m, answer: first + &second, others })
}
