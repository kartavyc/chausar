//! What follows from a message, in one transaction: end what it ends, record a stop, count a
//! bounce, or put the question to a person.

use super::classify::{ReplyKind, Verdict};
use super::intent::Reading;
use super::matching::{self, Found};
use super::{ReplyEvent, ReplyMachine, ReplyState, Row, find, get, read_later, tell};
use crate::address::Address;
use crate::sequence::store::{self, Seq, Step};
use crate::sequence::{self, Ended, StepEvent, StepMachine, StepState};
use crate::suppression::{self, SuppressionAdd};
use crate::{consent, limits};
use chausar_kernel::rusqlite::params;
use chausar_kernel::{Code, Error, Result, Tx, enum_str};
use serde_json::json;

const READ_FIRST: &str = "They wrote to you. Read it before this message goes.";

pub fn arrived(tx: &Tx, ws: &str, id: &str, v: &Verdict, text: &str) -> Result<()> {
    if find(tx, ws, id)?.is_none_or(|r| r.state != ReplyState::New) {
        return Ok(());
    }
    tx.execute(
        "UPDATE outreach_replies SET kind=?, why=? WHERE id=?",
        params![enum_str(&v.kind)?, v.why, id],
    )?;
    let r = get(tx, ws, id)?;
    if v.kind == ReplyKind::Bounce {
        return bounce(tx, &r, v, text);
    }
    let found = matching::find(tx, &r)?;
    match v.kind {
        ReplyKind::Stop | ReplyKind::Complaint => refuse(tx, &r, found.one(), text)?,
        ReplyKind::Auto => {
            if let Some(s) = found.one().filter(|s| sequence::is_live(s.state)) {
                if s.stop_on.iter().any(|x| x == "auto_reply") {
                    sequence::end_for(tx, &s.id, Ended::Rule, &v.why, Some(&r.id))?;
                } else if v.left {
                    ask_first(tx, s, "An automatic answer says they are no longer there.")?;
                }
            }
            // A machine never raises a question about which sequence it meant.
            return close(tx, &r, found.one());
        }
        _ => {}
    }
    // Ended just now by the stop itself: nothing left to ask about.
    if let Found::Several(all) = &found {
        let mut open = vec![];
        for s in all {
            if sequence::is_live(store::get(tx, &s.id)?.state) {
                open.push(s.id.clone());
            }
        }
        if !open.is_empty() {
            return unclear(tx, &r, &open);
        }
    }
    if v.kind == ReplyKind::Reply {
        match found.one() {
            Some(s) => sequence::end_for(tx, &s.id, Ended::Reply, "They answered.", Some(&r.id))?,
            None => hold_unsent(tx, &r)?,
        }
    }
    close(tx, &r, found.one())
}

fn unclear(tx: &Tx, r: &Row, open: &[String]) -> Result<()> {
    tx.execute(
        "UPDATE outreach_replies SET candidates=? WHERE id=?",
        params![serde_json::to_string(open)?, r.id],
    )?;
    tx.advance::<ReplyMachine>(&r.id, ReplyEvent::Confuse, Some("it may answer more than one sequence"))?;
    for id in open {
        sequence::refresh(tx, id, None)?;
    }
    tell(tx, r, "unclear", None, json!({ "candidates": open }))
}
fn close(tx: &Tx, r: &Row, s: Option<&Seq>) -> Result<()> {
    tx.execute("UPDATE outreach_replies SET sequence_id=? WHERE id=?", params![s.map(|s| &s.id), r.id])?;
    let e = if r.state == ReplyState::Unclear { ReplyEvent::Resolve } else { ReplyEvent::Handle };
    tx.advance::<ReplyMachine>(&r.id, e, None)?;
    if s.is_some() || matches!(r.kind, ReplyKind::Stop | ReplyKind::Complaint) {
        tell(tx, r, "heard", s, json!({ "why": r.why }))?;
    }
    if r.kind == ReplyKind::Reply && s.is_some() {
        read_later(tx, &r.workspace_id, &r.id)?;
    }
    Ok(())
}

/// Nothing went to them from these yet, so this is no answer to them. But whoever approved them
/// had not seen it.
fn hold_unsent(tx: &Tx, r: &Row) -> Result<()> {
    let Some(key) = &r.match_key else { return Ok(()) };
    for s in store::live_to(tx, &r.workspace_id, key)? {
        if s.created_at <= r.received_at && store::steps(tx, &s.id)?.iter().all(|st| st.sending_at.is_none())
        {
            ask_first(tx, &s, READ_FIRST)?;
        }
    }
    Ok(())
}
/// Park the next message until a person has looked.
fn ask_first(tx: &Tx, s: &Seq, why: &str) -> Result<()> {
    if let Some(st) = store::next(&store::steps(tx, &s.id)?) {
        tx.execute("UPDATE outreach_steps SET problem=? WHERE id=?", params![why, st.id])?;
    }
    sequence::refresh(tx, &s.id, None)
}

/// They want to be left alone. Recorded for whoever wrote, and for the person we had written to
/// when that is a different address.
fn refuse(tx: &Tx, r: &Row, s: Option<&Seq>, text: &str) -> Result<()> {
    let complaint = r.kind == ReplyKind::Complaint;
    let by = if complaint { Ended::Complaint } else { Ended::Stop };
    let mut who: Vec<(String, String, String)> = vec![];
    if let Ok(a) = Address::parse(&r.address, Some(&r.channel)) {
        who.push((r.channel.clone(), a.text(), a.key()));
    }
    if let Some(s) = s.filter(|s| who.iter().all(|w| w.2 != s.match_key)) {
        who.push((s.channel.clone(), s.address.clone(), s.match_key.clone()));
    }
    for (channel, address, key) in &who {
        for q in store::live_to(tx, &r.workspace_id, key)? {
            sequence::end_for(tx, &q.id, by, &r.why, Some(&r.id))?;
        }
        if complaint {
            limits::complained(tx, &r.workspace_id, key)?;
        }
        consent::stopped(tx, &r.workspace_id, channel, address, &r.id, text)?;
        suppression::add(
            tx,
            &r.workspace_id,
            &SuppressionAdd {
                value: address.clone(),
                reason: r.why.clone(),
                source: Some(format!("inbox:{}", r.id)),
                channel: Some(channel.clone()),
            },
        )?;
    }
    if let Some(s) = s {
        sequence::end_for(tx, &s.id, by, &r.why, Some(&r.id))?;
        remember(tx, s, by)?;
    }
    Ok(())
}
/// A sequence that had already ended for a lesser reason: what they said since decides whether
/// another may ever follow.
fn remember(tx: &Tx, s: &Seq, by: Ended) -> Result<()> {
    tx.execute("UPDATE outreach_sequences SET ended_by=? WHERE id=? AND coalesce(ended_by,'') NOT IN ('complaint','stop')", params![enum_str(&by)?, s.id])?;
    Ok(())
}

fn bounce(tx: &Tx, r: &Row, v: &Verdict, text: &str) -> Result<()> {
    if let Some((s, st)) = matching::returned(tx, r, text)? {
        came_back(tx, &s, &st, v.dead, &v.why)?;
        return close(tx, r, Some(&s));
    }
    // The notice does not say which message. It names addresses, and only ones we have written to count.
    for (key, address) in matching::addresses(text) {
        let mut latest: Option<(Seq, Step)> = None;
        for s in store::all_to(tx, &r.workspace_id, &key)? {
            if let Some(st) = matching::last_sent(tx, &s)?
                && latest.as_ref().is_none_or(|(_, l)| l.sending_at < st.sending_at)
            {
                latest = Some((s, st));
            }
        }
        if let Some((s, st)) = latest {
            came_back(tx, &s, &st, v.dead, &v.why)?;
            return close(tx, r, Some(&s));
        }
        if limits::bounced(tx, &r.workspace_id, &key, None)? {
            if v.dead {
                dead(tx, &r.workspace_id, &key, &address, &v.why, Some(&r.id))?;
            }
            break;
        }
    }
    close(tx, r, None)
}

/// One message of ours did not arrive.
pub fn came_back(tx: &Tx, s: &Seq, st: &Step, gone: bool, why: &str) -> Result<()> {
    if !matches!(st.state, StepState::Sent | StepState::Uncertain) {
        return Ok(());
    }
    tx.advance::<StepMachine>(&st.id, StepEvent::Bounce, Some(why))?;
    tx.execute("UPDATE outreach_steps SET problem=? WHERE id=?", params![why, st.id])?;
    limits::bounced(tx, &s.workspace_id, &s.match_key, Some(&st.send_key()))?;
    if gone {
        return dead(tx, &s.workspace_id, &s.match_key, &s.address, why, None);
    }
    let s = store::get(tx, &s.id)?;
    if !sequence::is_live(s.state) {
        return sequence::touch(tx, &s);
    }
    match store::next(&store::steps(tx, &s.id)?) {
        // A follow-up to something they never saw makes no sense without a person saying so.
        Some(_) => ask_first(tx, &s, &format!("The message before this one came back. {why}")),
        None => sequence::end(tx, &s.id, Ended::Bounce, why),
    }
}
/// The address itself does not work: nothing more to it, from anywhere.
fn dead(tx: &Tx, ws: &str, key: &str, address: &str, why: &str, source: Option<&str>) -> Result<()> {
    for q in store::live_to(tx, ws, key)? {
        sequence::end_for(tx, &q.id, Ended::Bounce, why, source)?;
    }
    let source = source.map(|id| format!("inbox:{id}"));
    suppression::add(
        tx,
        ws,
        &SuppressionAdd { value: address.into(), reason: why.into(), source, channel: None },
    )?;
    Ok(())
}

/// A person says which sequence an unclear message belongs to, or that it belongs to none.
pub fn resolve(tx: &Tx, ws: &str, id: &str, sequence: Option<&str>) -> Result<()> {
    let r = get(tx, ws, id)?;
    if r.state != ReplyState::Unclear {
        return Err(Error::new(Code::NotAllowedNow, "This reply is already dealt with."));
    }
    let s = sequence.map(|s| store::get_in(tx, ws, s)).transpose()?;
    if let Some(s) = &s {
        match r.kind {
            ReplyKind::Stop | ReplyKind::Complaint => refuse(tx, &r, Some(s), "")?,
            _ => sequence::end_for(tx, &s.id, Ended::Reply, "They answered.", Some(&r.id))?,
        }
    }
    close(tx, &r, s.as_ref())?;
    for c in &r.candidates {
        sequence::refresh(tx, c, None)?;
    }
    Ok(())
}

/// What an agent made of it. It may add a stop, and nothing else changes.
pub fn understood(tx: &Tx, r: &Row, s: &Seq, read: &Reading, text: &str) -> Result<()> {
    // They were forgotten while it was being read.
    if find(tx, &r.workspace_id, &r.id)?.is_none() {
        return Ok(());
    }
    tx.execute(
        "UPDATE outreach_replies SET reading=?, updated_at=? WHERE id=?",
        params![serde_json::to_string(read)?, tx.now, r.id],
    )?;
    let mut r = r.clone();
    if read.asks_to_stop && r.kind == ReplyKind::Reply {
        (r.kind, r.why) = (ReplyKind::Stop, "They asked not to be contacted, in their own words.".into());
        tx.execute("UPDATE outreach_replies SET kind='stop', why=? WHERE id=?", params![r.why, r.id])?;
        refuse(tx, &r, Some(s), text)?;
    }
    tell(tx, &r, "understood", Some(s), json!({ "intent": read.intent, "summary": read.summary }))
}
