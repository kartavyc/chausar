//! Answering somebody who is not a candidate yet. They hear only answers the owner wrote, and about
//! money only what the owner decided, or that a person will explain it. The answer takes no words of
//! an assistant's own, so there is nothing for it to invent.

use crate::db::{need, opt, setting};
use crate::heard::Heard;
use crate::terms::{self, Term};
use crate::topics::{self, Topic};
use crate::{flags, heard, lint, out, text};
use chausar_kernel::{Actor, Code, Ctx, Empty, Error, Ms, Op, Result, Setup, new_id, rusqlite::params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

const KEY: &str = "faq";
/// One answer the owner approved.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Faq {
    pub id: String,
    pub question: String,
    pub answer: String,
    pub approved_at: Ms,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct FaqSave {
    /// Leave out for a new one.
    pub id: Option<String>,
    pub question: String,
    /// Exactly what people will read. Empty takes the answer away.
    pub answer: String,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct Reply {
    /// Their message.
    pub heard: Heard,
    /// The approved answers that fit what they asked, from `careers.faq`.
    #[serde(default)]
    pub faq_ids: Vec<String>,
}
#[derive(Debug, Serialize, JsonSchema)]
pub struct Replied {
    /// What they were sent.
    pub text: String,
    /// Whether the owner was asked to answer something.
    pub for_the_owner: bool,
}

fn check(c: &chausar_kernel::rusqlite::Connection, ws: &str, t: &str) -> Result<()> {
    let found: Vec<lint::Finding> = lint::promises(t)
        .into_iter()
        .chain(lint::personal_numbers(t))
        .chain(lint::unset_terms(c, ws, None, t)?)
        .collect();
    if lint::blocked(&found) {
        Err(Error::invalid(format!("That answer cannot be used. {}", lint::say(&found))))
    } else {
        Ok(())
    }
}
async fn reply(c: &Ctx, i: Reply) -> Result<Replied> {
    let ws = c.workspace()?.to_string();
    let sys = c.clone().with_actor(Actor::system("careers"));
    let t = need(&sys, "inbox.thread", "Reading messages", json!({ "id": i.heard.thread_id })).await?;
    let m = t["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|m| m["id"] == i.heard.message_id.as_str() && m["direction"] == "in")
        .ok_or_else(|| Error::not_found("message", &i.heard.message_id))?;
    let from = t["person"]["identities"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|x| x["id"] == m["identity_id"])
        .and_then(|x| x["address"].as_str())
        .unwrap_or_default();
    let known = c.read(|db| {
        opt(
            db,
            "SELECT 1 FROM careers_candidates WHERE workspace_id=?1 AND consent_at IS NOT NULL AND (phone=?2 OR lower(email)=lower(?3))",
            params![ws, text::phone(from), text::email(from)],
            |_| Ok(()),
        )
    })?;
    if known.is_some() {
        return Err(Error::conflict("This is one of your candidates, not an enquiry.")
            .recovery("Answer them with careers.write."));
    }
    let all: Vec<Faq> = c.read(|db| setting(db, &ws, KEY))?.unwrap_or_default();
    let mut parts = vec![];
    for id in &i.faq_ids {
        let f = all.iter().find(|f| f.id == *id).ok_or_else(|| Error::not_found("approved answer", id))?;
        // What was decided when the answer was approved may have been taken back since.
        c.read(|db| check(db, &ws, &f.answer))?;
        parts.push(f.answer.clone());
    }
    let topics = topics::of(m["text"].as_str().unwrap_or_default());
    let mut for_the_owner = false;
    for (topic, term) in [(Topic::Price, Term::Price), (Topic::Refund, Term::Refund)] {
        if topics.contains(&topic) {
            let said = terms::say(c, term, None)?.text;
            if !parts.contains(&said) {
                parts.push(said);
            }
            for_the_owner = true;
            c.write(|tx| {
                flags::raise(
                    tx,
                    &ws,
                    None,
                    "money",
                    &format!("said:{}", i.heard.thread_id),
                    &topic.says("Somebody who is not a candidate yet"),
                )
            })?;
        }
    }
    if parts.is_empty() {
        c.write(|tx| {
            flags::raise(tx, &ws, None, "enquiry", &i.heard.thread_id, "Somebody asked something none of your approved answers covers. Answer them in the inbox, or add an answer.")
        })?;
        return Err(Error::new(
            Code::NotAllowedNow,
            "None of the approved answers was chosen, so nothing was sent. The owner was asked.",
        )
        .recovery("Leave it to them."));
    }
    let text = parts.join("\n\n");
    let message = json!({"thread_id": i.heard.thread_id, "text": text, "purpose": "reply", "key": format!("careers:enquiry:{}", i.heard.message_id)});
    out::call_as(c, "", "inbox.send", "Messaging", message).await?;
    Ok(Replied { text, for_the_owner })
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("careers.faq", "Read the approved answers to common questions")
            .describe("The only things that may be said to somebody who is not a candidate yet."),
        |c: Ctx, _: Empty| async move {
            let ws = c.workspace()?;
            Ok(c.read(|db| setting::<Vec<Faq>>(db, ws, KEY))?.unwrap_or_default())
        },
    );
    s.ops.add(
        Op::write("careers.faq_save", "Approve an answer to a common question").ui_only(),
        |c: Ctx, i: FaqSave| async move {
            heard::owner_only(&c, "approve an answer")?;
            let ws = c.workspace()?.to_string();
            if i.question.trim().is_empty() {
                return Err(Error::invalid("Write the question first."));
            }
            c.write(|tx| {
                check(tx, &ws, &i.answer)?;
                let mut all: Vec<Faq> = setting(tx, &ws, KEY)?.unwrap_or_default();
                let id = i.id.clone().unwrap_or_else(|| new_id("faq"));
                let at = all.iter().position(|f| f.id == id);
                if i.answer.trim().is_empty() {
                    all.retain(|f| f.id != id);
                } else {
                    let f = Faq {
                        id,
                        question: i.question.trim().into(),
                        answer: i.answer.trim().into(),
                        approved_at: tx.now,
                    };
                    match at {
                        Some(n) => all[n] = f,
                        None => all.push(f),
                    }
                }
                crate::db::set(tx, &ws, KEY, &serde_json::to_value(&all)?)?;
                Ok(all)
            })
        },
    );
    s.ops.add(
        Op::write("careers.enquiry_reply", "Answer somebody who is not a candidate yet")
            .describe("Sends the approved answers you choose and nothing else. If they asked about money, the owner's sentence is added, or that a team member will explain it, and the owner is told."),
        |c: Ctx, i: Reply| async move { reply(&c, i).await },
    );
}
