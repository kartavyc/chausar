//! A shared reminder is a date on a waiting thread, never a job that can contact anyone.
//! New mail, closing, or another accepted reply resets it in the same transaction.
use super::*;
use chausar_kernel::{Code, Ctx, NewEvent, Op, Tx};
use serde_json::json;

#[derive(Deserialize, JsonSchema)]
pub struct ReplyReminder {
    pub thread_id: String,
    /// The accepted message visible when this reminder was opened.
    pub waiting_on: String,
    /// The previous date. A change on another device wins over this edit.
    #[serde(default)]
    pub previous: Option<Ms>,
    /// A future Unix timestamp in milliseconds. Omit to remove the reminder.
    #[serde(default)]
    pub at: Option<Ms>,
}

fn changed() -> Error {
    Error::new(Code::NotAllowedNow, "This conversation changed. Check the latest messages first.")
}

pub(super) fn require_waiting(c: &rusqlite::Connection, t: &Thread, message: &str) -> Result<()> {
    if t.state != ThreadState::Waiting || t.waiting_on.as_deref() != Some(message) {
        return Err(changed());
    }
    let accepted: bool = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM inbox_outbox
         WHERE workspace_id=? AND thread_id=? AND id=? AND state IN ('sent','delivered','read'))",
        params![t.workspace_id, t.id, message],
        |r| r.get(0),
    )?;
    if !accepted {
        return Err(changed());
    }
    Ok(())
}

pub(super) fn future(now: Ms, at: Ms) -> Result<()> {
    if at <= now || chrono::DateTime::from_timestamp_millis(at).is_none() {
        return Err(Error::invalid("Choose a time in the future."));
    }
    Ok(())
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("inbox.reply_time", "Check when a follow-up can go out"),
        |ctx: Ctx, i: ReplyTime| async move {
            let ws = ctx.workspace()?;
            ctx.read(|db| {
                let t = thread(db, ws, &i.thread_id)?;
                window(db, &t, ctx.k.now(), i.at)
            })
        },
    );
    s.ops.add(
        Op::write("inbox.remind", "Set a reply reminder")
            .describe("Show a reminder on Home for this workspace if nobody replies to the exact sent message. This never sends a message. Omit the time to clear it."),
        |c: Ctx, i: ReplyReminder| async move {
            let ws = c.workspace()?;
            c.write(|tx| {
                let t=thread(tx,ws,&i.thread_id)?;
                if watch::current(tx,ws,&t.id)?.is_some() { return Err(changed()); }
                if t.remind_at != i.previous || t.waiting_on.as_deref()!=Some(&i.waiting_on) {
                    return Err(changed());
                }
                if let Some(at) = i.at {
                    require_waiting(tx,&t,&i.waiting_on)?;
                    future(tx.now,at)?;
                }
                tx.execute("UPDATE inbox_threads SET remind_at=?,updated_at=? WHERE id=? AND workspace_id=?",
                    params![i.at,tx.now,t.id,ws])?;
                tx.emit(NewEvent::new(ws,"inbox","reminder_changed",&t.id,json!({"at": i.at})))?;
                thread(tx, ws, &t.id)
            })
        },
    );
}

// Only a follow-up tied to a specific message is invalidated by a later outbound reply.
// This check shares the transaction which claims the send, after all asynchronous preparation.
pub(super) fn guard(tx: &Tx, t: &Thread, m: &Message) -> Result<()> {
    let id = &m.id;
    let latest = thread(tx, &t.workspace_id, &t.id)?;
    super::routing::verify(tx, &latest, m)?;
    let source: Option<(String, Option<String>)> = tx
        .query_row(
            "SELECT f.state,f.waiting_on FROM inbox_outbox o
         JOIN inbox_followups f ON o.key='followup:'||f.id AND f.thread_id=o.thread_id
         WHERE o.id=?",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((state, message)) = source {
        if state != "waiting" {
            return Err(changed());
        }
        if let Some(message) = message {
            require_waiting(tx, &latest, &message)?;
        }
    }
    Ok(())
}

pub(super) fn cancel_replaced(tx: &Tx, thread_id: &str, sent: &str) -> Result<()> {
    let mut q = tx.prepare_cached(
        "SELECT id FROM inbox_followups WHERE thread_id=? AND state='waiting' AND waiting_on IS NOT NULL
         AND NOT EXISTS (SELECT 1 FROM inbox_outbox WHERE id=? AND key='followup:'||inbox_followups.id)",
    )?;
    let ids =
        q.query_map(params![thread_id, sent], |r| r.get(0))?.collect::<rusqlite::Result<Vec<String>>>()?;
    for id in ids {
        super::timer::stop(tx, &id, "A newer message was sent.")?;
    }
    Ok(())
}

#[derive(Deserialize, JsonSchema)]
struct ReplyTime {
    thread_id: String,
    /// Intended local send as an absolute instant. Omit to preview tomorrow morning.
    at: Option<Ms>,
}

#[derive(Serialize, JsonSchema)]
struct ReplyWindow {
    tomorrow: Ms,
    in_two_days: Ms,
    earliest: Ms,
    free_text: bool,
}

fn window(c: &rusqlite::Connection, t: &Thread, now: Ms, at: Option<Ms>) -> Result<ReplyWindow> {
    use chrono::{Days, TimeZone};
    let zone = timezone(c, &t.workspace_id);
    let tz = zone.parse::<chrono_tz::Tz>().unwrap_or(chrono_tz::Asia::Kolkata);
    let today = tz.timestamp_millis_opt(now).single().ok_or_else(changed)?.date_naive();
    let morning = |days: u64| {
        let local = today
            .checked_add_days(Days::new(days))
            .and_then(|d| d.and_hms_opt(10, 0, 0))
            .ok_or_else(changed)?;
        Ok::<Ms, Error>(tz.from_local_datetime(&local).earliest().ok_or_else(changed)?.timestamp_millis())
    };
    let tomorrow = morning(1)?;
    let at = at.unwrap_or(tomorrow);
    future(now, at)?;
    let s = settings(c, &t.workspace_id)?;
    let active =
        t.last_inbound_at.is_some_and(|last| at.saturating_sub(last) < i64::from(s.active_minutes) * 60_000);
    let earliest = match (s.quiet_from, s.quiet_to) {
        (Some(from), Some(to)) if !active => rules::Quiet { from, to }.next_open(&zone, at),
        _ => at,
    };
    let free_text =
        !rules::has_service_window(&t.channel) || rules::in_service_window(t.last_inbound_at, earliest);
    Ok(ReplyWindow { tomorrow, in_two_days: morning(2)?, earliest, free_text })
}

pub(super) fn allow_time(c: &rusqlite::Connection, t: &Thread, now: Ms, at: Ms) -> Result<()> {
    if !window(c, t, now, Some(at))?.free_text {
        return Err(Error::invalid(
            "This is outside the WhatsApp reply window. Choose an earlier time or set a reminder.",
        ));
    }
    Ok(())
}
