//! Whose word it is, and on whose authority a later step runs.
//!
//! A yes, an agreement or a confirmed fact has to come from the candidate: typed on their own page,
//! read here from a message they sent, or recorded by the owner. An assistant that repeats their
//! words proves nothing, however much it is otherwise allowed to do.

use crate::db::need;
use crate::{candidates, text};
use chausar_connect::inbox::direct_email::{self, DirectReply, SenderAuthentication};
use chausar_kernel::address::Address;
use chausar_kernel::{Actor, Autonomy, Code, Ctx, Error, Ms, Reach, Result};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

/// The message in the inbox where the candidate wrote it.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct Heard {
    pub thread_id: String,
    pub message_id: String,
}
/// Read in the inbox, in a message that came from the candidate's own number or address.
#[derive(Debug, Clone)]
pub struct Proof {
    pub message_id: String,
    /// The whole message: a few words out of it can say the opposite.
    pub text: String,
    pub at: Ms,
    pub email: Option<Address>,
}

/// For employer consent, a verified sender alone proves too little. Keep the exact direct
/// parent from the mailbox as well as the candidate's whole message.
pub(crate) fn employer_reply(
    authentication: &SenderAuthentication,
    tx: &chausar_kernel::Tx,
    ws: &str,
    candidate: &str,
    heard: &Heard,
) -> Result<Option<DirectReply>> {
    let candidate = candidates::get(tx, candidate)?;
    let Some(email) = candidate.email else { return Ok(None) };
    direct_email::reply(authentication, tx, ws, &heard.thread_id, &heard.message_id, &email, tx.now)
}

pub fn is_person(a: &Actor) -> bool {
    matches!(a, Actor::Owner | Actor::Person { .. })
}
/// For the steps of moving a service over. The yes of somebody who helps out is not enough.
pub fn owner_only(c: &Ctx, what: &str) -> Result<()> {
    match c.actor {
        Actor::Owner => Ok(()),
        _ => Err(Error::new(Code::Denied, format!("Only the owner can {what}."))
            .recovery("Ask them to do it on their own screen.")),
    }
}
/// Whether a name kept with a record is an assistant's or a workflow's.
pub fn is_helper(by: &str) -> bool {
    by.starts_with("agent:") || by.starts_with("workflow:")
}
/// Who a later step runs as: never more than the least of everyone who had a hand in it.
///
/// One assistant or workflow keeps its own permissions and the level of the run it was in. Two of
/// them, or one that is known only by name, can no longer be told apart from the freer of the two,
/// so whatever they caused is asked about.
pub fn least(by: &[Actor]) -> Actor {
    let mut helpers: Vec<&Actor> = by.iter().filter(|a| is_helper(&a.to_string())).collect();
    helpers.dedup();
    match helpers[..] {
        [] => Actor::system("careers"),
        [one] => one.clone(),
        _ => limited(helpers.iter().map(|a| a.to_string())),
    }
}
/// Something Chausar would do by itself, but with words in it that others wrote: the owner is shown
/// exactly what it is, and it happens if they say yes.
pub fn asked() -> Actor {
    limited(std::iter::empty())
}
/// Whether an assistant is behind this call, itself or through a workflow it shaped.
pub fn assisted(a: &Actor) -> bool {
    matches!(a, Actor::Agent { .. }) || a.reach().is_some_and(|r| !r.agents.is_empty())
}
/// The same from a name in a record, where the run it was in is not known.
pub fn named(by: &str) -> Actor {
    if is_helper(by) { limited(std::iter::once(by.to_string())) } else { Actor::system("careers") }
}
/// Asks about everything, and keeps to the rules about every agent named.
fn limited(by: impl Iterator<Item = String>) -> Actor {
    let by: Vec<String> = by.collect();
    let of = |kind: &'static str| by.iter().filter_map(move |b| b.strip_prefix(kind)).map(str::to_string);
    Actor::Workflow {
        workflow_id: of("workflow:").next().unwrap_or_else(|| "careers".into()),
        run_id: String::new(),
        step: None,
        reach: Some(Reach {
            autonomy: Autonomy::Suggest,
            agents: of("agent:").collect(),
            tools: None,
            author: by.iter().find(|b| b.starts_with("agent:")).cloned(),
        }),
    }
}

fn nobodys_word() -> Error {
    Error::new(Code::Denied, "Only the candidate can say this, and there is no message of theirs to show it.")
        .recovery(
            "Give the thread_id and message_id of the message they sent, or ask the owner to record it.",
        )
}
/// Find the message and make sure the candidate sent it with these words in it.
pub async fn verify(c: &Ctx, candidate: &str, words: &str, h: &Heard) -> Result<Proof> {
    let who = c.read(|db| candidates::get(db, candidate))?;
    verify_for(c, &who, words, h).await
}

async fn verify_for(c: &Ctx, who: &candidates::Candidate, words: &str, h: &Heard) -> Result<Proof> {
    let sys = c.clone().with_actor(Actor::system("careers"));
    let t = need(&sys, "inbox.thread", "Reading messages", json!({ "id": h.thread_id })).await?;
    let m = t["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|m| m["id"] == h.message_id.as_str() && m["direction"] == "in")
        .ok_or_else(nobodys_word)?;
    let from = t["person"]["identities"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|i| i["id"].is_string() && i["id"] == m["identity_id"])
        .and_then(|i| i["address"].as_str())
        .unwrap_or_default();
    let whole = m["text"].as_str().unwrap_or_default();
    let at = m["sent_at"].as_i64().unwrap_or(c.k.now()).min(c.k.now());
    let received_at = m["received_at"].as_i64().unwrap_or(at);
    let email = Address::parse(from, Some("email")).ok();
    let theirs = match &email {
        Some(from) => {
            let ws = c.workspace()?;
            let confirmed = c.read(|db| crate::service_email::for_candidate(db, ws, &who.id))?;
            who.email.as_deref().and_then(|e| Address::parse(e, Some("email")).ok()).as_ref() == Some(from)
                && confirmed.is_none_or(|current| current.address == *from && received_at >= current.at)
        }
        None => !from.contains('@') && text::phone(from).is_some_and(|p| who.phone.as_deref() == Some(&p)),
    };
    if !theirs || !text::quotes(whole, words) {
        return Err(nobodys_word());
    }
    Ok(Proof { message_id: h.message_id.clone(), text: whole.into(), at, email })
}
/// For an answer. A person's word is enough. An assistant or workflow has to show the message, and
/// the answer is all of it.
pub async fn require(c: &Ctx, candidate: &str, words: &str, h: Option<&Heard>) -> Result<Option<Proof>> {
    let who = c.read(|db| candidates::get(db, candidate))?;
    require_for(c, &who, words, h).await
}

pub(super) async fn require_for(
    c: &Ctx,
    who: &candidates::Candidate,
    words: &str,
    h: Option<&Heard>,
) -> Result<Option<Proof>> {
    match h {
        Some(h) => {
            let p = verify_for(c, who, words, h).await?;
            if text::squash(&p.text) != text::squash(words) {
                return Err(Error::invalid("That is only part of what they wrote.")
                    .recovery("Pass their whole message, word for word."));
            }
            Ok(Some(p))
        }
        None if is_helper(&c.actor.to_string()) => Err(nobodys_word()),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn agent(id: &str, run: &str) -> Actor {
        Actor::Agent { agent_id: id.into(), run_id: run.into() }
    }
    fn level(a: &Actor) -> Option<Autonomy> {
        a.reach().map(|r| r.autonomy)
    }
    #[test]
    fn a_later_step_never_has_more_authority_than_whoever_caused_it() {
        assert_eq!(least(&[Actor::Owner, Actor::system("x")]), Actor::system("careers"));
        // The run is kept: it may have been given less freedom than the agent usually has.
        assert_eq!(least(&[Actor::Owner, agent("a", "r1")]), agent("a", "r1"));
        assert_eq!(least(&[agent("a", "r1"), agent("a", "r1")]), agent("a", "r1"));
        for mixed in [
            least(&[agent("a", "r1"), agent("b", "r2")]),
            least(&[agent("b", "r2"), Actor::Owner, agent("a", "r1")]),
            least(&[agent("a", "r1"), agent("a", "r2")]),
            named("agent:a"),
            named("workflow:w"),
        ] {
            assert_eq!(level(&mixed), Some(Autonomy::Suggest), "{mixed:?}");
        }
        let both = least(&[agent("a", "r1"), agent("b", "r2")]);
        assert_eq!(both.reach().unwrap().agents, ["a", "b"], "rules about either still hold");
        assert_eq!(level(&asked()), Some(Autonomy::Suggest));
        assert_eq!(named("owner"), Actor::system("careers"));
        assert_eq!(named("candidate:c1"), Actor::system("careers"));
    }
}
