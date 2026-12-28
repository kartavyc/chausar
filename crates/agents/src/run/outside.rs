//! A tool call whose ending nobody saw, and what its receipts say about it.
//!
//! The kernel writes down which call made which attempt at an outside action before anything leaves
//! (`external::of_call`). After a crash that is the only thing that ties the two together: never a
//! tool, a key or a summary that looks alike. While an attempt is open the owner is asked in the
//! conversation the call was made in, the run waits, and nothing repeats it.

use super::waits::{self, WaitKind, kind};
use super::{Run, RunCall, RunState, get};
use crate::mark::inline;
use crate::message;
use crate::toolbox::{self, CallState};
use crate::types::*;
use chausar_kernel::external::{self, Attempt, ReceiptState};
use chausar_kernel::{Code, Ctx, Error, Event, Kernel, Result, Setup, Subscriber, Tx};
use rusqlite::{Connection, params};
use serde_json::{Value, json};

/// What is known about a call that was cut off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    /// Nothing it did outside was written down, so only the call itself can be doubted.
    Unrecorded,
    /// Something left, and nobody has said yet whether it arrived.
    Open,
    Happened,
    Partly,
    DidNot,
}

fn open(a: &Attempt) -> bool {
    matches!(a.state(), ReceiptState::Sending | ReceiptState::Uncertain)
}
fn needs_review(a: &Attempt, approval_running: bool) -> bool {
    a.state() == ReceiptState::Uncertain || !approval_running && a.state() == ReceiptState::Sending
}
fn ending_of(all: &[Attempt]) -> Ending {
    let happened = all.iter().filter(|a| a.state() == ReceiptState::Confirmed).count();
    match happened {
        _ if all.is_empty() => Ending::Unrecorded,
        _ if all.iter().any(open) => Ending::Open,
        0 => Ending::DidNot,
        n if n == all.len() => Ending::Happened,
        _ => Ending::Partly,
    }
}
fn attempts(c: &Connection, run: &Run, call: &RunCall) -> Result<Vec<Attempt>> {
    external::of_call(c, &run.workspace_id, &run.id, &call.id)
}
pub fn ending(c: &Connection, run: &Run, call: &RunCall) -> Result<Ending> {
    Ok(match call.state {
        CallState::Lost | CallState::Failed => ending_of(&attempts(c, run, call)?),
        // The receipt can become uncertain before the approval job finishes the call.
        CallState::Asked if attempts(c, run, call)?.iter().any(|a| needs_review(a, true)) => Ending::Open,
        _ => Ending::Unrecorded,
    })
}

/// Turns with attempts that might have left. Include running calls before Stop marks them lost.
pub(super) fn unresolved_turns(c: &Connection, run: &Run) -> Result<Vec<u32>> {
    let mut q = c.prepare_cached("SELECT id, turn FROM run_calls WHERE run_id=? ORDER BY turn")?;
    let calls = q.query_map([&run.id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, u32>(1)?)))?;
    let mut turns = Vec::new();
    for call in calls {
        let (id, turn) = call?;
        if turns.last() != Some(&turn)
            && external::of_call(c, &run.workspace_id, &run.id, &id)?.iter().any(open)
        {
            turns.push(turn);
        }
    }
    Ok(turns)
}

/// What the agent reads when it makes a call again that did happen, as far as it may see it.
pub fn answer(ctx: &Ctx, c: &Connection, run: &Run, call: &RunCall) -> Result<Value> {
    let all = attempts(c, run, call)?;
    let partly = ending_of(&all) == Ending::Partly;
    let done: Vec<Value> = all
        .into_iter()
        .filter(|a| a.state() == ReceiptState::Confirmed)
        .map(|a| a.receipt.for_reader(ctx))
        .map(|r| json!({ "action": r.summary, "answer": r.response }))
        .collect();
    let status = if partly { "partly_happened" } else { "already_happened" };
    Ok(json!({ "status": status, "repeated": false, "done": done }))
}

/// Refuses an outside call by `tool` while an earlier one by this agent, in this conversation, is
/// open. The same act in other words would pass every check that goes by its input or its key.
pub fn hold(c: &Connection, run: &Run, tool: &str, title: &str) -> Result<Option<Error>> {
    let mut q = c.prepare_cached(
        "SELECT c.run_id, c.id, c.state='asked' FROM run_calls c
         JOIN runs r ON r.id=c.run_id AND r.workspace_id=c.workspace_id
         WHERE r.workspace_id=? AND r.conversation_id=? AND r.agent_id=? AND c.name=? AND (
            c.state IN ('lost','asked') OR c.state='failed' AND (c.replay=1 OR c.approval_id IS NOT NULL)
         )",
    )?;
    let cut: Vec<(String, String, bool)> = q
        .query_map([&run.workspace_id, &run.conversation_id, &run.agent_id, tool], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    for (run_id, id, approval_running) in cut {
        if external::of_call(c, &run.workspace_id, &run_id, &id)?
            .iter()
            .any(|a| needs_review(a, approval_running))
        {
            let why = format!("We can't confirm whether this happened: {title}");
            return Ok(Some(Error::new(Code::Uncertain, why).recovery(WAIT)));
        }
    }
    Ok(None)
}
const WAIT: &str = "The owner has been asked in this conversation. Do not do it again or another way. Carry on with what does not depend on it, then end your turn. You will be told.";

/// One attempt has one question, whatever is lost or read again later.
fn key(a: &Attempt) -> String {
    format!("receipt:{}:{}", a.receipt.id, a.number)
}
/// The question stays until it is settled or the work ends, whatever else the owner says meanwhile.
pub fn asked_by(key: &str) -> bool {
    key.starts_with("receipt:")
}
fn asked(c: &Connection, run: &Run, key: &str) -> Result<bool> {
    Ok(c.prepare_cached(
        "SELECT 1 FROM message_parts p JOIN messages m ON m.id=p.message_id WHERE m.conversation_id=? AND p.item=?",
    )?
    .exists([&run.conversation_id, key])?)
}

/// Ask the owner about everything this call left open, once, where it was made.
pub fn ask(tx: &Tx, run: &Run, call: &RunCall) -> Result<()> {
    if !matches!(call.state, CallState::Asked | CallState::Lost | CallState::Failed) {
        return Ok(());
    }
    let all = attempts(tx, run, call)?;
    let approval_running = call.state == CallState::Asked;
    let pending = all.iter().filter(|a| needs_review(a, approval_running));
    if call.approval_id.is_some()
        && (pending.clone().next().is_some()
            || !approval_running && all.iter().any(|a| a.state() == ReceiptState::Confirmed))
    {
        // Keep exact replays tied to the same receipt, including after the owner settles it.
        tx.execute("UPDATE run_calls SET replay=1 WHERE id=? AND replay=0", [&call.id])?;
    }
    for a in pending {
        let key = key(a);
        if !asked(tx, run, &key)? {
            let id = message::note(tx, &run.workspace_id, &run.conversation_id, vec![])?;
            let card = Part::Card { kind: CardKind::Receipt, id: a.receipt.id.clone() };
            message::append(tx, &id, Some(&key), &card)?;
        }
        if run.state.is_open() && !waits::heard(tx, &run.id, &key)? {
            // The tool's own title: a receipt's summary may name people this reader may not see.
            let title = format!("Whether this happened: {}", call.title);
            waits::on(tx, run, WaitKind::Owner, &key, &title, None)?;
        }
    }
    Ok(())
}

/// The owner or the service said what became of it: the run that made it hears so, once.
fn settled(tx: &Tx, run: &Run, call: &RunCall, a: &Attempt) -> Result<()> {
    let key = key(a);
    if !asked(tx, run, &key)? || waits::heard(tx, &run.id, &key)? {
        return Ok(());
    }
    let what = if call.approval_id.is_some() {
        // The owner may have edited the approved input. The receipt card identifies what was sent.
        inline("your request", &call.name)
    } else {
        inline("your request", &format!("{} {}", call.name, brief(&call.input.to_string(), 160)))
    };
    let text = if a.state() == ReceiptState::Confirmed {
        format!("It was checked, and this did happen: {what}. Do not do it again.")
    } else {
        format!(
            "It was checked, and this did not happen: {what}. It was not tried again. If it is still wanted, make the same call again."
        )
    };
    waits::met(tx, &key, kind::NEWS, &text)?;
    if waits::heard(tx, &run.id, &key)? || waits::tell(tx, &run.id, kind::NEWS, Some(&key), &text)? {
        return Ok(());
    }
    // Stopped by an error or a limit: it reads this first if the owner lets it go on.
    if matches!(run.state, RunState::Failed | RunState::OverBudget) {
        tx.execute(
            "INSERT INTO run_inputs(run_id,kind,ref,text,at) VALUES(?,?,?,?,?)",
            params![run.id, kind::NEWS, key, text, tx.now],
        )?;
    }
    Ok(())
}

/// Follows receipts to the calls that made them. Reads the state as it is now, so a repeated or
/// late event changes nothing.
struct Receipts;
#[async_trait::async_trait]
impl Subscriber for Receipts {
    async fn on_event(&self, k: &Kernel, e: &Event) -> Result<()> {
        if k.db().read(|c| external::callers(c, &e.entity_id))?.is_empty() {
            return Ok(());
        }
        k.db().write(|tx| {
            for (run, call) in external::callers(tx, &e.entity_id)? {
                let Some(call) = toolbox::cut_off(tx, &run, &call)? else { continue };
                let run = get(tx, &run)?;
                ask(tx, &run, &call)?;
                for a in attempts(tx, &run, &call)? {
                    if a.receipt.id == e.entity_id && !open(&a) {
                        settled(tx, &run, &call, &a)?;
                    }
                }
            }
            Ok(())
        })
    }
}

pub(crate) fn register(s: &mut Setup) {
    s.subscribe("agents.receipts", &["receipts"], Receipts);
}
