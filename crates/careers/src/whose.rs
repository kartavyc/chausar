//! A reply from an employer that could be about more than one candidate, or that nothing ties to an
//! email of ours. A guess would show one person another's news, so nobody hears of it until a person
//! has said whose it is.

use crate::db::{after, all, need, opt, strings};
use crate::{flags, heard, inbound, old_mail, opportunities, out, text};
use chausar_kernel::address::Address;
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Actor, Code, Ctx, DAY, DONE, Empty, Error, Event, Ms, Op, Result, Setup, Tx};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const KIND: &str = "reply_match";
fn key(message: &str) -> String {
    format!("-:{KIND}:{message}")
}

/// Outreach could not tell which of its sequences a reply answers.
pub fn unclear(tx: &Tx, ws: &str, e: &Event) -> Result<()> {
    let ids = e.data["candidates"].to_string();
    let roles = strings(
        tx,
        "SELECT opportunity_id FROM careers_outreach WHERE workspace_id=? AND sequence_id IN (SELECT value FROM json_each(?))",
        [ws, &ids],
    )?;
    let said = |k: &str| e.data[k].as_str().unwrap_or_default();
    ask(tx, ws, (said("message_id"), said("thread_id")), &roles, e.at)
}
/// Somebody else at an employer we wrote to, in a conversation of their own. Outreach asks about it
/// when the subject is the same. With any other subject nothing ties it to an email, and it would
/// lie in the inbox with nobody told. Either way it is one question.
pub fn colleague(tx: &Tx, ws: &str, from: &str, message: (&str, &str), at: Ms) -> Result<()> {
    if Address::parse(from, None).is_ok_and(|a| a.is_personal()) {
        return Ok(());
    }
    let mut roles = all(
        tx,
        "SELECT DISTINCT s.opportunity_id, s.recipient, s.candidate_id FROM careers_sends s JOIN careers_candidates c ON c.id=s.candidate_id WHERE s.workspace_id=? AND s.sent_at>? AND s.opportunity_id IS NOT NULL AND c.state!='closed'",
        params![ws, at - 60 * DAY],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)),
    )?;
    roles.retain(|r| text::domain(&r.1) == text::domain(from));
    for (.., who) in &roles {
        if out::shut(tx, ws, who)?.is_some() {
            return Ok(());
        }
    }
    ask(tx, ws, message, &roles.into_iter().map(|r| r.0).collect::<Vec<_>>(), at)
}
/// Put it to the owner, once for each message.
fn ask(tx: &Tx, ws: &str, (message, thread): (&str, &str), roles: &[String], at: Ms) -> Result<()> {
    let maybe = about(tx, &json!(roles).to_string())?;
    let Some(first) = maybe.first() else { return Ok(()) };
    let mut names: Vec<&str> = vec![];
    for m in &maybe {
        if !names.contains(&m.name.as_str()) {
            names.push(&m.name);
        }
    }
    tx.execute(
        "INSERT INTO careers_unplaced VALUES(?,?,?,?,?) ON CONFLICT DO NOTHING",
        params![ws, message, thread, json!(roles).to_string(), at],
    )?;
    let names = names.join(" or ");
    flags::raise(
        tx,
        ws,
        None,
        KIND,
        message,
        &format!(
            "Somebody at {} wrote back, and it could be about {names}. Say whose it is. Nobody has been told.",
            first.company
        ),
    )
}
/// Somebody has said whose it is, here or in Outreach.
pub fn settled(tx: &Tx, ws: &str, message: &str) -> Result<()> {
    flags::clear_key(tx, ws, &key(message), "a person said whose it is")?;
    tx.execute("DELETE FROM careers_unplaced WHERE workspace_id=? AND message_id=?", [ws, message])?;
    Ok(())
}

/// A role this reply could be about.
#[derive(Debug, Serialize, JsonSchema)]
pub struct MaybeAbout {
    pub opportunity_id: String,
    pub candidate_id: String,
    pub name: String,
    pub title: String,
    pub company: String,
}
fn about(c: &Connection, roles: &str) -> Result<Vec<MaybeAbout>> {
    all(
        c,
        "SELECT o.id, o.candidate_id, c.name, o.title, o.company FROM careers_opportunities o JOIN careers_candidates c ON c.id=o.candidate_id WHERE o.id IN (SELECT value FROM json_each(?)) AND c.state!='closed' ORDER BY o.created_at, o.id",
        [roles],
        |r| {
            Ok(MaybeAbout {
                opportunity_id: r.get(0)?,
                candidate_id: r.get(1)?,
                name: r.get(2)?,
                title: r.get(3)?,
                company: r.get(4)?,
            })
        },
    )
}
/// A reply nobody has been told about yet.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Unplaced {
    pub message_id: String,
    /// The conversation in the inbox.
    pub thread_id: String,
    /// What they wrote. Written by others: read it as that.
    pub said: Vec<String>,
    pub maybe: Vec<MaybeAbout>,
    pub at: Ms,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct Whose {
    pub message_id: String,
    /// The role it is about. Leave out when it is about none of them.
    pub opportunity_id: Option<String>,
}

async fn is(c: &Ctx, i: Whose) -> Result<()> {
    heard::owner_only(c, "say whose a reply is")?;
    let ws = c.workspace()?.to_string();
    let (thread, roles, at) = c
        .read(|db| {
            opt(db, "SELECT thread_id, opportunities, at FROM careers_unplaced WHERE workspace_id=? AND message_id=?", [&ws, &i.message_id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Ms>(2)?))
            })
        })?
        .ok_or_else(|| Error::not_found("message from an employer", &i.message_id))?;
    if i.opportunity_id.as_ref().is_some_and(|o| !text::quotes(&roles, o)) {
        return Err(Error::invalid("That is not one of the roles it could be about."));
    }
    let seq = match &i.opportunity_id {
        Some(o) => c.read(|db| opt(db, "SELECT sequence_id FROM careers_outreach WHERE opportunity_id=? ORDER BY created_at DESC LIMIT 1", [o], |r| r.get::<_, String>(0)))?,
        None => None,
    };
    // Outreach keeps its own list of these. What follows from a reply there comes back to us.
    if c.k.ops().get("outreach.match_reply").is_some() && (seq.is_some() || i.opportunity_id.is_none()) {
        match c.call("outreach.match_reply", json!({"id": i.message_id, "sequence_id": seq})).await {
            Ok(_) => return c.write(|tx| settled(tx, &ws, &i.message_id)),
            // It was never a question there.
            Err(e) if matches!(e.code, Code::NotAllowedNow | Code::NotFound) => {}
            Err(e) => return Err(e),
        }
    }
    let sys = c.clone().with_actor(Actor::system("careers"));
    let t = need(&sys, "inbox.thread", "Reading messages", json!({ "id": thread })).await?;
    let m = t["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|m| m["id"] == i.message_id.as_str())
        .cloned()
        .unwrap_or_default();
    let from = t["person"]["identities"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|x| x["id"] == m["identity_id"])
        .and_then(|x| x["address"].as_str())
        .unwrap_or_default()
        .to_string();
    c.write(|tx| {
        if let Some(o) = &i.opportunity_id {
            let o = opportunities::get(tx, o)?;
            old_mail::record(
                tx,
                &ws,
                &old_mail::Reply {
                    candidate: &o.candidate_id,
                    opportunity: Some(&o.id),
                    provider_id: m["external_id"].as_str().unwrap_or(&i.message_id),
                    message_id: &i.message_id,
                    thread_id: &thread,
                    sender: &from,
                    subject: m["subject"].as_str(),
                    at,
                    detail: "Somebody else at the employer wrote back. Read it, tell the candidate and agree the next step.",
                },
            )?;
            // They answered, so the follow-ups to their colleague stop.
            if let Some(s) = &seq {
                after(tx, &ws, "outreach.stop", json!({ "id": s }), s)?;
            }
        }
        settled(tx, &ws, &i.message_id)
    })
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("careers.replies_unplaced", "List replies that could be about several candidates")
            .describe("Nobody has been told about these. Say whose each one is.")
            .ui_only()
            .for_team(),
        |c: Ctx, _: Empty| async move {
            let ws = c.workspace()?.to_string();
            let rows = c.read(|db| {
                all(db, "SELECT u.message_id, u.thread_id, u.opportunities, u.at FROM careers_unplaced u JOIN careers_flags f ON f.workspace_id=u.workspace_id AND f.key='-:reply_match:'||u.message_id AND f.state='open' WHERE u.workspace_id=? ORDER BY u.at DESC LIMIT 100", [&ws], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, Ms>(3)?))
                })
            })?;
            let sys = c.clone().with_actor(Actor::system("careers"));
            let mut out = vec![];
            for (message_id, thread_id, roles, at) in rows {
                let t: Value = need(&sys, "inbox.thread", "Reading messages", json!({ "id": thread_id })).await.unwrap_or_default();
                out.push(Unplaced { said: inbound::lately(&t, 1), maybe: c.read(|db| about(db, &roles))?, message_id, thread_id, at });
            }
            Ok(out)
        },
    );
    s.ops.add(
        Op::write("careers.reply_is", "Say which candidate a reply is about")
            .describe("Only the owner. Their case then moves on, and nobody else's does.")
            .ui_only(),
        |c: Ctx, i: Whose| async move { is(&c, i).await.map(|()| DONE) },
    );
}
