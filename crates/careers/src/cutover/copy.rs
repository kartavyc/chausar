//! After a copy of the data was put back: a backup brought back, or the file put back by hand.
//!
//! The kernel notices it (`mark.rs`), holds every workspace asleep and keeps a record of it
//! (`engine.put_back.last`, never removed). It also puts the move's own tables back as they were at
//! its mark, when it can. What only the move knows is here: which service looks after each person
//! is never concluded from data that may be old. Until the owner says which service is at work, with
//! what this Chausar knows of both beside the question, nobody is served from here. Saying "Chausar"
//! keeps the door shut for every person the old service still looks after, when it can be asked;
//! when it cannot, that is said and the answer is recorded as the owner's word. What may have left
//! between the copy and now is never sent again: it is stopped and listed as "may have been sent".

use crate::db::{all, opt, strings};
use crate::import::Old;
use crate::machines::{ApplicationEvent, ApplicationMachine};
use crate::{flags, heard};
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Code, Ctx, Error, Ms, NewEvent, Op, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;

const KEY: &str = "after_copy";
/// Kept by the kernel on every put back and never removed (`chausar_kernel::mark::last_put_back`).
const LAST: &str = "engine.put_back.last";
pub const ASK: &str = "This data was put back from a copy. Say which service looks after people now, in Moving over, before anything is sent from here.";
const OLD_AT_WORK: &str =
    "You said the old service is at work since the copy was put back, so nothing is sent from here.";
const OLD_HAS_THEM: &str = "The old service still looks after this person, so nothing is sent from here.";
const MAYBE: &str = "may have been sent before the copy was put back";

/// The put back as the kernel recorded it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PutBack {
    /// behind, other or no_mark.
    pub why: String,
    /// The newest change in the data that was put back.
    pub data_from: Option<Ms>,
    pub noticed_at: Ms,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Service {
    Chausar,
    Old,
}
/// Something that was waiting to leave in the copy. It may have left after the copy was made; it is
/// stopped and never sent again from here.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Maybe {
    /// application or email.
    pub kind: String,
    pub id: String,
    pub candidate_id: String,
    pub candidate_name: String,
    pub what: String,
}
/// The owner's answer, for the put back it answers.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Settled {
    pub noticed_at: Ms,
    pub service: Service,
    pub at: Ms,
    pub by: String,
    /// Whether the old service was asked (a fresh copy of it was read), or only the owner's word counts.
    pub asked_old: bool,
    pub receipt: String,
    /// People the old service still looks after: nothing is sent from here for them.
    pub kept_shut: Vec<String>,
    pub maybe_sent: Vec<Maybe>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Person {
    pub candidate_id: String,
    pub name: String,
    /// Turned on here according to the data (which may be old).
    pub on_here: bool,
    /// The last message that left from here for them, according to the data.
    pub last_from_here: Option<Ms>,
    /// From the old service's fresh copy, if one was read: whether it has them paused.
    pub old_paused: Option<bool>,
    /// The last sign of work for them in the old service's copy.
    pub old_last_work: Option<Ms>,
    /// Paused over there and not served from here: nobody looks after them.
    pub served_by_nobody: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct OldLook {
    pub asked: bool,
    /// Why it could not be asked, if it could not.
    pub why_not: Option<String>,
    pub last_work: Option<Ms>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AfterCopy {
    pub put_back: Option<PutBack>,
    /// A put back nobody has answered: nothing is sent from here.
    pub question_open: bool,
    pub settled: Option<Settled>,
    /// Where the move stands in the data, as it is now.
    pub move_state: Option<String>,
    pub people: Vec<Person>,
    pub old: OldLook,
    pub may_have_been_sent: Vec<Maybe>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Look {
    /// A folder with fresh copies of the old service's databases, read only, to ask it.
    #[serde(default)]
    pub folder: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Answer {
    pub service: Service,
    /// Fresh copies of the old service's databases. Without them, "chausar" is the owner's word alone.
    #[serde(default)]
    pub folder: Option<String>,
}

pub fn last(c: &Connection) -> Result<Option<PutBack>> {
    let v: Option<String> = opt(c, "SELECT value FROM settings WHERE key=?", [LAST], |r| r.get(0))?;
    // A record that cannot be read still says a copy was put back: the door stays shut until answered.
    Ok(v.map(|v| {
        serde_json::from_str(&v).unwrap_or_else(|_| {
            let raw: serde_json::Value = serde_json::from_str(&v).unwrap_or_default();
            PutBack {
                why: "unreadable".into(),
                data_from: None,
                noticed_at: raw["noticed_at"].as_i64().unwrap_or(0),
            }
        })
    }))
}
/// Whether this workspace ever had anything to do with the old service.
fn involved(c: &Connection, ws: &str) -> Result<bool> {
    Ok(opt(
        c,
        "SELECT 1 WHERE EXISTS(SELECT 1 FROM careers_cutovers WHERE workspace_id=?1) OR EXISTS(SELECT 1 FROM careers_imports WHERE workspace_id=?1) OR EXISTS(SELECT 1 FROM careers_shadows WHERE workspace_id=?1)",
        [ws],
        |_| Ok(()),
    )?
    .is_some())
}
fn settled(c: &Connection, ws: &str) -> Result<Option<Settled>> {
    crate::db::setting(c, ws, KEY)
}
/// A put back that touches the move and that nobody has answered yet.
pub fn unsettled(c: &Connection, ws: &str) -> Result<bool> {
    let Some(p) = last(c)? else { return Ok(false) };
    if !involved(c, ws)? {
        return Ok(false);
    }
    Ok(settled(c, ws)?.is_none_or(|s| s.noticed_at < p.noticed_at))
}
/// Why the door stays shut for this person (or, with "", for somebody) after the answer.
pub fn kept_shut(c: &Connection, ws: &str, candidate: &str) -> Result<Option<&'static str>> {
    let Some(p) = last(c)? else { return Ok(None) };
    let Some(s) = settled(c, ws)?.filter(|s| s.noticed_at >= p.noticed_at) else { return Ok(None) };
    Ok(match s.service {
        Service::Old => Some(OLD_AT_WORK),
        Service::Chausar if candidate.is_empty() && !s.kept_shut.is_empty() => Some(OLD_HAS_THEM),
        Service::Chausar if s.kept_shut.iter().any(|k| k == candidate) => Some(OLD_HAS_THEM),
        Service::Chausar => None,
    })
}

type MemberRow = (String, String, Option<String>, bool, Option<Ms>);
type OldActivity = BTreeMap<String, (bool, Option<Ms>)>;

/// Everybody the move is about: brought in from the old service, or turned on here.
fn people(c: &Connection, ws: &str) -> Result<Vec<MemberRow>> {
    all(
        c,
        "SELECT k.id, k.name, (SELECT key FROM careers_import_rows r WHERE r.workspace_id=k.workspace_id AND r.source='case.members' AND r.entity_id=k.id LIMIT 1),
                EXISTS(SELECT 1 FROM careers_enabled e WHERE e.workspace_id=k.workspace_id AND e.candidate_id=k.id),
                (SELECT max(sent_at) FROM careers_sends s WHERE s.candidate_id=k.id AND s.origin='chausar')
         FROM careers_candidates k WHERE k.workspace_id=?1 AND k.name!='Erased'
           AND (k.id IN (SELECT entity_id FROM careers_import_rows WHERE workspace_id=?1 AND source='case.members')
                OR k.id IN (SELECT candidate_id FROM careers_enabled WHERE workspace_id=?1))
         ORDER BY k.created_at, k.id",
        [ws],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    )
}
/// What the old service's fresh copy says of each member: paused, and its last sign of work.
fn old_side(folder: &str) -> Result<(OldActivity, Option<Ms>)> {
    let old = Old::open(folder)?;
    let mut by: BTreeMap<String, (bool, Option<Ms>)> = BTreeMap::new();
    for m in old.rows("case.members")? {
        let paused =
            m.int("paused").unwrap_or(0) != 0 || m.say("stage") == "closed" || m.at("opted_out_at").is_some();
        by.insert(m.key.clone(), (paused, m.at("last_activity_at").or(m.at("updated_at"))));
    }
    for m in old.rows("outbox.members")? {
        if m.int("paused").unwrap_or(0) != 0 {
            by.entry(m.key.clone()).or_insert((true, None)).0 = true;
        }
    }
    let mut newest = by.values().filter_map(|v| v.1).max();
    for d in old.rows("outbox.drafts")? {
        let at = d.at("sent_at");
        newest = newest.max(at);
        if let Some(e) = by.get_mut(&d.say("member_ref")) {
            e.1 = e.1.max(at);
        }
    }
    Ok((by, newest))
}
/// What was waiting to leave in this copy and may have left since.
async fn waiting(c: &Ctx, ws: &str) -> Result<Vec<Maybe>> {
    let mut out: Vec<Maybe> = c.read(|db| {
        all(
            db,
            "SELECT a.id, a.candidate_id, k.name, o.title || ' at ' || o.company FROM careers_applications a
               JOIN careers_candidates k ON k.id=a.candidate_id JOIN careers_opportunities o ON o.id=a.opportunity_id
              WHERE a.workspace_id=? AND a.state IN ('approved','submitting') ORDER BY a.created_at, a.id",
            [ws],
            |r| {
                Ok(Maybe {
                    kind: "application".into(),
                    id: r.get(0)?,
                    candidate_id: r.get(1)?,
                    candidate_name: r.get(2)?,
                    what: format!("The application for {}", r.get::<_, String>(3)?),
                })
            },
        )
    })?;
    let open: Vec<(String, String, String, String)> = c.read(|db| {
        all(
            db,
            "SELECT o.sequence_id, o.candidate_id, k.name, o.recipient FROM careers_outreach o JOIN careers_candidates k ON k.id=o.candidate_id
              WHERE o.workspace_id=? AND o.ended_at IS NULL ORDER BY o.created_at",
            [ws],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
    })?;
    // Waking the workspace takes back every yes the copy held (outreach asks for a new one), so a
    // message approved in the copy is a draft again by now: it may still have left before.
    let since = c.read(last)?.map_or(0, |p| p.data_from.unwrap_or(p.noticed_at));
    let voided: Vec<String> = c.read(|db| {
        strings(
            db,
            "SELECT DISTINCT t.sequence_id FROM events e JOIN outreach_steps t ON t.id=e.entity_id
              WHERE e.workspace_id=?1 AND e.topic='outreach_steps' AND json_extract(e.data,'$.event')='void' AND json_extract(e.data,'$.from')='approved' AND e.at>=?2",
            chausar_kernel::rusqlite::params![ws, since],
        )
    })?;
    for (seq, candidate, name, to) in open {
        let Ok(s) = crate::db::need(c, "outreach.get", "Outreach", json!({ "id": seq })).await else {
            continue;
        };
        let going = voided.contains(&seq)
            || s["steps"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|st| matches!(st["state"].as_str(), Some("approved" | "sending")));
        if going && s["state"].as_str().is_none_or(|x| !matches!(x, "stopped" | "finished" | "ended")) {
            out.push(Maybe {
                kind: "email".into(),
                id: seq,
                candidate_id: candidate,
                candidate_name: name,
                what: format!("An approved email to {to}"),
            });
        }
    }
    Ok(out)
}

async fn look(c: &Ctx, folder: Option<&str>) -> Result<AfterCopy> {
    let ws = c.workspace()?.to_string();
    let (put_back, open, done, state, folks) = c.read(|db| {
        let p = last(db)?;
        let s = settled(db, &ws)?.filter(|s| p.as_ref().is_some_and(|p| s.noticed_at >= p.noticed_at));
        Ok((p, unsettled(db, &ws)?, s, crate::out::moving(db, &ws)?.map(|m| m.1), people(db, &ws)?))
    })?;
    let (old, by) = match folder {
        None => (
            OldLook {
                asked: false,
                why_not: Some("No fresh copy of the old service was named, so it was not asked.".into()),
                last_work: None,
            },
            None,
        ),
        Some(f) => match old_side(f) {
            Ok((by, newest)) => (OldLook { asked: true, why_not: None, last_work: newest }, Some(by)),
            Err(e) => (
                OldLook {
                    asked: false,
                    why_not: Some(format!("The old service could not be read: {}", e.message)),
                    last_work: None,
                },
                None,
            ),
        },
    };
    let live = matches!(state.as_deref(), Some("live" | "finished"));
    let people = folks
        .into_iter()
        .map(|(id, name, member, enabled, last_from_here)| {
            let there = member.as_ref().and_then(|m| by.as_ref().and_then(|b| b.get(m)));
            let on_here = (live || enabled) && !open;
            let on_here = on_here
                && done.as_ref().is_none_or(|s| s.service == Service::Chausar && !s.kept_shut.contains(&id));
            Person {
                served_by_nobody: there.is_some_and(|t| t.0) && !on_here,
                candidate_id: id,
                name,
                on_here: live || enabled,
                last_from_here,
                old_paused: there.map(|t| t.0),
                old_last_work: there.and_then(|t| t.1),
            }
        })
        .collect();
    let may_have_been_sent = match &done {
        Some(s) => s.maybe_sent.clone(),
        None if open => waiting(c, &ws).await?,
        None => vec![],
    };
    Ok(AfterCopy {
        put_back,
        question_open: open,
        settled: done,
        move_state: state,
        people,
        old,
        may_have_been_sent,
    })
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("careers.after_copy", "See who looks after people after a copy was put back")
            .describe("After a backup was brought back or the data put back by hand: when the copy is from, where the move stands in it, each person with the last message from here and, given a folder of fresh copies of the old service, whether it has them paused and its last sign of work, and what was waiting to leave in the copy and may have left since.")
            .ui_only(),
        |c: Ctx, i: Look| async move {
            heard::owner_only(&c, "see who looks after people")?;
            look(&c, i.folder.as_deref()).await
        },
    );
    s.ops.add(
        Op::write("careers.service_at_work", "Say which service looks after people after a copy was put back")
            .describe("Opens nothing by itself for people the old service still looks after: with a folder of fresh copies, everybody it has not paused stays shut here. Without one the answer is recorded as the owner's word. Whatever was waiting to leave in the copy is stopped and listed as may have been sent; it is never sent again from here.")
            .ui_only(),
        |c: Ctx, i: Answer| async move {
            heard::owner_only(&c, "say which service looks after people")?;
            let ws = c.workspace()?.to_string();
            let Some(p) = c.read(|db| Ok(if unsettled(db, &ws)? { last(db)? } else { None }))? else {
                return Err(Error::new(Code::NotAllowedNow, "There is no put back copy to answer for.")
                    .recovery("Nothing was changed."));
            };
            let seen = look(&c, i.folder.as_deref()).await?;
            if i.service == Service::Chausar && i.folder.is_some() && !seen.old.asked {
                return Err(Error::new(Code::InvalidInput, seen.old.why_not.unwrap_or_default())
                    .recovery("Name a folder the old service's copies are in, or answer without one on your own word."));
            }
            let maybe = waiting(&c, &ws).await?;
            for m in maybe.iter().filter(|m| m.kind == "email") {
                crate::db::need(&c, "outreach.stop", "Outreach", json!({ "id": m.id, "reason": MAYBE })).await?;
            }
            let kept_shut: Vec<String> = match i.service {
                Service::Old => vec![],
                Service::Chausar if seen.old.asked => {
                    seen.people.iter().filter(|x| x.old_paused == Some(false)).map(|x| x.candidate_id.clone()).collect()
                }
                Service::Chausar => vec![],
            };
            let receipt = match (i.service, seen.old.asked) {
                (Service::Old, _) => "The owner said the old service is at work. Nothing is sent from here.".to_string(),
                (Service::Chausar, true) => format!(
                    "The owner said Chausar is at work. The old service was asked from fresh copies: {} of {} people are paused there and are served from here; the others stay with it.",
                    seen.people.len() - kept_shut.len(),
                    seen.people.len()
                ),
                (Service::Chausar, false) => "The owner said Chausar is at work, on their word: the old service could not be asked.".to_string(),
            };
            let s = Settled {
                noticed_at: p.noticed_at,
                service: i.service,
                at: c.k.now(),
                by: c.actor.to_string(),
                asked_old: seen.old.asked,
                receipt,
                kept_shut,
                maybe_sent: maybe,
            };
            let nobody: Vec<(String, String)> = seen
                .people
                .iter()
                .filter(|x| x.old_paused == Some(true) && (i.service == Service::Old || !x.on_here))
                .map(|x| (x.candidate_id.clone(), x.name.clone()))
                .collect();
            c.write(|tx| {
                for m in s.maybe_sent.iter().filter(|m| m.kind == "application") {
                    tx.advance::<ApplicationMachine>(&m.id, ApplicationEvent::LoseTrack, Some(MAYBE))?;
                }
                for (id, name) in &nobody {
                    flags::raise(tx, &ws, Some(id), "served_by_nobody", &p.noticed_at.to_string(), &format!("Nobody looks after {name}: the old service has them paused and nothing is sent for them from here."))?;
                }
                for id in strings(tx, "SELECT id FROM careers_flags WHERE workspace_id=? AND kind='put_back' AND state='open'", [&ws])? {
                    tx.execute("UPDATE careers_flags SET state='cleared', decision=?, decided_by=? WHERE id=?", chausar_kernel::rusqlite::params!["answered", c.actor.to_string(), id])?;
                }
                crate::db::set(tx, &ws, KEY, &serde_json::to_value(&s)?)?;
                tx.emit(NewEvent::new(&ws, "careers_cutovers", "after_copy", "-", json!({ "service": s.service, "asked_old": s.asked_old, "kept_shut": s.kept_shut.len(), "maybe_sent": s.maybe_sent.len() })))?;
                Ok(())
            })?;
            Ok(s)
        },
    );
}

/// Raised by the clock until answered, so Home shows the question.
pub fn remind(tx: &chausar_kernel::Tx, ws: &str) -> Result<()> {
    if unsettled(tx, ws)?
        && let Some(p) = last(tx)?
    {
        let from = p.data_from.map(|d| crate::time::day(d, "UTC")).unwrap_or_else(|| "an unknown day".into());
        flags::raise(
            tx,
            ws,
            None,
            "put_back",
            &p.noticed_at.to_string(),
            &format!(
                "The data was put back from a copy ({from}). Nobody is served from here until you say which service looks after people."
            ),
        )?;
    }
    Ok(())
}
