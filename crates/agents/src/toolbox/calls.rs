//! The record of tool calls: reading it, and how a call that was cut off or asked about ends.

use super::{CallEvent, CallMachine, CallState, SHOWN, Toolbox, as_text, cut, shown};
use crate::conversation::folder_access::{self, DISCOVER, LIST, READ, is_tool};
use crate::mark::untrusted;
use crate::redact;
use crate::run::{RunCall, call_history, outside};
use chausar_kernel::approval::{Approval, ApprovalState};
use chausar_kernel::{Code, Error, Result, Tx, new_id};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Value, json};

/// The same call has the same key, however a runtime orders or wraps its input.
pub fn call_key(name: &str, input: &Value) -> String {
    fn sorted(v: &Value) -> Value {
        match v {
            Value::Object(o) => {
                let all: std::collections::BTreeMap<_, _> = o.iter().map(|(k, v)| (k, sorted(v))).collect();
                json!(all)
            }
            Value::Array(a) => a.iter().map(sorted).collect(),
            v => v.clone(),
        }
    }
    let input = match input {
        Value::Null => json!({}),
        Value::String(s) => serde_json::from_str(s).unwrap_or_else(|_| input.clone()),
        v => v.clone(),
    };
    format!("{name}\n{}", sorted(&input))
}
/// What a call says about itself, as a step may keep it. None when it only has its title.
pub(super) fn in_words(title: &str, summary: Option<&str>) -> Option<String> {
    let s = summary?.split_whitespace().collect::<Vec<_>>().join(" ");
    let s = redact::text(&s);
    let (short, total) = cut(&s, 0, 200);
    (!s.is_empty() && s != title).then(|| if total > 200 { short + "…" } else { short })
}

pub(super) fn load_call(r: &Row) -> rusqlite::Result<RunCall> {
    // Replay must still see the call's state so a completed write is never repeated.
    call_history::load(r, call_history::Payload::Diagnostics)
}
pub fn calls(c: &Connection, run: &str) -> Result<Vec<RunCall>> {
    call_history::list(c, run, call_history::Payload::Diagnostics)
}
/// The rest of a result that was too long to show, from any of this agent's work in the same
/// conversation: its session may still mention an earlier one.
pub fn output(c: &Connection, run: &str, id: &str, offset: usize, limit: usize) -> Result<Value> {
    let snapshot = c.unchecked_transaction()?;
    let (name, source, output): (String, String, Option<String>) = snapshot
        .query_row(
            "SELECT c.name,c.run_id,c.output FROM run_calls c JOIN runs r ON r.id=c.run_id JOIN runs now ON now.id=?2
             WHERE c.id=?1 AND c.workspace_id=r.workspace_id AND r.workspace_id=now.workspace_id
               AND r.conversation_id=now.conversation_id AND r.agent_id=now.agent_id",
            [id, run],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?
        .ok_or_else(|| Error::not_found("tool result", id))?;
    if !call_history::may_page(&snapshot, &source, run, &name)? {
        return Err(Error::not_found("tool result", id));
    }
    let output = output.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null);
    let (text, total) = cut(&as_text(&output), offset, limit.clamp(1, SHOWN));
    let next = offset + text.chars().count();
    Ok(
        json!({ "text": untrusted(&name, &text), "offset": offset, "total": total, "next_offset": (next < total).then_some(next) }),
    )
}
// Run history and runs.output are shared surfaces. Private results belong to the requesting turn.
pub(super) fn save_output(tx: &Tx, id: &str, out: &str) -> Result<()> {
    tx.execute(
        "UPDATE run_calls SET output=? WHERE id=? AND name NOT IN (?,?,?,?,?)",
        params![out, id, super::FOLLOW_UPS, crate::agent::profile_proposal::OP, DISCOVER, LIST, READ],
    )?;
    Ok(())
}

pub(crate) fn project_called(db: &Connection, run: &str, turn: u32) -> Result<bool> {
    Ok(db
        .prepare_cached("SELECT 1 FROM run_calls WHERE run_id=? AND turn=? AND name IN (?,?,?)")?
        .exists(params![run, turn, DISCOVER, LIST, READ])?)
}

pub(crate) fn project_name(flat: &str) -> Option<&'static str> {
    [DISCOVER, LIST, READ].into_iter().find(|name| name.replace('.', "_") == flat)
}

pub(crate) fn object_input(input: Value) -> Value {
    if let Value::String(s) = &input
        && let Ok(object @ Value::Object(_)) = serde_json::from_str(s)
    {
        return object;
    }
    input
}

impl Toolbox {
    /// Scoped reads leave a receipt without input, an input-derived digest, or output. They are
    /// always checked afresh and never routed through the saved-result or approval paths.
    pub(super) async fn project(&self, name: &str, input: Value) -> Result<Value> {
        let denied = || Error::new(Code::Denied, "This piece of work may not use that tool.");
        let stopped = || Error::new(Code::Cancelled, "This work was stopped.");
        let writer = self.writer.as_ref().ok_or_else(denied)?;
        let op = self.ctx.k.ops().get(name).ok_or_else(denied)?;
        let id = new_id("call");
        let provider = writer.provider();
        self.ctx.write(|tx| {
            if !crate::run::holds(tx, &self.run_id, self.turn)? {
                return Err(stopped());
            }
            let run = crate::run::get(tx, &self.run_id)?;
            // Do this before dispatch, even for a call that fails. The runtime can already
            // have the model's arguments, and a crash must not make its session resumable.
            crate::session::drop_all(tx, &run.conversation_id, Some(&run.agent_id), provider.as_deref())?;
            tx.execute(
                "INSERT INTO run_calls(id,workspace_id,run_id,turn,name,title,effect,idempotent,digest,input,state,created_at,updated_at)
                 VALUES(?1,?2,?3,?4,?5,?6,'read',0,'','{}','started',?7,?7)",
                params![id, run.workspace_id, self.run_id, self.turn, name, op.spec.title, tx.now],
            )?;
            Ok(())
        })?;

        let ctx = self.scope.guarded(&self.ctx, name).with_tool_call(&id);
        let attempt = async {
            if !self.callable(&op.spec) {
                return Err(denied());
            }
            self.check_tool(name)?;
            let check = folder_access::delivery_check(&ctx, name)?;
            let value = ctx.call(name, input).await?;
            Ok((check, value))
        }
        .await;
        let event = if attempt.is_ok() { CallEvent::Finish } else { CallEvent::Fail };
        self.ctx.write(|tx| {
            if !crate::run::holds(tx, &self.run_id, self.turn)? {
                return Err(stopped());
            }
            tx.advance::<CallMachine>(&id, event, None)?;
            Ok(())
        })?;
        // Keep errors free of file names, schema values and approval details, even when they
        // came from generic dispatch. Only this successful invocation can deliver its result.
        let (check, value) = attempt.map_err(|e: Error| {
            let code = if e.code == Code::ApprovalRequired { Code::Denied } else { e.code };
            Error::new(code, "This project folder or file is unavailable in this chat.")
        })?;
        let value = json!(shown(name, &value));
        check()?;
        self.check_tool(name)?;
        Ok(value)
    }
}
/// The owner answered: the call the agent made has its ending.
pub fn settle_asked(tx: &Tx, a: &Approval) -> Result<()> {
    let mut q = tx
        .prepare_cached("SELECT * FROM run_calls WHERE workspace_id=? AND approval_id=? AND state='asked'")?;
    let calls: Vec<RunCall> =
        q.query_map([&a.workspace_id, &a.id], load_call)?.collect::<rusqlite::Result<_>>()?;
    for mut call in calls {
        let ok = a.state == ApprovalState::Done;
        let out = a.result.clone().unwrap_or_else(|| json!({ "state": a.state }));
        save_output(tx, &call.id, &out.to_string())?;
        tx.advance::<CallMachine>(&call.id, if ok { CallEvent::Finish } else { CallEvent::Fail }, None)?;
        if !ok {
            call.state = CallState::Failed;
            let run = crate::run::get(tx, &call.run_id)?;
            outside::ask(tx, &run, &call)?;
        }
    }
    Ok(())
}
/// After a crash: calls that were running have no known ending, and finished ones must not repeat.
/// Results still on their way are not kept.
pub fn lose_open(tx: &Tx, run: &str, why: &str) -> Result<()> {
    for c in calls(tx, run)?.iter().filter(|c| c.state == CallState::Started) {
        tx.advance::<CallMachine>(&c.id, CallEvent::Lose, Some(why))?;
    }
    Ok(())
}
/// A call whose receipt may need review, including work carried out by an approval job.
pub fn cut_off(c: &Connection, run: &str, id: &str) -> Result<Option<RunCall>> {
    Ok(c.prepare_cached(
        "SELECT * FROM run_calls WHERE run_id=? AND id=? AND (
           state IN ('lost','asked') OR state='failed' AND (replay=1 OR approval_id IS NOT NULL)
         )",
    )?
    .query_row([run, id], load_call)
    .optional()?)
}
/// The turn broke off. What its calls had set going outside is asked about in the conversation.
pub fn lose_turn(tx: &Tx, run: &str, turn: u32) -> Result<Vec<RunCall>> {
    let mut q =
        tx.prepare_cached("SELECT * FROM run_calls WHERE run_id=? AND turn=? ORDER BY created_at, id")?;
    let all: Vec<RunCall> = q.query_map(params![run, turn], load_call)?.collect::<rusqlite::Result<_>>()?;
    for c in all.iter().filter(|c| c.state == CallState::Started) {
        tx.advance::<CallMachine>(&c.id, CallEvent::Lose, Some("Chausar stopped"))?;
    }
    tx.execute(
        "UPDATE run_calls SET replay=1 WHERE run_id=? AND turn=? AND effect NOT IN ('read','fetch')",
        params![run, turn],
    )?;
    let mut q =
        tx.prepare_cached("SELECT * FROM run_calls WHERE run_id=? AND turn=? ORDER BY created_at, id")?;
    let mut all: Vec<RunCall> =
        q.query_map(params![run, turn], load_call)?.collect::<rusqlite::Result<_>>()?;
    // A restarted model neither has the private result nor may assume the grant is still valid.
    all.retain(|call| !is_tool(&call.name));
    let run = crate::run::get(tx, run)?;
    for c in &all {
        outside::ask(tx, &run, c)?;
    }
    Ok(all)
}
