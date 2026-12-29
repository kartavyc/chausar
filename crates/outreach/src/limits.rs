//! How much may leave, and the breaker that stops everything when mail starts bouncing or someone
//! complains. Only a person can switch sending back on.

use crate::address::{Address, consent_channel};
use crate::settings::{self, Settings};
use crate::{calendar, sequence};
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{DAY, HOUR, MINUTE, Ms, NewEvent, Result, Tx, enum_col, machine, new_id};
use chrono_tz::Tz;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::preflight::Talking;

machine! {
    /// One per workspace. Nothing closes it but a person.
    BreakerMachine: "outreach_breaker" on "outreach_breakers";
    states BreakerState {
        Closed = "closed" ("Sending is on."),
        Open = "open" ("Sending is paused until you switch it back on."),
    }
    events BreakerEvent { Trip = "trip", Reset = "reset" }
    Closed: Trip => Open;
    Open: Reset => Closed;
}

/// Bounces and complaints are judged over this many of the latest messages.
pub const WINDOW: u32 = 50;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub day: u32,
    pub domain: u32,
    pub recipient: u32,
}

fn text_key(to: &str, text: &str) -> String {
    let mut h = Sha256::new();
    h.update(to);
    h.update([0]);
    h.update(text.trim());
    format!("msg:{}", hex::encode(&h.finalize()[..12]))
}
fn repeat(c: &Connection, ws: &str, base: &str, now: Ms) -> Result<Option<String>> {
    Ok(c.prepare_cached("SELECT key FROM outreach_sends WHERE workspace_id=?1 AND key>=?2 AND key<?2||';' AND at>?3 ORDER BY at DESC LIMIT 1")?
        .query_row(params![ws, base, now - HOUR], |r| r.get(0))
        .optional()?)
}

/// Direct messages (not steps of a sequence, which give their place back themselves) counted since
/// `since` that the service clearly refused: every attempt to send those very words to that very
/// person in the last hour ended `failed`, and none is unclear or went. The inbox asks us first and
/// the service answers after, so what happened is read from its receipts. A message with no receipt
/// yet may be on its way, and one whose outcome is uncertain may have gone: both still count.
fn refused(c: &Connection, ws: &str, since: Ms) -> Result<Vec<String>> {
    let rows: Vec<(String, Ms)> = c
        .prepare_cached(
            "SELECT key, at FROM outreach_sends WHERE workspace_id=?1 AND at>=?2 AND step_id IS NULL AND key LIKE 'msg:%'",
        )?
        .query_map(params![ws, since], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<chausar_kernel::rusqlite::Result<_>>()?;
    if rows.is_empty() {
        return Ok(vec![]);
    }
    let code = settings::code(c, ws)?;
    let mut tries: std::collections::HashMap<String, Vec<(Ms, bool)>> = Default::default();
    let mut q = c.prepare_cached(
        "SELECT request, state, created_at, tool FROM receipts WHERE workspace_id=?1 AND created_at>=?2 AND json_extract(request,'$.key') LIKE 'inbox:%'",
    )?;
    let found = q.query_map(params![ws, since - HOUR], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Ms>(2)?, r.get::<_, String>(3)?))
    })?;
    for r in found {
        let (request, state, at, tool) = r?;
        let request: serde_json::Value = serde_json::from_str(&request).unwrap_or_default();
        let (Some(to), Some(text)) = (request["to"].as_str(), request["text"].as_str()) else { continue };
        // One SMTP receipt settles every address in the envelope.
        let copies = if tool == "mail.send" {
            chausar_connect::tools::split_addresses(request["cc"].as_str().unwrap_or_default())
        } else {
            vec![]
        };
        for address in std::iter::once(to).chain(copies.iter().map(String::as_str)) {
            let Ok(key) = crate::address::key_in(address, code.as_deref()) else { continue };
            tries
                .entry(text_key(&key, text))
                .or_default()
                .push((at, matches!(state.as_str(), "failed" | "not_done")));
        }
    }
    Ok(rows
        .into_iter()
        .filter(|(key, at)| {
            let base = key.rsplit_once(':').map_or(key.as_str(), |b| b.0);
            let mine: Vec<&(Ms, bool)> =
                tries.get(base).into_iter().flatten().filter(|(t, _)| *t >= at - HOUR).collect();
            !mine.is_empty() && mine.iter().all(|(_, failed)| *failed)
        })
        .map(|(key, _)| key)
        .collect())
}

/// What left today, leaving out the message being judged so a retry is not refused by itself.
pub fn counts(
    c: &Connection,
    ws: &str,
    who: &Address,
    now: Ms,
    tz: Tz,
    asked: &crate::preflight::Asked<'_>,
) -> Result<Counts> {
    let key = who.key();
    let this = match asked.step {
        Some(step) => Some(step.send_key.clone()),
        None => repeat(c, ws, &text_key(&key, &asked.message.text), now)?,
    };
    // One provider hosts millions of people, so "one company" means nothing at a personal mailbox.
    let domain = who.domain().filter(|_| !who.is_personal());
    let start = calendar::day_start(now, tz);
    // Retrying the same words reuses the reservation key. A rejection of
    // the previous attempt cannot free a place just taken by this envelope.
    let mut clear = refused(c, ws, start)?;
    clear.retain(|k| !asked.reserved.contains(k));
    let clear = serde_json::to_string(&clear)?;
    Ok(c.prepare_cached(
        "SELECT count(*), coalesce(sum(domain IS ?3),0), coalesce(sum(match_key=?4),0) FROM outreach_sends WHERE workspace_id=?1 AND at>=?2 AND key IS NOT ?5 AND key NOT IN (SELECT value FROM json_each(?6))",
    )?
    .query_row(params![ws, start, domain, key, this, clear], |r| {
        Ok(Counts { day: r.get(0)?, domain: if domain.is_some() { r.get(1)? } else { 0 }, recipient: r.get(2)? })
    })?)
}

/// Count a message as leaving, before it does, so two at once cannot both take the last place.
pub fn reserve(
    tx: &Tx,
    ws: &str,
    who: &Address,
    channel: &str,
    text: &str,
    step: Option<(&str, &str)>,
) -> Result<String> {
    let key = who.key();
    let (id, step_id) = match step {
        Some((k, step)) => (k.to_string(), Some(step)),
        None => {
            let base = text_key(&key, text);
            match repeat(tx, ws, &base, tx.now)? {
                Some(k) => (k, None),
                None => (format!("{base}:{}", tx.now), None),
            }
        }
    };
    tx.execute(
        "INSERT INTO outreach_sends(id,workspace_id,key,match_key,domain,channel,step_id,at) VALUES(?,?,?,?,?,?,?,?) ON CONFLICT(workspace_id,key) DO UPDATE SET at=excluded.at",
        params![new_id("snd"), ws, id, key, who.domain(), consent_channel(channel), step_id, tx.now],
    )?;
    Ok(id)
}
/// It turned out not to leave after all.
pub fn release(tx: &Tx, ws: &str, key: &str) -> Result<()> {
    tx.execute("DELETE FROM outreach_sends WHERE workspace_id=? AND key=?", params![ws, key])?;
    Ok(())
}

/// When the next sequence message to them may go, if one of ours went too recently.
pub fn too_soon(
    c: &Connection,
    ws: &str,
    who: &Address,
    now: Ms,
    tz: Tz,
    s: &Settings,
    own_key: &str,
) -> Result<Option<Ms>> {
    let clear = serde_json::to_string(&refused(c, ws, now - 2 * DAY - s.gap_days as i64 * DAY)?)?;
    let last: Option<Ms> = c
        .prepare_cached("SELECT max(at) FROM outreach_sends WHERE workspace_id=? AND match_key=? AND key<>? AND bounced_at IS NULL AND key NOT IN (SELECT value FROM json_each(?4))")?
        .query_row(params![ws, who.key(), own_key, clear], |r| r.get(0))?;
    let any_day = Settings { skip_days_off: false, ..s.clone() };
    Ok(last.map(|t| calendar::due(t, Some(s.gap_days), None, tz, &any_day)).filter(|t| *t > now))
}

/// When they last wrote to us themselves. Bounces, out-of-office notes and a stop are not
/// conversation.
pub fn last_heard(c: &Connection, ws: &str, key: &str) -> Result<Option<Ms>> {
    Ok(c.prepare_cached(
        "SELECT max(received_at) FROM outreach_replies WHERE workspace_id=? AND match_key=? AND kind='reply'",
    )?
    .query_row(params![ws, key], |r| r.get(0))?)
}
pub fn talking(c: &Connection, ws: &str, who: &Address, now: Ms) -> Result<Talking> {
    let key = who.key();
    let Some(heard) = last_heard(c, ws, &key)? else { return Ok(Talking::No) };
    let answered: Option<Ms> = c
        .prepare_cached("SELECT max(at) FROM outreach_sends WHERE workspace_id=? AND match_key=?")?
        .query_row(params![ws, key], |r| r.get(0))?;
    Ok(if now - heard < 30 * MINUTE {
        Talking::JustNow
    } else if now - heard < DAY || (now - heard < 30 * DAY && answered.is_none_or(|a| a < heard)) {
        Talking::Answering
    } else {
        Talking::No
    })
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "SendingBreaker")]
pub struct Breaker {
    pub state: BreakerState,
    pub reason: Option<String>,
    pub opened_at: Option<Ms>,
    pub reset_at: Option<Ms>,
    pub reset_by: Option<String>,
}
pub fn breaker(c: &Connection, ws: &str) -> Result<Breaker> {
    let found = c
        .prepare_cached(
            "SELECT state,reason,opened_at,reset_at,reset_by FROM outreach_breakers WHERE workspace_id=?",
        )?
        .query_row([ws], |r| {
            Ok(Breaker {
                state: enum_col(r, "state")?,
                reason: r.get(1)?,
                opened_at: r.get(2)?,
                reset_at: r.get(3)?,
                reset_by: r.get(4)?,
            })
        })
        .optional()?;
    Ok(found.unwrap_or(Breaker {
        state: BreakerState::Closed,
        reason: None,
        opened_at: None,
        reset_at: None,
        reset_by: None,
    }))
}
pub fn breaker_reason(c: &Connection, ws: &str) -> Result<Option<String>> {
    let b = breaker(c, ws)?;
    Ok((b.state == BreakerState::Open).then(|| b.reason.unwrap_or_else(|| "it was switched off.".into())))
}
fn breaker_id(tx: &Tx, ws: &str) -> Result<String> {
    tx.execute("INSERT OR IGNORE INTO outreach_breakers(id,workspace_id,state,created_at,updated_at) VALUES(?,?,'closed',?,?)", params![new_id("brk"), ws, tx.now, tx.now])?;
    Ok(tx.query_row("SELECT id FROM outreach_breakers WHERE workspace_id=?", [ws], |r| r.get(0))?)
}
pub fn trip(tx: &Tx, ws: &str, reason: &str) -> Result<()> {
    let id = breaker_id(tx, ws)?;
    if breaker(tx, ws)?.state == BreakerState::Open {
        return Ok(());
    }
    tx.advance::<BreakerMachine>(&id, BreakerEvent::Trip, Some(reason))?;
    tx.execute("UPDATE outreach_breakers SET reason=?, opened_at=? WHERE id=?", params![reason, tx.now, id])?;
    tx.emit(NewEvent::new(ws, "outreach", "paused", ws, json!({ "reason": reason, "all": true })))?;
    Ok(())
}
pub fn reset(tx: &Tx, ws: &str) -> Result<Breaker> {
    let id = breaker_id(tx, ws)?;
    if breaker(tx, ws)?.state == BreakerState::Open {
        tx.advance::<BreakerMachine>(&id, BreakerEvent::Reset, Some("switched back on by a person"))?;
        tx.execute(
            "UPDATE outreach_breakers SET reason=NULL, reset_at=?, reset_by=? WHERE id=?",
            params![tx.now, tx.actor(), id],
        )?;
        tx.emit(NewEvent::new(ws, "outreach", "resumed", ws, json!({ "all": true })))?;
        sequence::plan::replan_all(tx, Some(ws))?;
    }
    breaker(tx, ws)
}

/// Bounces and complaints among the latest messages, since sending was last switched back on.
pub fn recent(c: &Connection, ws: &str) -> Result<(u32, u32, u32)> {
    let since = breaker(c, ws)?.reset_at.unwrap_or(0);
    Ok(c.prepare_cached(
        "SELECT count(*), coalesce(sum(bounced_at>?2),0), coalesce(sum(complained_at>?2),0) FROM (SELECT bounced_at, complained_at FROM outreach_sends WHERE workspace_id=?1 ORDER BY at DESC, id DESC LIMIT ?3)",
    )?
    .query_row(params![ws, since, WINDOW], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?)
}
fn judge(tx: &Tx, ws: &str) -> Result<()> {
    let s = settings::load(tx, ws)?;
    let (_, bounced, complained) = recent(tx, ws)?;
    if complained > 0 {
        trip(tx, ws, "someone complained about a message you sent.")
    } else if bounced * 100 > s.bounce_percent * WINDOW {
        trip(tx, ws, &format!("{bounced} of your last {WINDOW} messages came back undelivered."))
    } else {
        Ok(())
    }
}
/// A message of ours to this address came back. `send_key` names it when we know which.
pub fn bounced(tx: &Tx, ws: &str, key: &str, send_key: Option<&str>) -> Result<bool> {
    mark(tx, ws, "bounced_at", key, send_key)
}
/// They complained. It only counts against us if we had written to them.
pub fn complained(tx: &Tx, ws: &str, key: &str) -> Result<bool> {
    mark(tx, ws, "complained_at", key, None)
}
fn mark(tx: &Tx, ws: &str, column: &str, key: &str, send_key: Option<&str>) -> Result<bool> {
    let n = tx.execute(
        &format!("UPDATE outreach_sends SET {column}=?1 WHERE {column} IS NULL AND id=(SELECT id FROM outreach_sends WHERE workspace_id=?2 AND match_key=?3 AND (?4 IS NULL OR key=?4) ORDER BY at DESC LIMIT 1)"),
        params![tx.now, ws, key, send_key],
    )?;
    if n > 0 {
        judge(tx, ws)?;
    }
    Ok(n > 0)
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct OutreachHealth {
    /// One sentence for the owner.
    pub summary: String,
    pub breaker: Breaker,
    pub sent_today: u32,
    /// Of the latest messages, how many came back or drew a complaint.
    pub recent: u32,
    pub bounced: u32,
    pub complained: u32,
    /// The limits in plain words, including the ones not set.
    pub limits: Vec<String>,
    pub settings: Settings,
    /// Sequences by state.
    pub sequences: std::collections::BTreeMap<String, u32>,
    /// Messages we cannot tell were sent.
    pub uncertain: u32,
    /// Replies that fit more than one sequence and wait for a person.
    pub unclear_replies: u32,
    pub suppressed: u32,
}
pub fn health(c: &Connection, ws: &str, now: Ms) -> Result<OutreachHealth> {
    let s = settings::load(c, ws)?;
    let tz = calendar::zone(c, ws, None)?;
    let b = breaker(c, ws)?;
    let (recent, bounced, complained) = recent(c, ws)?;
    let count = |sql: &str| -> Result<u32> { Ok(c.query_row(sql, [ws], |r| r.get(0))?) };
    let start = calendar::day_start(now, tz);
    let clear = serde_json::to_string(&refused(c, ws, start)?)?;
    let sent_today = c.query_row(
        "SELECT count(*) FROM outreach_sends WHERE workspace_id=? AND at>=? AND key NOT IN (SELECT value FROM json_each(?))",
        params![ws, start, clear],
        |r| r.get(0),
    )?;
    let limit = |n: Option<u32>, what: &str| match n {
        Some(n) => format!("At most {n} a day {what}."),
        None => format!("No limit on messages {what}."),
    };
    let mut limits = vec![
        limit(s.daily, "in all"),
        limit(s.domain_daily, "to one company"),
        limit(s.recipient_daily, "to one person"),
    ];
    limits.push(format!(
        "Sending stops when more than {} percent of the last {WINDOW} messages bounce, or anyone complains.",
        s.bounce_percent
    ));
    limits.push(if s.quiet_from == s.quiet_to {
        "No quiet hours.".into()
    } else {
        format!("Nothing unasked goes to a phone between {} and {} their time.", s.quiet_from, s.quiet_to)
    });
    let mut sequences = std::collections::BTreeMap::new();
    let mut q = c.prepare_cached(
        "SELECT state, count(*) FROM outreach_sequences WHERE workspace_id=? GROUP BY state",
    )?;
    for row in q.query_map([ws], |r| Ok((r.get::<_, String>(0)?, r.get::<_, u32>(1)?)))? {
        let (k, n) = row?;
        sequences.insert(k, n);
    }
    let uncertain = count("SELECT count(*) FROM outreach_steps WHERE workspace_id=? AND state='uncertain'")?;
    let summary = match &b.reason {
        Some(r) if b.state == BreakerState::Open => format!("Sending is paused: {r}"),
        _ if uncertain == 1 => "Sending is on. We can't tell whether one message arrived.".into(),
        _ if uncertain > 1 => format!("Sending is on. We can't tell whether {uncertain} messages arrived."),
        _ => "Sending is on.".into(),
    };
    Ok(OutreachHealth {
        summary,
        breaker: b,
        sent_today,
        recent,
        bounced,
        complained,
        limits,
        settings: s,
        sequences,
        uncertain,
        unclear_replies: count(
            "SELECT count(*) FROM outreach_replies WHERE workspace_id=? AND state='unclear'",
        )?,
        suppressed: count(
            "SELECT count(*) FROM outreach_suppressions WHERE workspace_id=? AND removed_at IS NULL",
        )?,
    })
}
