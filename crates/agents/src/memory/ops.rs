//! What can be asked of memory.

use super::tidy::Tidy;
use super::{
    Memory, MemoryEvent, MemoryKind, MemoryMachine, MemoryOrigin, MemorySource, MemoryState, Saver, access,
    erase, find, get, load, replace, save, secret, visible, why,
};
use crate::run;
use crate::types::*;
use chausar_kernel::shown::Shown;
use chausar_kernel::{Actor, ById, Code, Ctx, Effect, Error, Facts, Ms, NewEvent, Op, Setup, enum_str};
use rusqlite::OptionalExtension;
use rusqlite::params;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct MemorySave {
    /// One fact, in a sentence that makes sense on its own.
    pub text: String,
    pub kind: Option<MemoryKind>,
    pub subject: Option<String>,
    pub about: Option<About>,
    /// `owner` needs the owner's own words in `quote` when an agent saves it.
    pub source: Option<MemorySource>,
    pub quote: Option<String>,
    pub confidence: Option<u32>,
    pub expires_at: Option<Ms>,
    /// Keep it to the agent that saves it.
    pub private: bool,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct MemorySearch {
    pub query: String,
    pub about: Option<About>,
    pub kind: Option<MemoryKind>,
    pub limit: Option<u32>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct MemoryList {
    pub kind: Option<MemoryKind>,
    pub agent_id: Option<String>,
    pub about: Option<About>,
    pub state: Option<MemoryState>,
    pub limit: Option<u32>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct MemoryUpdate {
    pub id: String,
    pub text: Option<String>,
    pub kind: Option<MemoryKind>,
    pub expires_at: Option<Ms>,
    /// Settle a disputed one: it is right and replaces what it goes against.
    pub confirm: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MemoryWhy {
    pub memory: Memory,
    /// One or two plain sentences.
    pub answer: String,
    /// What it replaced, or goes against.
    pub others: Vec<Memory>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Forgotten {
    /// Messages that still say it. They are the record of what was said; remove them there.
    pub still_in: Vec<String>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemoryCopy {
    pub agent_id: String,
    /// A label chosen by the owner. Never a verified claim about its source.
    pub label: String,
    pub text: String,
}

pub(super) fn direct_owner(c: &Ctx) -> bool {
    c.is_host_owner() && !c.is_local_script() && c.approval().is_none() && c.model_request().is_none()
}

pub(crate) fn register(s: &mut Setup) {
    super::archive::register(s);
    super::budget::register(s);
    super::provider::register(s);
    super::service::register(s);
    s.machine::<MemoryMachine>();
    s.job("agents.memory_tidy", Tidy);
    let o = &mut s.ops;
    o.add(
        Op::write("memory.copy_private", "Keep a private copy of a note").ui_only(),
        |c: Ctx, i: MemoryCopy| async move {
            let ws = c.workspace()?;
            if c.actor != Actor::Owner {
                return Err(Error::new(Code::Denied, "Only the owner can copy notes to an agent."));
            }
            c.write(|tx| {
                super::store(
                    tx,
                    ws,
                    MemorySave { text: i.text, private: true, ..Default::default() },
                    &Saver { actor: &c.actor, conversation_id: None, run_id: None },
                    super::Target::Copy(&i.agent_id, &i.label),
                )
            })
        },
    );
    o.add(
        Op::write("memory.save", "Remember something")
            .describe("Keep one lasting fact, preference or decision. If the owner said it, give their exact words in `quote`; otherwise it is kept as something you noticed. Use `subject` for things with one right answer, such as `office.address`, so a new answer replaces the old. Never save passwords or codes."),
        |c: Ctx, i: MemorySave| async move {
            let ws = c.workspace()?.to_string();
            let run = match &c.actor {
                Actor::Agent { .. } => run::current(&c).ok(),
                _ => None,
            };
            c.write(|tx| save(tx, &ws, i, &Saver { actor: &c.actor, conversation_id: run.as_ref().map(|r| r.conversation_id.clone()), run_id: run.map(|r| r.id) }))
        },
    );
    o.add(
        Op::read("memory.search", "Search memory")
            .describe("Find what is known about something. Best first; `source` says how far to trust it."),
        |c: Ctx, i: MemorySearch| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| find(db, &ws, access(db, &ws, &c.actor)?, &i, c.k.now()))
        },
    );
    o.add(Op::read("memory.list", "List memories").ui_only(), |c: Ctx, i: MemoryList| async move {
        let ws = c.workspace()?.to_string();
        c.read(|db| {
            let scope=access(db,&ws,&c.actor)?;
            let mut q = db.prepare_cached(
                "SELECT * FROM memories WHERE workspace_id=?1 AND (?2 IS NULL OR kind=?2) AND (?3 IS NULL OR agent_id=?3) AND (?4 IS NULL OR state=?4)
                 AND (agent_id IS NULL OR ?8 OR agent_id=?9) AND (?5 IS NULL OR (json_extract(about,'$.type')=?5 AND json_extract(about,'$.id')=?6)) ORDER BY updated_at DESC LIMIT ?7",
            )?;
            let (at, ai) = i.about.map_or((None, None), |a| (Some(a.kind), Some(a.id)));
            let rows = q.query_map(params![ws, i.kind.map(|k| enum_str(&k)).transpose()?, i.agent_id, i.state.map(MemoryState::as_str), at, ai, i.limit.unwrap_or(200).clamp(1, 1000),scope.owner,scope.agent], load)?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })
    });
    o.add(
        Op::read("memory.why", "Why do you know that")
            .describe("Where a memory came from, how sure it is and what it replaced."),
        |c: Ctx, i: ById| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| why(db, &ws, &i.id, &c.actor))
        },
    );
    o.add(Op::write("memory.update", "Correct a memory").describe("Change the words, kind or expiry of a memory, or settle a disputed one.").ui_only(), |c: Ctx, i: MemoryUpdate| async move {
        let ws = c.workspace()?.to_string();
        c.write(|tx| {
            let m = visible(tx, &ws, &i.id,&c.actor)?;
            let owner = c.actor == Actor::Owner;
            if i.confirm && !owner {
                return Err(Error::new(Code::Denied, "Only the owner can settle what is true."));
            }
            if let Some(t) = i.text.as_deref() {
                let t = needed(t, "Say what to remember.")?;
                super::budget::check_text(tx, &ws, &t, Some(&m.text))?;
                if secret(&t) {
                    return Err(Error::invalid("Passwords, codes and keys are not kept in memory."));
                }
                // The owner's correction is the owner's word. Anyone else's is not.
                let origin = MemoryOrigin { by: c.actor.to_string(), ..Default::default() };
                let (source, sure) = if owner { (MemorySource::Owner, 100) } else { (MemorySource::Agent, 70) };
                tx.execute("UPDATE memories SET text=?, source=?, origin=?, confidence=?, updated_at=? WHERE id=?", params![t, enum_str(&source)?, serde_json::to_string(&origin)?, sure, tx.now, m.id])?;
                tx.execute("DELETE FROM memories_fts WHERE rowid=(SELECT seq FROM memories WHERE id=?)", [&m.id])?;
                tx.execute("INSERT INTO memories_fts(rowid,text) SELECT seq, text||' '||coalesce(subject,'') FROM memories WHERE id=?", [&m.id])?;
            }
            if let Some(k) = i.kind {
                tx.execute("UPDATE memories SET kind=? WHERE id=?", params![enum_str(&k)?, m.id])?;
            }
            if i.expires_at.is_some() {
                tx.execute("UPDATE memories SET expires_at=? WHERE id=?", params![i.expires_at, m.id])?;
            }
            if i.confirm && m.state != MemoryState::Active {
                let rivals: Vec<String> = {
                    let mut q = tx.prepare_cached("SELECT id FROM memories WHERE workspace_id=? AND subject IS NOT NULL AND subject=? AND state='active' AND agent_id IS ? AND about IS ?")?;
                    q.query_map(params![ws, m.subject, m.agent_id, m.about.as_ref().map(serde_json::to_string).transpose()?], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
                };
                for r in rivals {
                    replace(tx, &r, &m.id)?;
                }
                tx.execute("UPDATE memories SET source='owner', confidence=100, replaced_by=NULL, origin=json_set(origin,'$.by','owner') WHERE id=?", [&m.id])?;
                tx.advance::<MemoryMachine>(&m.id, MemoryEvent::Confirm, Some("Confirmed"))?;
            }
            tx.emit(NewEvent::new(&ws, "memories", "updated", &m.id, json!({})))?;
            get(tx, &ws, &m.id)
        })
    });
    o.add(
        Op::new(Effect::Delete, "memory.forget", "Forget something")
            .describe("Delete a memory for good, with every summary made from it.")
            .facts(|_| Facts {
                summary: Some("Forget something Chausar remembers".into()),
                ..Default::default()
            })
            .shows_or(forget_shown),
        |c: Ctx, i: ById| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                visible(tx, &ws, &i.id, &c.actor)?;
                erase(tx, &i.id)
            })
        },
    );
}

/// `memory.forget`: the memory whole, who knows it and where it came from, the conversations whose
/// summaries are cleared with it (as `erase` clears them), and what stays.
async fn forget_shown(c: Ctx, v: serde_json::Value) -> chausar_kernel::Result<Vec<Shown>> {
    let id = v.get("id").and_then(serde_json::Value::as_str).unwrap_or_default().to_string();
    let ws = c.workspace()?.to_string();
    c.read(|db| {
        let m = visible(db, &ws, &id,&c.actor)?;
        let name = |table: &str, id: &str| -> chausar_kernel::Result<Option<String>> {
            let sql = match table {
                "agents" => "SELECT name FROM agents WHERE id=?",
                _ => "SELECT title FROM conversations WHERE id=?",
            };
            Ok(db.query_row(sql, [id], |r| r.get(0)).optional()?)
        };
        let mut out = vec![Shown::new("Memory", m.text.clone())];
        if let Some(s) = &m.subject {
            out.push(Shown::new("What it answers", s.clone()));
        }
        out.push(match &m.agent_id {
            Some(a) => Shown::new("Known by", name("agents", a)?.unwrap_or_else(|| a.clone())),
            None => Shown::new("Known by", "Everyone here"),
        });
        out.push(match m.source {
            MemorySource::Owner => Shown::new("Came from", "You said it"),
            MemorySource::Record => Shown::new("Came from", "A record in Chausar shows it"),
            MemorySource::Agent => Shown::new("Came from", "An agent noticed or worked it out"),
        });
        // The conversations `erase` clears summaries in, by name.
        let mut convs: Vec<String> = {
            let mut q = db.prepare("SELECT DISTINCT conversation_id FROM memory_uses WHERE memory_id=?")?;
            q.query_map([&m.id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
        };
        convs.extend(m.origin.conversation_id.clone());
        convs.sort();
        convs.dedup();
        let mut titles = vec![];
        for cid in &convs {
            titles.push(name("conversations", cid)?.unwrap_or_else(|| "A conversation without a name".into()));
        }
        if !titles.is_empty() {
            out.push(Shown::new(
                "Also cleared",
                format!(
                    "The summaries of these conversations, and what AI programs kept of them, so it is not repeated: {}",
                    titles.join("; ")
                ),
            ));
        }
        let still: i64 = match crate::message::fts_query(&m.text, true) {
            Some(q) => db.query_row(
                &format!(
                    "SELECT count(*) FROM (SELECT messages.id FROM messages_fts f JOIN messages ON messages.seq=f.rowid
                     JOIN conversations c ON c.id=messages.conversation_id
                     WHERE messages_fts MATCH ?1 AND messages.workspace_id=?2 AND c.origin NOT GLOB 'model-client:*'
                       AND (?3 OR NOT {}) LIMIT 20)",
                    crate::message::TEAM_POST
                ),
                params![q, ws, crate::message::human_reader(&c.actor)],
                |r| r.get(0),
            )?,
            None => 0,
        };
        if still > 0 {
            out.push(Shown::new(
                "Stays",
                format!("Messages that still say it ({still}): they are the record of what was said. Remove them there if you want them gone."),
            ));
        }
        out.push(Shown::new("After your yes", "It is deleted for good and cannot be brought back."));
        Ok(out)
    })
}
