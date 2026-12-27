//! One direct chat, two explicit statements by the owner. The words and place
//! stay here. Home gets links and clock times, and stores only a fingerprint.
mod statement;

use super::{Kind, Source, valid_id};
use crate::util::{self, Place};
use chausar_kernel::{Ms, Result, Tx};
use chrono::Days;
use rusqlite::params;
use schemars::JsonSchema;
use serde::Serialize;
use statement::{Plan, Statement};

#[derive(Serialize, JsonSchema)]
pub(super) struct ArrivalConflict {
    meeting_id: String,
    meeting_at: Ms,
    arrival_id: String,
    arrival_at: Ms,
    timezone: String,
    #[serde(skip)]
    pub(super) fingerprint: String,
}

pub(super) fn find(
    tx: &Tx,
    ws: &str,
    agent: &str,
    place: &Place,
    can_read: impl Fn(&str, &str) -> Result<bool>,
) -> Result<Vec<Source>> {
    // The business module can run without chat installed.
    if !tx.prepare_cached("SELECT 1 FROM sqlite_master WHERE type='table' AND name='messages'")?.exists([])? {
        return Ok(vec![]);
    }
    let since = place.start_of(place.day(tx.now) - Days::new(6));
    let mut chats = tx.prepare_cached(
        "SELECT c.id FROM conversations c
         JOIN conversation_agents a ON a.conversation_id=c.id AND a.agent_id=?2
         WHERE c.workspace_id=?1 AND c.kind='direct' AND c.state='open'
           AND c.parent_id IS NULL AND c.last_at BETWEEN ?3 AND ?4
           AND coalesce((SELECT created_at FROM messages WHERE conversation_id=c.id
                         ORDER BY seq DESC LIMIT 1 OFFSET 96),0) < ?3
           AND NOT EXISTS(SELECT 1 FROM conversation_agents b WHERE b.conversation_id=c.id AND b.agent_id<>?2)
           AND NOT EXISTS(SELECT 1 FROM queued_messages q WHERE q.conversation_id=c.id
                          AND q.state IN ('waiting','held','after_stop'))
         ORDER BY c.last_at DESC, c.id LIMIT 24",
    )?;
    let mut out = vec![];
    for chat in chats.query_map(params![ws, agent, since, tx.now], |r| r.get::<_, String>(0))? {
        let id = chat?;
        if !valid_id(&id, "cnv_") || !can_read("messages.list", &id)? {
            continue;
        }
        if let Some(pair) = compare(tx, ws, &id, place, since)?
            && can_read("messages.get", &pair.meeting_id)?
            && can_read("messages.get", &pair.arrival_id)?
        {
            out.push(Source {
                kind: Kind::LateArrival,
                source_id: id,
                title: String::new(),
                on_date: Some(util::fmt_date(place.day(pair.meeting_at))),
                received_at: None,
                arrival: Some(pair),
            });
        }
    }
    out.sort_by_key(|s| s.arrival.as_ref().map(|a| a.meeting_at));
    Ok(out)
}

struct Evidence {
    id: String,
    revision: Ms,
    plan: Plan,
}

fn compare(tx: &Tx, ws: &str, chat: &str, place: &Place, since: Ms) -> Result<Option<ArrivalConflict>> {
    // Bound the lookback even for long histories. Leave a busy week alone if
    // the whole interval won't fit. Never treat imports, notes or excerpts
    // (which can also be searchable as messages.text) as the owner's words.
    let mut query = tx.prepare_cached(
        "SELECT m.id,m.created_at,m.updated_at,
           CASE WHEN m.state='complete' AND length(CAST(m.text AS blob))<=512
                AND json_valid(p.body) AND json_extract(p.body,'$.type')='text'
                AND json_extract(p.body,'$.text')=m.text
                AND NOT EXISTS(SELECT 1 FROM message_parts x WHERE x.message_id=m.id AND x.idx<>0)
                THEN m.text END
         FROM messages m
         LEFT JOIN message_parts p ON p.message_id=m.id AND p.idx=0
         WHERE m.seq IN (SELECT seq FROM messages WHERE conversation_id=?1 ORDER BY seq DESC LIMIT 96)
           AND m.workspace_id=?2 AND m.created_at>=?3 AND m.sender='owner' ORDER BY m.seq",
    )?;
    let mut meeting: Option<Evidence> = None;
    let mut arrival: Option<Evidence> = None;
    let mut rows = query.query(params![chat, ws, since])?;
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let at: Ms = row.get(1)?;
        let revision: Ms = row.get(2)?;
        let Some(text) = row.get::<_, Option<String>>(3)? else {
            meeting = None;
            arrival = None;
            continue;
        };
        if at > tx.now || revision > tx.now || !valid_id(&id, "msg_") {
            return Ok(None);
        }
        match statement::read(&text, place, at) {
            Statement::Other => continue,
            Statement::Unclear => {
                // A cancellation or incomplete correction breaks the chain.
                // Only two fresh statements can establish another pair.
                meeting = None;
                arrival = None;
            }
            Statement::Known(plan) => {
                let slot = if plan.meeting { &mut meeting } else { &mut arrival };
                if let Some(previous) = slot {
                    if previous.plan.same_as(&plan) {
                        continue;
                    }
                    // Recency alone cannot resolve two different bookings.
                    if !plan.correction || previous.revision > at {
                        return Ok(None);
                    }
                }
                *slot = Some(Evidence { id, revision, plan });
            }
        }
    }
    let (Some(m), Some(a)) = (meeting, arrival) else { return Ok(None) };
    if m.plan.place != a.plan.place
        || place.day(m.plan.at) != place.day(a.plan.at)
        || m.plan.at <= tx.now
        || m.plan.at >= a.plan.at
    {
        return Ok(None);
    }
    let timezone = place.tz.name().to_owned();
    let fingerprint = util::sha256_hex(
        format!(
            "arrival:{chat}:{timezone}:{}:{}:{}:{}:{}:{}",
            m.id, m.revision, m.plan.at, a.id, a.revision, a.plan.at
        )
        .as_bytes(),
    );
    Ok(Some(ArrivalConflict {
        meeting_id: m.id,
        meeting_at: m.plan.at,
        arrival_id: a.id,
        arrival_at: a.plan.at,
        timezone,
        fingerprint,
    }))
}
