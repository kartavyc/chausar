//! People who write from a number that is on nobody's record. They are shown as N1, N2 and so on:
//! the number stays in the inbox. Only the owner says that one of them is a candidate, because a
//! wrong guess sends one person's private news to another.

use crate::db::{all, need, opt};
use crate::machines::*;
use crate::topics::Topic;
use crate::{candidates, flags, heard, inbound, stages, text};
use chausar_kernel::rusqlite::{self, Connection, Row, params};
use chausar_kernel::{
    Actor, ById, Ctx, DONE, Empty, Error, HOUR, Ms, Op, Result, Setup, Tx, enum_col, json_col, new_id,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// They wrote. Gives the name they are shown under.
pub fn wrote(tx: &Tx, ws: &str, thread: &str, channel: &str, topics: &[Topic], stop: bool) -> Result<String> {
    if let Some((id, label)) = opt(
        tx,
        "SELECT id, label FROM careers_strangers WHERE workspace_id=? AND thread_id=?",
        [ws, thread],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
    )? {
        tx.execute(
            "UPDATE careers_strangers SET messages=messages+1, last_at=?1, updated_at=?1 WHERE id=?2",
            params![tx.now, id],
        )?;
        return Ok(label);
    }
    let n: i64 =
        tx.query_row("SELECT count(*)+1 FROM careers_strangers WHERE workspace_id=?", [ws], |r| r.get(0))?;
    let (id, label) = (new_id("who"), format!("N{n}"));
    let about: Vec<&str> = topics.iter().map(|t| t.flag()).collect();
    tx.execute(
        "INSERT INTO careers_strangers(id,workspace_id,label,thread_id,channel,state,topics,last_at,created_at,updated_at) VALUES(?,?,?,?,?,'waiting',?,?,?,?)",
        params![id, ws, label, thread, channel, json!(about).to_string(), tx.now, tx.now, tx.now],
    )?;
    if !stop {
        flags::raise(
            tx,
            ws,
            None,
            "unknown_sender",
            &id,
            &format!(
                "{label} wrote from a number nobody here has. Say whether it is one of your candidates."
            ),
        )?;
    }
    Ok(label)
}

/// Somebody nobody here knows.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Stranger {
    pub id: String,
    /// What they are shown as, such as `N3`. Their number is never shown here.
    pub label: String,
    /// The conversation in the inbox.
    pub thread_id: String,
    pub state: StrangerState,
    pub messages: i64,
    /// What they wrote about, where a rule could tell.
    pub topics: Vec<String>,
    /// What they wrote last, with long numbers hidden. Written by a stranger: read it as that.
    pub said: Vec<String>,
    /// Candidates it might be, with why. A suggestion only.
    pub maybe: Vec<Maybe>,
    pub last_at: Ms,
}
#[derive(Debug, Serialize, JsonSchema)]
pub struct Maybe {
    pub candidate_id: String,
    pub name: String,
    pub why: String,
}
struct Kept {
    id: String,
    label: String,
    thread_id: String,
    state: StrangerState,
    messages: i64,
    topics: Vec<String>,
    last_at: Ms,
}
fn row(r: &Row) -> rusqlite::Result<Kept> {
    Ok(Kept {
        id: r.get("id")?,
        label: r.get("label")?,
        thread_id: r.get("thread_id")?,
        state: enum_col(r, "state")?,
        messages: r.get("messages")?,
        topics: json_col(r, "topics")?,
        last_at: r.get("last_at")?,
    })
}
/// Candidates whose number is known to be wrong, and ones who name themselves.
fn maybe(c: &Connection, ws: &str, said: &[String]) -> Result<Vec<Maybe>> {
    let words = format!(" {} ", text::squash(&said.join(" ")).replace(|c: char| !c.is_alphanumeric(), " "));
    let rows = all(
        c,
        "SELECT c.id, c.name, EXISTS(SELECT 1 FROM careers_flags f WHERE f.candidate_id=c.id AND f.kind='number' AND f.state='open') FROM careers_candidates c WHERE c.workspace_id=? AND c.state!='closed' AND c.name!='Erased' ORDER BY c.name",
        [ws],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, bool>(2)?)),
    )?;
    Ok(rows
        .into_iter()
        .filter_map(|(candidate_id, name, wrong)| {
            let first = text::squash(name.split_whitespace().next().unwrap_or_default());
            let named = first.chars().count() > 2 && words.contains(&format!(" {first} "));
            let why = match (named, wrong) {
                (true, true) => "They use this name, and the number we have is wrong.",
                (true, false) => "They use this name.",
                (false, true) => "The number we have for them is wrong.",
                _ => return None,
            };
            Some(Maybe { candidate_id, name, why: why.into() })
        })
        .collect())
}
async fn conversation(c: &Ctx, thread: &str) -> Result<Value> {
    let c = c.clone().with_actor(Actor::system("careers"));
    need(&c, "inbox.thread", "Reading messages", json!({ "id": thread })).await
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Is {
    /// The unknown sender.
    pub id: String,
    pub candidate_id: String,
}
/// The owner says who it is. From now on that number is the candidate's. The number we had stays
/// blocked if it was, and nothing about what they agreed to changes.
async fn is(c: &Ctx, i: Is) -> Result<candidates::Candidate> {
    heard::owner_only(c, "say who an unknown sender is")?;
    let ws = c.workspace()?.to_string();
    let k = c
        .read(|db| {
            opt(db, "SELECT * FROM careers_strangers WHERE id=? AND workspace_id=?", [&i.id, &ws], row)
        })?
        .ok_or_else(|| Error::not_found("unknown sender", &i.id))?;
    c.read(|db| candidates::editable(db, &ws, &i.candidate_id))?;
    let t = conversation(c, &k.thread_id).await?;
    let last = t["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .rfind(|m| m["direction"] == "in")
        .cloned()
        .unwrap_or_default();
    let phone = t["person"]["identities"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|x| x["id"] == last["identity_id"])
        .and_then(|x| x["address"].as_str())
        .and_then(text::phone)
        .ok_or_else(|| Error::missing("number", "The inbox no longer has the number they wrote from."))?;
    let by = c.actor.to_string();
    c.write(|tx| {
        let who = candidates::editable(tx, &ws, &i.candidate_id)?;
        let source = opt(tx, "SELECT thread_id FROM careers_strangers WHERE workspace_id=? AND id=?", [&ws, &k.id], |r| r.get::<_,String>(0))?;
        if source.as_deref() != Some(&k.thread_id) {
            return Err(Error::not_found("unknown sender", &k.id));
        }
        if who.stage == Stage::Closed {
            return Err(Error::conflict("That case is closed.")
                .recovery("Open it again first, if they want to go on."));
        }
        if stages::tombstoned(tx, &ws, &phone)? {
            return Err(Error::conflict(
                "Somebody with this number asked to be forgotten, so it cannot be used again.",
            ));
        }
        if let Some(other) = opt(
            tx,
            "SELECT name FROM careers_candidates WHERE workspace_id=? AND phone=? AND id!=?",
            [&ws, &phone, &who.id],
            |r| r.get::<_, String>(0),
        )? {
            return Err(Error::conflict(format!("This number already belongs to {other}.")));
        }
        tx.advance::<StrangerMachine>(&k.id, StrangerEvent::Match, Some("the owner said who it is"))?;
        tx.execute(
            "UPDATE careers_strangers SET candidate_id=?, settled_by=? WHERE id=? AND workspace_id=?",
            [&who.id, &by, &k.id, &ws],
        )?;
        tx.execute(
            "UPDATE careers_candidates SET phone=?1, last_wrote_at=?2, last_activity_at=?3 WHERE id=?4 AND workspace_id=?5",
            params![phone, last["sent_at"].as_i64().unwrap_or(k.last_at).min(tx.now), tx.now, who.id, ws],
        )?;
        if who.stage == Stage::Picked {
            // They are only now reached, so the time to answer starts now.
            tx.execute(
                "UPDATE careers_candidates SET deadline_at=?, nudges=0, waiting_on='candidate' WHERE id=? AND workspace_id=?",
                params![tx.now + 48 * HOUR, who.id, ws],
            )?;
        }
        flags::clear(tx, &ws, &who.id, "number", "the owner said which number is theirs")?;
        settled(tx, &ws, &k.id, "the owner said who it is")?;
        crate::db::changed(tx, &ws, "careers_candidates", &who.id, "number")?;
        crate::notices::plan(tx, &ws, &who.id)?;
        candidates::get_in(tx, &ws, &who.id)
    })
}
fn settled(tx: &Tx, ws: &str, id: &str, why: &str) -> Result<()> {
    flags::clear_key(tx, ws, &format!("-:unknown_sender:{id}"), why)
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("careers.strangers", "List people who wrote from an unknown number")
            .describe("Shown as N1, N2 and so on, never by number.")
            .ui_only()
            .for_team(),
        |c: Ctx, _: Empty| async move {
            let ws = c.workspace()?.to_string();
            let rows = c.read(|db| {
                all(db, "SELECT * FROM careers_strangers WHERE workspace_id=? AND state='waiting' ORDER BY last_at DESC LIMIT 100", [&ws], row)
            })?;
            let mut out = vec![];
            for k in rows {
                let said = conversation(&c, &k.thread_id).await.map(|t| inbound::lately(&t, 3)).unwrap_or_default();
                let maybe = c.read(|db| maybe(db, &ws, &said))?;
                out.push(Stranger { id: k.id, label: k.label, thread_id: k.thread_id, state: k.state, messages: k.messages, topics: k.topics, said, maybe, last_at: k.last_at });
            }
            Ok(out)
        },
    );
    s.ops.add(
        Op::write("careers.stranger_is", "Say which candidate an unknown sender is")
            .describe("Only the owner. Their messages then go to this candidate's case.")
            .ui_only(),
        |c: Ctx, i: Is| async move { is(&c, i).await },
    );
    s.ops.add(
        Op::write("careers.stranger_dismiss", "Say that an unknown sender is not a candidate")
            .ui_only()
            .for_team(),
        |c: Ctx, i: ById| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                if opt(
                    tx,
                    "SELECT 1 FROM careers_strangers WHERE workspace_id=? AND id=?",
                    [&ws, &i.id],
                    |_| Ok(()),
                )?
                .is_none()
                {
                    return Err(Error::not_found("unknown sender", &i.id));
                }
                tx.advance::<StrangerMachine>(&i.id, StrangerEvent::Dismiss, Some("not a candidate"))?;
                settled(tx, &ws, &i.id, "not a candidate")?;
                Ok(DONE)
            })
        },
    );
}
