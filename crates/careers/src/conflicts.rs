//! An employer asks for one thing and the candidate said another. Nobody here picks one: the
//! candidate sees both, word for word, and says which to go by. Until then nothing is written for
//! that role, by anybody.

use crate::db::{need, opt};
use crate::heard::{self, Heard};
use crate::{access, flags, messages, opportunities, text};
use chausar_kernel::address::Address;
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Actor, Code, Ctx, Error, Op, Result, Setup, Writing};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

pub const KIND: &str = "conflict";

/// The question about this role that nobody has answered yet.
fn open(c: &Connection, opportunity: &str) -> Result<bool> {
    let sql = "SELECT 1 FROM careers_questions WHERE kind='conflict' AND state='open' AND json_extract(data,'$.opportunity_id')=?";
    Ok(opt(c, sql, [opportunity], |_| Ok(()))?.is_some())
}
/// Refuse work on a role while its question is open.
pub fn clear_of(c: &Connection, opportunity: &str) -> Result<()> {
    if !open(c, opportunity)? {
        return Ok(());
    }
    Err(Error::new(Code::NotAllowedNow, "The employer and the candidate said different things about this role, and the candidate has not said which to go by.")
        .recovery("Wait for their answer. It is on their page, and in their to-dos once they have given it."))
}
/// The last look before a message leaves, for anybody who writes to that employer by another road.
pub fn leave_alone(c: &Connection, ws: &str, m: &Writing) -> Result<Option<String>> {
    let sql = "SELECT o.id, o.candidate_id, o.contact_email, o.company FROM careers_questions q JOIN careers_opportunities o ON o.id=json_extract(q.data,'$.opportunity_id') WHERE q.workspace_id=? AND q.kind='conflict' AND q.state='open'";
    let rows: Vec<(String, String, Option<String>, String)> =
        crate::db::all(c, sql, [ws], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
    let key = m.to.key();
    for (id, who, contact, company) in rows {
        let about = match m.about {
            Some(("opportunity", x)) => x == id,
            // The same person at the employer can hear from somebody else.
            Some(("candidate", x)) if crate::project::named(c, ws, x)? != who => continue,
            _ => false,
        };
        let to = contact.and_then(|a| Address::parse(&a, None).ok()).is_some_and(|a| a.key() == key);
        if about || to {
            return Ok(Some(format!(
                "{company} and the candidate said different things, and the candidate has not said which to go by. Nothing is written to {company} until they do."
            )));
        }
    }
    Ok(None)
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Raise {
    pub opportunity_id: String,
    /// The employer's message.
    pub their_message: Heard,
    /// What the employer asks for, word for word.
    pub their_words: String,
    /// The candidate's message.
    pub heard: Heard,
    /// What the candidate said, word for word.
    pub words: String,
}
/// Make sure the employer really wrote this.
async fn employer_said(c: &Ctx, o: &opportunities::Opportunity, i: &Raise) -> Result<()> {
    let sys = c.clone().with_actor(Actor::system("careers"));
    let t =
        need(&sys, "inbox.thread", "Reading messages", json!({ "id": i.their_message.thread_id })).await?;
    let find = |list: &Value, k: &str, v: &Value| {
        list.as_array().into_iter().flatten().find(|x| x[k] == *v).cloned()
    };
    let m = find(&t["messages"], "id", &json!(i.their_message.message_id))
        .filter(|m| m["direction"] == "in")
        .unwrap_or_default();
    let from = find(&t["person"]["identities"], "id", &m["identity_id"])
        .and_then(|x| x["address"].as_str().and_then(text::email))
        .unwrap_or_default();
    let known: Vec<String> = c.read(|db| {
        crate::db::strings(
            db,
            "SELECT recipient FROM careers_outreach WHERE opportunity_id=?1 UNION SELECT sender FROM careers_replies WHERE opportunity_id=?1 UNION SELECT contact_email FROM careers_opportunities WHERE id=?1 AND contact_email IS NOT NULL",
            [&o.id],
        )
    })?;
    let theirs = known.iter().any(|k| {
        k.eq_ignore_ascii_case(&from) || (!from.is_empty() && text::domain(k) == text::domain(&from))
    });
    if theirs && text::quotes(m["text"].as_str().unwrap_or_default(), &i.their_words) {
        return Ok(());
    }
    Err(Error::new(Code::Denied, format!("Those words are not in a message from {}.", o.company))
        .recovery("Quote the message word for word, with its thread_id and message_id."))
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("careers.conflict_ask", "Ask a candidate which of two things to go by")
            .describe("When an employer asks for one thing and the candidate said another. Both are quoted from their own messages and the candidate is asked. Never pick one yourself: until they answer, nothing can be written for this role."),
        |c: Ctx, i: Raise| async move {
            let o = c.read(|db| opportunities::get_in(db, c.workspace()?, &i.opportunity_id))?;
            access::check(&c, &o.candidate_id, "careers.conflict_ask")?;
            employer_said(&c, &o, &i).await?;
            heard::verify(&c, &o.candidate_id, &i.words, &i.heard).await?;
            let ws = c.workspace()?.to_string();
            let (theirs, yours) = (text::clip(&i.their_words, 300), text::clip(&i.words, 300));
            c.write(|tx| {
                flags::ask(
                    tx,
                    &ws,
                    &o.candidate_id,
                    (KIND, &format!("conflict:{}", o.id)),
                    &format!("{} and you said different things about {}. Which should we go by?", o.company, o.title),
                    &["Do what they ask", "Tell them what I said", "Neither, I will explain"],
                    json!({"opportunity_id": o.id, "facts": [format!("{} wrote: \"{theirs}\"", o.company), format!("You wrote: \"{yours}\"")]}),
                )?;
                messages::tell(tx, &ws, &o.candidate_id, "question", json!({}), &format!("question:{}:{}", o.id, i.heard.message_id), &c.actor)?;
                Ok(flags::open_questions(tx, &o.candidate_id)?.into_iter().find(|q| q.kind == KIND && q.data["opportunity_id"] == json!(o.id)))
            })
        },
    );
}
