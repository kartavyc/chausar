//! Forgetting a person here: conversations, what agents did and concluded, tasks, memories and
//! skills, and the copies AI programs keep. What was about them goes; where they are one among
//! others, only they go. That work happened, when, and what it cost stays.
//!
//! Work in progress is the hard part, because it holds their words in memory. A turn that is open
//! is cut off in the same transaction and starts again from what is left, and nothing the old one
//! still says is let in (`run::holds`). Thinking outside a turn asks `since` before it writes.

use crate::run::{self, RunState, drive, write};
use crate::{conversation, memory, message, session, task, toolbox, types::*};
use chausar_kernel::approval::{ApprovalEvent, ApprovalMachine};
use chausar_kernel::forget::{GONE, Who, gone};
use chausar_kernel::rusqlite::{Connection, params, types::Value as Cell};
use chausar_kernel::{Forget, Kept, MINUTE, Result, Tx};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

const WHY: &str = "The person it was about was forgotten";

/// Where the record of events stands. Take it in the same read as the words you will think about.
pub fn mark(c: &Connection) -> Result<i64> {
    Ok(c.query_row("SELECT coalesce(max(seq),0) FROM events", [], |r| r.get(0))?)
}
/// Whether someone was forgotten since. Then those words may speak of them: start over.
pub fn since(c: &Connection, ws: &str, mark: i64) -> Result<bool> {
    Ok(c.query_row(
        "SELECT EXISTS(SELECT 1 FROM events WHERE workspace_id=? AND seq>? AND topic='privacy' AND kind='forgotten')",
        params![ws, mark],
        |r| r.get(0),
    )?)
}

pub fn forget(tx: &Tx, f: &Forget) -> Result<Vec<Kept>> {
    let (who, ws) = (&Who::new(f)?, f.workspace_id.as_str());
    crate::incoming_call::forget(tx, ws, who)?;
    conversation::products::forget(tx, ws, who)?;
    let tasks = theirs(tx, ws, who)?;
    // Sentences about them say nothing without them, so memories go whole.
    for (id, r) in rows(tx, "memories", "id", &["text", "subject", "about", "origin"], ws)? {
        if r.iter().flatten().any(|t| who.is_in(t)) {
            memory::delete(tx, ws, &text(id))?;
        }
    }
    let mut rooms = BTreeSet::new();
    for (id, r) in rows(tx, "channel_memories", "id", &["text", "conversation_id"], ws)? {
        if r[0].as_ref().is_some_and(|t| who.is_in(t)) {
            tx.execute("DELETE FROM channel_memories WHERE workspace_id=? AND id=?", [ws, &text(id)])?;
            rooms.extend(r[1].clone());
        }
    }
    for room in rooms {
        conversation::channel_memory::notify(tx, ws, &room)?;
    }
    let mut named = steps(tx, ws, who)?;
    named.extend(messages(tx, ws, who, &tasks)?);
    in_progress(tx, ws)?;

    // Every session, not only those of conversations that name them: a program also remembers
    // what we cut short, and what it looked up by itself.
    let names = providers(tx, ws)?;
    for c in strings(
        tx,
        "SELECT DISTINCT s.conversation_id FROM agent_session_history s JOIN conversations c ON c.id=s.conversation_id WHERE c.workspace_id=?
         UNION SELECT s.conversation_id FROM agent_sessions s JOIN conversations c ON c.id=s.conversation_id WHERE c.workspace_id=?1",
        ws,
    )? {
        session::drop_all(tx, &c, None, None)?;
    }
    for (id, r) in rows(tx, "conversations", "id", &["summary"], ws)? {
        let id = text(id);
        if named.contains(&id) || r[0].as_ref().is_some_and(|s| who.is_in(s)) {
            tx.execute("UPDATE conversations SET summary=NULL, summary_upto=0 WHERE id=?", [&id])?;
        }
    }
    crate::agent::guidance::forget(tx, ws, who)?;
    // Never offer a rewritten instruction as the original version the owner saved.
    let mut versions = tx.prepare(
        "SELECT v.id,v.instructions FROM agent_instruction_versions v
         JOIN agents a ON a.id=v.agent_id WHERE a.workspace_id=?",
    )?;
    let mut remove = Vec::new();
    for row in versions.query_map([ws], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (id, text) = row?;
        if who.is_in(&text) {
            remove.push(id);
        }
    }
    for id in remove {
        tx.execute("DELETE FROM agent_instruction_versions WHERE id=?", [id])?;
    }
    crate::skill::folders::forget(tx, ws, who)?;
    words(tx, ws, who)?;
    still_there(tx, ws, who, names)
}

/// Tasks and conversations about their records. Returns the tasks, for cards that pointed at them.
fn theirs(tx: &Tx, ws: &str, who: &Who) -> Result<BTreeSet<String>> {
    let about = |table: &str| -> Result<Vec<String>> {
        let all = rows(tx, table, "id", &["about"], ws)?.into_iter();
        Ok(all
            .filter(|(_, r)| {
                let a = r[0].as_deref().and_then(|a| serde_json::from_str::<About>(a).ok());
                a.is_some_and(|a| who.is(&a.id))
            })
            .map(|(id, _)| text(id))
            .collect())
    };
    let tasks: BTreeSet<String> = about("tasks")?.into_iter().collect();
    for id in &tasks {
        task::delete(tx, ws, id, WHY)?;
    }
    for id in about("conversations")? {
        let asked: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM runs r JOIN conversations c ON c.id=r.conversation_id WHERE c.id=? AND c.kind='work' AND r.kind='ask')",
            [&id],
            |r| r.get(0),
        )?;
        if asked { empty(tx, &id)? } else { conversation::remove(tx, &id)? }
    }
    // A question on its own, from a workflow or another module, is a copy made to think about.
    let scratch = strings(
        tx,
        "SELECT r.id||' '||r.conversation_id FROM runs r JOIN conversations c ON c.id=r.conversation_id WHERE r.workspace_id=? AND r.kind='ask' AND c.kind='work'",
        ws,
    )?;
    for both in scratch {
        let (id, conv) = both.split_once(' ').unwrap_or_default();
        let mut q = tx.prepare_cached(
            "SELECT text FROM run_inputs WHERE run_id=?1 UNION ALL SELECT title FROM runs WHERE id=?1
             UNION ALL SELECT coalesce(key,'')||coalesce(result,'')||coalesce(data,'') FROM runs WHERE id=?1
             UNION ALL SELECT input||coalesce(output,'') FROM run_calls WHERE run_id=?1",
        )?;
        let all: Vec<String> = q.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        if all.iter().any(|t| who.is_in(t)) {
            empty(tx, conv)?;
        }
    }
    Ok(tasks)
}

/// Keep that a question was asked and answered, and nothing of what it said.
fn empty(tx: &Tx, conversation: &str) -> Result<()> {
    run::stop_conversation(tx, conversation, WHY)?;
    tx.execute(
        "DELETE FROM message_parts WHERE message_id IN (SELECT id FROM messages WHERE conversation_id=?)",
        [conversation],
    )?;
    for id in strings(tx, "SELECT id FROM messages WHERE conversation_id=?", conversation)? {
        message::append(tx, &id, None, &Part::note(GONE))?;
        message::index(tx, &id)?;
    }
    tx.execute("UPDATE conversations SET about=NULL, title=?2 WHERE id=?1", [conversation, GONE])?;
    for sql in [
        "UPDATE run_inputs SET text=?2, ref=CASE WHEN ref LIKE 'ask-v1:%' THEN NULL ELSE ref END WHERE run_id IN (SELECT id FROM runs WHERE conversation_id=?1)",
        "UPDATE runs SET title=?2, key=NULL, goal=NULL, report=NULL, plan='[]', stuck=NULL, output_schema=NULL, result=iif(result IS NULL,NULL,?2) WHERE conversation_id=?1",
        // Why it failed may quote the answer, so only what kind of failure it was stays.
        "UPDATE runs SET error=json_object('code',json_extract(error,'$.code'),'message',?2) WHERE conversation_id=?1 AND error IS NOT NULL",
        "UPDATE run_waits SET title=?2 WHERE run_id IN (SELECT id FROM runs WHERE conversation_id=?1)",
        "UPDATE run_calls SET title=?2 WHERE run_id IN (SELECT id FROM runs WHERE conversation_id=?1)",
        "UPDATE queued_messages SET text=?2, files='[]', reason='' WHERE conversation_id=?1",
    ] {
        tx.execute(sql, [conversation, GONE])?;
    }
    let gone = gone().to_string();
    for sql in [
        "UPDATE runs SET data=iif(data IS NULL,NULL,?2) WHERE conversation_id=?1",
        "UPDATE run_calls SET input=?2, output=iif(output IS NULL,NULL,?2), digest='' WHERE run_id IN (SELECT id FROM runs WHERE conversation_id=?1)",
    ] {
        tx.execute(sql, [conversation, &gone])?;
    }
    Ok(())
}

/// What tools were given and gave back. A result that speaks of them may say anything about them,
/// under any heading, so it goes whole. Returns the conversations this happened in.
fn steps(tx: &Tx, ws: &str, who: &Who) -> Result<BTreeSet<String>> {
    let mut named = BTreeSet::new();
    for (id, r) in rows(tx, "run_calls", "id", &["input", "output"], ws)? {
        if !r.iter().flatten().any(|t| who.is_in(t)) {
            continue;
        }
        let id = text(id);
        tx.execute(
            "UPDATE run_calls SET input=?2, output=iif(output IS NULL,NULL,?2), digest='' WHERE id=?1",
            [&id, &gone().to_string()],
        )?;
        named.insert(tx.query_row(
            "SELECT conversation_id FROM runs WHERE id=(SELECT run_id FROM run_calls WHERE id=?)",
            [&id],
            |r| r.get(0),
        )?);
        // A request to do something about them must not be carried out any more.
        for a in strings(
            tx,
            "SELECT a.id FROM approvals a JOIN run_calls c ON c.approval_id=a.id WHERE c.id=? AND a.state='pending'",
            &id,
        )? {
            tx.advance::<ApprovalMachine>(&a, ApprovalEvent::Withdraw, Some(WHY))?;
        }
    }
    Ok(named)
}

fn messages(tx: &Tx, ws: &str, who: &Who, tasks: &BTreeSet<String>) -> Result<BTreeSet<String>> {
    let mut named = BTreeSet::new();
    let mut changed = BTreeSet::new();
    let all: Vec<(String, u32, String, String, bool)> = {
        let mut q = tx.prepare("SELECT p.message_id, p.idx, p.body, m.conversation_id, m.state='writing' FROM message_parts p JOIN messages m ON m.id=p.message_id WHERE m.workspace_id=?")?;
        q.query_map([ws], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
            .collect::<rusqlite::Result<_>>()?
    };
    for (id, n, body, conversation, writing) in all {
        let part = match serde_json::from_str::<Part>(&body)? {
            // The customer may never have signed their message. The exact
            // Inbox source, even in a group, identifies this copy.
            Part::TeamPost { .. } if id.strip_prefix("msg_help_").is_some_and(|source| who.is(source)) => {
                Part::TeamPost { text: GONE.into(), attachments: vec![] }
            }
            Part::Card { id, .. } if tasks.contains(&id) => Part::note(GONE),
            // Saved while it was being said, it may end in the middle of a name.
            Part::Text { text } if writing && who.is_in(&format!("{text}…")) => {
                Part::Text { text: who.text(&format!("{text}…")).unwrap_or_default() }
            }
            Part::Thinking { text } if writing && who.is_in(&format!("{text}…")) => {
                Part::Thinking { text: who.text(&format!("{text}…")).unwrap_or_default() }
            }
            _ if !who.is_in(&body) => continue,
            Part::Tool { call, name, title, summary, state, input, output } => {
                let clear = |t: String| who.text(&t).unwrap_or(t);
                let (title, summary) = (clear(title), summary.map(clear));
                let (input, output) = (input.map(|_| gone()), output.map(|_| gone()));
                Part::Tool { call, name, title, summary, state, input, output }
            }
            whole => {
                let mut v = serde_json::to_value(whole)?;
                who.shaped(&mut v);
                serde_json::from_value(v).unwrap_or_else(|_| Part::note(GONE))
            }
        };
        message::set_part(tx, &id, n, &part)?;
        changed.insert(id);
        named.insert(conversation);
    }
    let mut anchors = vec![];
    for id in &changed {
        crate::memory::service::clear_message(tx, ws, id)?;
        task::chat_follow_ups::forget_message(tx, id)?;
        let (parent, seq, before): (String, i64, i64) =
            tx.query_row("SELECT conversation_id,seq,updated_at FROM messages WHERE id=?", [id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?;
        message::index(tx, id)?;
        // Outgoing quotes bind to the source's revision, including a same-tick erasure.
        tx.execute("UPDATE messages SET updated_at=max(updated_at,?1+1) WHERE id=?2", params![before, id])?;
        anchors.push((parent, seq));
    }
    for (parent, seq) in anchors {
        conversation::message_sides::remove_for(tx, ws, &parent, Some(seq))?;
    }
    conversation::message_sides::forget_edited_sources(tx, ws, who)?;
    let edits = "message_id IN (SELECT id FROM messages WHERE workspace_id=?1)";
    clear(tx, "message_edits", "id", edits, ws, who, &[("text", As::Text)])?;
    Ok(named)
}

/// Open turns start again, and what is still on its way from any turn is not let in.
fn in_progress(tx: &Tx, ws: &str) -> Result<()> {
    for r in run::many(tx, "workspace_id=?1 AND state IN ('working','checking')", [ws])? {
        if r.turn_open {
            drive::cut(
                tx,
                &r,
                "Someone was forgotten while you were working, so some of what you knew is gone.",
            )?;
        } else if r.state == RunState::Checking {
            toolbox::lose_open(tx, &r.id, "Someone was forgotten")?;
            tx.execute("UPDATE runs SET turn=turn+1 WHERE id=?", [&r.id])?;
        }
    }
    // One that was stopped a moment ago may still bring its last words and its session.
    for id in strings(
        tx,
        "SELECT DISTINCT run_id FROM messages WHERE workspace_id=? AND state='writing' AND run_id IS NOT NULL",
        ws,
    )? {
        write::close_broken(tx, &id, "Someone was forgotten while this was being written.")?;
    }
    tx.execute(
        "UPDATE runs SET turn=turn+1 WHERE workspace_id=? AND ended_at>?",
        params![ws, tx.now - 30 * MINUTE],
    )?;
    Ok(())
}

/// How a column is read back.
#[derive(Clone, Copy)]
enum As {
    Text,
    /// Data of any shape.
    Data,
    /// JSON with a type of its own here.
    Shaped,
}
fn words(tx: &Tx, ws: &str, who: &Who) -> Result<()> {
    use As::*;
    let here = "workspace_id=?1";
    let of_run = "run_id IN (SELECT id FROM runs WHERE workspace_id=?1)";
    // Two keys that differ only in their address would become one.
    for (id, r) in rows(tx, "runs", "id", &["key"], ws)? {
        if r[0].as_ref().is_some_and(|k| who.is_in(k)) {
            tx.execute("UPDATE runs SET key=NULL WHERE id=?", [text(id)])?;
        }
    }
    for (id, r) in rows(tx, "skills", "id", &["name"], ws)? {
        if r[0].as_ref().is_some_and(|n| who.is_in(n)) {
            let id = text(id);
            let new = format!("skill-{}", id.rsplit('_').next().unwrap_or(&id).to_lowercase());
            tx.execute("UPDATE skills SET name=? WHERE id=?", [&new, &id])?;
        }
    }
    type Table<'a> = (&'a str, &'a str, &'a str, &'a [(&'a str, As)]);
    let tables: &[Table] = &[
        (
            "conversations",
            "id",
            here,
            &[("title", Text), ("channel_purpose", Text), ("channel_folder", Text)],
        ),
        ("queued_messages", "id", here, &[("text", Text), ("files", Shaped), ("reason", Text)]),
        ("room_digest_senders", "rowid", here, &[("name", Text)]),
        ("task_scratchpads", "rowid", here, &[("text", Text)]),
        ("task_private_scratchpads", "rowid", here, &[("text", Text)]),
        (
            "runs",
            "id",
            here,
            &[
                ("title", Text),
                ("goal", Shaped),
                ("report", Shaped),
                ("plan", Shaped),
                ("output_schema", Data),
                ("result", Text),
                ("data", Data),
                ("stuck", Text),
                ("error", Shaped),
            ],
        ),
        ("run_inputs", "id", of_run, &[("text", Text)]),
        ("run_waits", "id", here, &[("title", Text)]),
        ("run_calls", "id", here, &[("title", Text)]),
        (
            "tasks",
            "id",
            here,
            &[
                ("title", Text),
                ("brief", Text),
                ("outcome", Text),
                ("criteria", Shaped),
                ("evidence", Shaped),
                ("result", Text),
                ("problem", Text),
            ],
        ),
        ("agents", "id", here, &[("name", Text), ("folder", Text), ("profile", Shaped)]),
        ("skills", "id", here, &[("description", Text)]),
        (
            "skill_versions",
            "id",
            here,
            &[("description", Text), ("body", Text), ("meta", Data), ("files", Shaped), ("why", Text)],
        ),
    ];
    for (table, key, which, cols) in tables {
        clear(tx, table, key, which, ws, who, cols)?;
    }
    Ok(())
}
fn clear(
    tx: &Tx,
    table: &str,
    key: &str,
    which: &str,
    ws: &str,
    who: &Who,
    cols: &[(&str, As)],
) -> Result<()> {
    let names: Vec<&str> = cols.iter().map(|c| c.0).collect();
    for (id, r) in rows_where(tx, table, key, &names, which, ws)? {
        for ((col, kind), old) in cols.iter().zip(&r) {
            let Some(old) = old.as_ref().filter(|o| who.is_in(o)) else { continue };
            let json = |f: &dyn Fn(&mut Value) -> bool| {
                let mut v = serde_json::from_str::<Value>(old).ok()?;
                f(&mut v).then(|| v.to_string())
            };
            let new = match kind {
                As::Text => who.text(old),
                As::Data => json(&|v| who.data(v)),
                As::Shaped => json(&|v| who.shaped(v)),
            };
            if let Some(new) = new {
                tx.execute(&format!("UPDATE {table} SET {col}=? WHERE {key}=?"), params![new, id])?;
            }
        }
    }
    Ok(())
}

/// What cannot be reached or told apart, for the owner to know.
fn still_there(tx: &Tx, ws: &str, who: &Who, providers: Vec<String>) -> Result<Vec<Kept>> {
    let mut kept = vec![];
    if !providers.is_empty() {
        let names = providers.join(", ");
        kept.push(Kept {
            what: format!("What {names} stored on their own computers"),
            why: "Chausar has cleared its own copy. What an AI company stored when it answered is kept under its terms and only it can delete that. Ask it to, if this person asked you to be forgotten.".into(),
        });
        kept.push(Kept {
            what: format!("For a short while: conversations kept on this computer by {names}"),
            why: "They are being asked to delete them now. Agents start new ones from cleared text. If one cannot delete its copy, Chausar says so in the conversation.".into(),
        });
    }
    let mut alone: BTreeMap<String, u32> = BTreeMap::new();
    let mut q = tx.prepare("SELECT c.title, m.text FROM messages m JOIN conversations c ON c.id=m.conversation_id WHERE m.workspace_id=?")?;
    let mut found = q.query([ws])?;
    while let Some(r) = found.next()? {
        if who.may_be_in(&r.get::<_, String>(1)?) {
            *alone.entry(r.get(0)?).or_default() += 1;
        }
    }
    if !alone.is_empty() {
        let n: u32 = alone.values().sum();
        let titles: Vec<String> = alone
            .keys()
            .filter(|t| !who.may_be_in(t) && !t.is_empty())
            .take(5)
            .map(|t| format!("\"{t}\""))
            .collect();
        let places =
            if titles.is_empty() { String::new() } else { format!(", among them in {}", titles.join(", ")) };
        kept.push(Kept {
            what: format!("{n} message{} with only one of their names{places}", if n == 1 { "" } else { "s" }),
            why: "It may be somebody else with the same name, so these were left. Look at them and delete what is about this person.".into(),
        });
    }
    Ok(kept)
}
/// Who has seen conversations of this workspace, by name.
fn providers(tx: &Tx, ws: &str) -> Result<Vec<String>> {
    let ids = strings(
        tx,
        "SELECT DISTINCT provider FROM messages WHERE workspace_id=?1 AND provider IS NOT NULL
         UNION SELECT s.provider_id FROM agent_session_history s JOIN conversations c ON c.id=s.conversation_id WHERE c.workspace_id=?1",
        ws,
    )?;
    let name =
        |id: String| tx.query_row("SELECT name FROM providers WHERE id=?", [&id], |r| r.get(0)).unwrap_or(id);
    Ok(ids.into_iter().map(name).collect())
}

type Cells = Vec<(Cell, Vec<Option<String>>)>;
fn rows(tx: &Tx, table: &str, key: &str, cols: &[&str], ws: &str) -> Result<Cells> {
    rows_where(tx, table, key, cols, "workspace_id=?1", ws)
}
fn rows_where(tx: &Tx, table: &str, key: &str, cols: &[&str], which: &str, ws: &str) -> Result<Cells> {
    let mut q = tx.prepare(&format!("SELECT {key}, {} FROM {table} WHERE {which}", cols.join(", ")))?;
    let one = |r: &rusqlite::Row| {
        Ok((r.get(0)?, (1..=cols.len()).map(|i| r.get(i)).collect::<rusqlite::Result<Vec<_>>>()?))
    };
    Ok(q.query_map([ws], one)?.collect::<rusqlite::Result<_>>()?)
}
fn strings(tx: &Tx, sql: &str, arg: &str) -> Result<Vec<String>> {
    Ok(tx.prepare(sql)?.query_map([arg], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
}
fn text(c: Cell) -> String {
    match c {
        Cell::Text(t) => t,
        _ => String::new(),
    }
}
