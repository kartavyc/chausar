//! A live call sends each utterance as an ordinary message. Its hidden first-part key
//! records whether that request already has a background task, so a repeated tool call,
//! a retry or another run answering the same words cannot start a second one.
use chausar_kernel::{Code, Error, Result, Tx};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;

const SPOKEN: &str = "voice-call";
const HANDED_OVER: &str = "voice-call:background";

pub(super) fn mark(tx: &Tx, message: &str) -> Result<()> {
    tx.execute("UPDATE message_parts SET item=? WHERE message_id=? AND idx=0", params![SPOKEN, message])?;
    Ok(())
}

/// Correcting the words of a request in progress does not permit a second task.
/// Asking again with different words is a new request.
pub(crate) fn key_after_edit(db: &Connection, message: &str, rerun: bool) -> Result<Option<String>> {
    let key: Option<String> = db
        .prepare_cached("SELECT item FROM message_parts WHERE message_id=? AND idx=0 AND item IN (?,?)")?
        .query_row(params![message, SPOKEN, HANDED_OVER], |r| r.get(0))
        .optional()?;
    Ok(key.map(|key| if rerun { SPOKEN.into() } else { key }))
}

/// The newest human request the call could be answering, when it was spoken. An approved
/// call belongs to what was said before it, even if the caller has since gone on talking.
/// Steered words count at once: their turn is only recorded when the turn ends.
fn request(db: &Connection, run: &str, approval: Option<&str>) -> Result<Option<(String, bool)>> {
    let newest: Option<(String, Option<String>)> = db
        .prepare_cached(
            "SELECT m.id, p.item FROM run_inputs i JOIN messages m ON m.id=i.ref
             LEFT JOIN message_parts p ON p.message_id=m.id AND p.idx=0
             WHERE i.run_id=?1 AND i.kind='message' AND m.sender IN ('owner','person')
             ORDER BY i.at > coalesce((SELECT min(c.created_at) FROM run_calls c
                 WHERE c.run_id=?1 AND c.approval_id=?2), i.at), i.id DESC LIMIT 1",
        )?
        .query_row(params![run, approval], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    Ok(newest.and_then(|(id, item)| match item.as_deref() {
        Some(SPOKEN) => Some((id, false)),
        Some(HANDED_OVER) => Some((id, true)),
        _ => None,
    }))
}

fn already() -> Error {
    Error::new(Code::NotAllowedNow, "This spoken request already has a background task.")
        .recovery("Follow that task in the chat. Say something new to start another.")
}

/// Refuse a repeat before anyone is asked to approve it. While somebody answers an approval,
/// the call is looked at again without naming it, so find the one that is waiting.
pub(crate) fn check(db: &Connection, run: &str, approval: Option<&str>, input: &Value) -> Result<()> {
    let waiting: Option<String> = db
        .prepare_cached(
            "SELECT a.id FROM run_calls c JOIN approvals a ON a.id=c.approval_id
             WHERE c.run_id=? AND a.tool='tasks.delegate' AND a.state='pending' AND a.input=? LIMIT 1",
        )?
        .query_row(params![run, input.to_string()], |r| r.get(0))
        .optional()?;
    match request(db, run, approval.or(waiting.as_deref()))? {
        Some((_, true)) => Err(already()),
        _ => Ok(()),
    }
}

/// Use up the request in the transaction that starts its task. If that fails, neither happened.
pub(crate) fn hand_over(tx: &Tx, run: &str, approval: Option<&str>) -> Result<()> {
    let Some((message, _)) = request(tx, run, approval)? else { return Ok(()) };
    let claimed = tx.execute(
        "UPDATE message_parts SET item=? WHERE message_id=? AND idx=0 AND item=?",
        params![HANDED_OVER, message, SPOKEN],
    )?;
    if claimed == 1 { Ok(()) } else { Err(already()) }
}
