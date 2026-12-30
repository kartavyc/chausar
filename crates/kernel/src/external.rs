//! Receipts for anything the outside world can notice.
//!
//! The intent is committed before the call and the outcome after it. A crash or timeout in between
//! leaves the receipt `uncertain`, and nothing repeats an uncertain action: someone (a connector's
//! `reconcile`, or the owner) first finds out what happened.

use crate::clock::Ms;
use crate::db::{Tx, json_col, new_id};
use crate::error::{Code, Error, Result};
use crate::event::NewEvent;
use crate::kernel::Ctx;
use rusqlite::{OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::future::Future;

crate::machine! {
    /// One external action and what we know about its outcome.
    ReceiptMachine: "receipt" on "receipts";
    states ReceiptState {
        Sending = "sending" ("On its way."),
        Confirmed = "confirmed" final ("It happened, and we have the other side's reference."),
        Failed = "failed" ("It did not happen."),
        Uncertain = "uncertain" ("We cannot tell whether it happened. It will not be repeated until that is settled."),
        NotDone = "not_done" ("Checked: it did not happen."),
    }
    events ReceiptEvent { Confirm = "confirm", Fail = "fail", LoseTrack = "lose_track", FoundDone = "found_done", FoundNotDone = "found_not_done", TryAgain = "try_again" }
    Sending: Confirm => Confirmed, Fail => Failed, LoseTrack => Uncertain;
    Uncertain: FoundDone => Confirmed, FoundNotDone => NotDone;
    Failed: TryAgain => Sending;
    NotDone: TryAgain => Sending;
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Receipt {
    pub id: String,
    pub workspace_id: Option<String>,
    /// Operation or tool that did it.
    pub tool: String,
    /// Same key, same real-world action.
    pub key: String,
    pub summary: String,
    pub request: Value,
    pub state: ReceiptState,
    /// The other side's reference or answer.
    pub response: Option<Value>,
    pub error: Option<String>,
    pub attempts: u32,
    /// The agent or workflow run that did it, and which workflow step.
    pub run_id: Option<String>,
    pub step: Option<String>,
    pub created_at: Ms,
    pub updated_at: Ms,
}
fn load(r: &rusqlite::Row) -> rusqlite::Result<Receipt> {
    Ok(Receipt {
        id: r.get("id")?,
        workspace_id: r.get("workspace_id")?,
        tool: r.get("tool")?,
        key: r.get("key")?,
        summary: r.get("summary")?,
        request: json_col(r, "request")?,
        state: crate::db::enum_col(r, "state")?,
        response: r.get::<_, Option<String>>("response")?.and_then(|s| serde_json::from_str(&s).ok()),
        error: r.get("error")?,
        attempts: r.get("attempts")?,
        run_id: r.get("run_id")?,
        step: r.get("step")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
    })
}
pub fn get(c: &rusqlite::Connection, id: &str) -> Result<Receipt> {
    c.query_row("SELECT * FROM receipts WHERE id=?", [id], load)
        .optional()?
        .ok_or_else(|| Error::not_found("receipt", id))
}
pub fn list(
    c: &rusqlite::Connection,
    ws: &str,
    state: Option<ReceiptState>,
    limit: usize,
) -> Result<Vec<Receipt>> {
    let mut q = c.prepare_cached("SELECT * FROM receipts WHERE workspace_id=?1 AND (?2 IS NULL OR state=?2) ORDER BY created_at DESC LIMIT ?3")?;
    Ok(q.query_map(params![ws, state.map(ReceiptState::as_str), limit as i64], load)?
        .collect::<rusqlite::Result<_>>()?)
}

/// Everything one run did outside, oldest first.
pub fn of_run(c: &rusqlite::Connection, run_id: &str) -> Result<Vec<Receipt>> {
    let mut q = c.prepare_cached("SELECT * FROM receipts WHERE run_id=? ORDER BY created_at")?;
    Ok(q.query_map([run_id], load)?.collect::<rusqlite::Result<_>>()?)
}

/// One attempt at an outside action, made by one tool call.
#[derive(Debug, Clone)]
pub struct Attempt {
    pub receipt: Receipt,
    /// Which of the receipt's attempts it was.
    pub number: u32,
}
impl Attempt {
    /// What became of this attempt. A later one only starts once this one is known not to have
    /// happened, so its outcome is never taken for this one's.
    pub fn state(&self) -> ReceiptState {
        if self.receipt.attempts > self.number { ReceiptState::NotDone } else { self.receipt.state }
    }
}
/// What one tool call of one run set going outside, oldest first. Only what was written down when
/// it left counts: never a receipt that merely looks like it.
pub fn of_call(c: &rusqlite::Connection, ws: &str, run_id: &str, call_id: &str) -> Result<Vec<Attempt>> {
    let mut q = c.prepare_cached(
        "SELECT r.*, a.attempt AS call_attempt FROM receipt_calls a JOIN receipts r ON r.id=a.receipt_id
         WHERE a.call_id=?1 AND a.run_id=?2 AND a.workspace_id=?3 AND r.workspace_id=?3 ORDER BY a.at, a.rowid",
    )?;
    let rows = q.query_map([call_id, run_id, ws], |r| {
        Ok(Attempt { receipt: load(r)?, number: r.get("call_attempt")? })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
/// The runs and tool calls that made an attempt at this action.
pub fn callers(c: &rusqlite::Connection, id: &str) -> Result<Vec<(String, String)>> {
    let mut q =
        c.prepare_cached("SELECT run_id, call_id FROM receipt_calls WHERE receipt_id=? ORDER BY at, rowid")?;
    Ok(q.query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
}

/// What an adapter reports about a dispatch.
pub enum Dispatch {
    /// Accepted, with whatever proves it (message id, payment link id).
    Confirmed(Value),
    /// Refused before anything happened; safe to correct and repeat.
    Rejected(Error),
    /// Timed out or the connection dropped after we had sent it.
    Unknown(String),
}

pub fn uncertain(r: &Receipt) -> Error {
    if r.key.starts_with("verified:") {
        return Error::new(Code::Uncertain, format!("We can't confirm whether this happened: {}", r.summary))
            .recovery("Check the status through the connected service. Do not send it again.")
            .data(serde_json::json!({ "receipt_id": r.id }));
    }
    Error::new(Code::Uncertain, format!("We can't confirm whether this happened: {}", r.summary))
        .recovery("Check the other service, then mark it as done or not done. Chausar will not repeat it until then.")
        .data(serde_json::json!({ "receipt_id": r.id }))
}

pub type ReceiptCheck = fn(&Receipt, &Value) -> Result<()>;

#[derive(Default)]
pub struct ReceiptOptions {
    pub payment: Option<crate::policy::spending::Payment>,
    pub project: Option<fn(&str, &Value) -> Value>,
}

impl Ctx {
    /// Perform one external action exactly as many times as we can prove is safe.
    ///
    /// `key` identifies the real-world action (for example `email:{draft_id}:{version}`). A confirmed
    /// key returns its saved response without calling `f` again. Reserve the `verified:` prefix
    /// for actions that only the owning connector may settle with provider evidence.
    pub async fn external<F, Fut>(
        &self,
        tool: &str,
        key: &str,
        summary: &str,
        request: Value,
        f: F,
    ) -> Result<Receipt>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Dispatch>,
    {
        self.external_with_approval_result(tool, key, summary, request, None, f).await
    }

    /// Use a projection only when this receipt proves the entire operation succeeded.
    /// The approval and provider response then commit together, even if the worker stops
    /// before returning. Nested calls and multi-step operations keep their own completion.
    pub async fn external_with_approval_result<F, Fut>(
        &self,
        tool: &str,
        key: &str,
        summary: &str,
        request: Value,
        project: Option<fn(&str, &Value) -> Value>,
        f: F,
    ) -> Result<Receipt>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Dispatch>,
    {
        self.external_with_options(tool, key, summary, request, ReceiptOptions { payment: None, project }, f)
            .await
    }

    /// As `external`, with a payment reservation or a projection proving the complete operation.
    pub async fn external_with_options<F, Fut>(
        &self,
        tool: &str,
        key: &str,
        summary: &str,
        request: Value,
        options: ReceiptOptions,
        f: F,
    ) -> Result<Receipt>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Dispatch>,
    {
        self.external_checked(tool, key, summary, request, options, None, f).await
    }

    /// A connector may bind a key to a specific request and account. Check the old
    /// intent under the same lock as retry admission, including after owner review.
    #[allow(clippy::too_many_arguments)]
    pub async fn external_checked<F, Fut>(
        &self,
        tool: &str,
        key: &str,
        summary: &str,
        request: Value,
        options: ReceiptOptions,
        check: Option<ReceiptCheck>,
        f: F,
    ) -> Result<Receipt>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Dispatch>,
    {
        let ReceiptOptions { payment, project } = options;
        let ws = self.workspace_opt();
        let prepared = self.k.db().write_as(&self.actor.to_string(), |tx| {
            self.check_action(tx)?;
            let old = tx
                .query_row("SELECT * FROM receipts WHERE coalesce(workspace_id,'')=coalesce(?,'') AND key=?", params![ws, key], load)
                .optional()?;
            if let (Some(check), Some(r)) = (check, &old) {
                check(r, &request)?;
            }
            match old {
                Some(r) => match r.state {
                    ReceiptState::Confirmed if payment.is_some() && (r.tool != tool || r.request != request) => {
                        Err(Error::conflict("This key was used for a different payment."))
                    }
                    ReceiptState::Confirmed => Ok(Err(r)),
                    ReceiptState::Sending | ReceiptState::Uncertain => Err(uncertain(&r)),
                    ReceiptState::Failed | ReceiptState::NotDone => {
                        self.hold_first(tx)?;
                        // Only a proven failure can reach this branch. Check the new
                        // attempt in today's period, with today's price and limit.
                        tx.execute("DELETE FROM account_payments WHERE receipt_id=?", [&r.id])?;
                        if let Some(payment) = &payment {
                            payment.reserve(tx, &r.id)?;
                        }
                        tx.execute("UPDATE receipts SET attempts=attempts+1, request=?, summary=?, error=NULL WHERE id=?", params![request.to_string(), summary, r.id])?;
                        if check.is_some() {
                            // Attribute an eventual provider event to the run making this attempt.
                            tx.execute("UPDATE receipts SET run_id=?,step=? WHERE id=?", params![self.actor.run_id(), self.actor.step(), r.id])?;
                        }
                        tx.advance::<ReceiptMachine>(&r.id, ReceiptEvent::TryAgain, None)?;
                        self.remember_call(tx, &r.id, r.attempts + 1)?;
                        Ok(Ok(r.id))
                    }
                },
                None => {
                    self.hold_first(tx)?;
                    let id = new_id("rct");
                    if let Some(payment) = &payment {
                        payment.reserve(tx, &id)?;
                    }
                    tx.execute(
                        "INSERT INTO receipts(id,workspace_id,tool,key,summary,request,state,attempts,run_id,step,created_at,updated_at) VALUES(?,?,?,?,?,?,'sending',1,?,?,?,?)",
                        params![id, ws, tool, key, summary, request.to_string(), self.actor.run_id(), self.actor.step(), tx.now, tx.now],
                    )?;
                    self.remember_call(tx, &id, 1)?;
                    tx.emit(NewEvent { workspace_id: ws.clone(), topic: "receipts".into(), kind: "created".into(), entity_id: id.clone(), data: serde_json::json!({"tool": tool, "summary": summary}) })?;
                    Ok(Ok(id))
                }
            }
        })?;
        // From here on it leaves, or has already left: the yes was held to what it was about for the
        // last time. What the act itself changes must not read as "changed, so nothing was done".
        self.acting();
        let id = match prepared {
            Ok(id) => id,
            Err(done) => return Ok(done),
        };
        // A dropped call leaves an uncertain receipt, even while the recovery mark is being
        // written. A crash leaves it `sending` and startup makes it uncertain.
        let mut listening = Listening { ctx: self, id: Some(&id) };
        // How far the data has come is kept outside it before anything leaves, so a copy made
        // before this, put back, is noticed and does not send it again (`mark`).
        let k = self.k.clone();
        let marked = tokio::task::spawn_blocking(move || crate::mark::write(&k))
            .await
            .map_err(|e| Error::internal(e.to_string()))
            .and_then(|r| r);
        // The recovery mark can take time. If permission changed while it was
        // being written, the callback has not run and we can prove a failure.
        if let Err(e) = marked.and_then(|()| self.read(|db| self.check_action(db))) {
            self.k.db().write_as(&self.actor.to_string(), |tx| {
                tx.advance::<ReceiptMachine>(&id, ReceiptEvent::Fail, Some(&e.message))
            })?;
            listening.id = None;
            return Err(e);
        }
        let outcome = f().await;
        self.k.db().write_as(&self.actor.to_string(), |tx| match &outcome {
            Dispatch::Confirmed(v) => {
                tx.execute("UPDATE receipts SET response=? WHERE id=?", params![v.to_string(), id])?;
                tx.advance::<ReceiptMachine>(&id, ReceiptEvent::Confirm, None)?;
                if let (Some(project), Some(approval)) = (project, self.approval())
                    && let Some(approved) = crate::approval::find(tx, approval)?
                    && ws.as_deref() == Some(approved.workspace_id.as_str())
                    && approved.actor == self.actor
                    && approved.tool == tool
                    && approved.state == crate::approval::ApprovalState::Approved
                {
                    // A retry can reuse a receipt ID. Never use another tool's result as proof.
                    let proof = get(tx, &id)?;
                    if proof.tool == tool && proof.request == request {
                        crate::approval::complete(tx, approval, &Ok(project(&id, v)))?;
                    }
                }
                Ok(())
            }
            Dispatch::Rejected(e) => {
                tx.execute("UPDATE receipts SET error=? WHERE id=?", params![e.message, id])?;
                tx.advance::<ReceiptMachine>(&id, ReceiptEvent::Fail, Some(&e.message))?;
                Ok(())
            }
            Dispatch::Unknown(why) => {
                tx.execute("UPDATE receipts SET error=? WHERE id=?", params![why, id])?;
                tx.advance::<ReceiptMachine>(&id, ReceiptEvent::LoseTrack, Some(why))?;
                Ok(())
            }
        })?;
        listening.id = None;
        let receipt = self.k.db().read(|c| get(c, &id))?;
        match outcome {
            Dispatch::Confirmed(_) => Ok(receipt),
            Dispatch::Rejected(e) => Err(e),
            Dispatch::Unknown(_) => Err(uncertain(&receipt)),
        }
    }
}

impl Ctx {
    /// Written with the intent, before anything leaves, so a crash cannot part a call from its receipt.
    fn remember_call(&self, tx: &Tx, receipt: &str, attempt: u32) -> Result<()> {
        let (Some(call), Some(run), Some(ws)) =
            (self.tool_call(), self.actor.agent_id().and(self.actor.run_id()), self.workspace_opt())
        else {
            return Ok(());
        };
        tx.execute(
            "INSERT INTO receipt_calls(call_id,receipt_id,attempt,run_id,workspace_id,at) VALUES(?,?,?,?,?,?)
             ON CONFLICT(call_id,receipt_id) DO UPDATE SET attempt=excluded.attempt",
            params![call, receipt, attempt, run, ws, tx.now],
        )?;
        Ok(())
    }
}

struct Listening<'a> {
    ctx: &'a Ctx,
    id: Option<&'a str>,
}
impl Drop for Listening<'_> {
    fn drop(&mut self) {
        let Some(id) = self.id else { return };
        // Recording the outcome of a committed intent cannot depend on the caller's current grants.
        let lost = self.ctx.k.db().write_as(&self.ctx.actor.to_string(), |tx| {
            tx.advance::<ReceiptMachine>(
                id,
                ReceiptEvent::LoseTrack,
                Some("Stopped before the answer arrived"),
            )
        });
        if let Err(e) = lost {
            tracing::error!(receipt = %id, error = ?e, "could not mark a dropped action as uncertain");
        }
    }
}

/// Settle an uncertain receipt after someone checked the other side.
pub fn settle(tx: &Tx, id: &str, happened: bool, note: Option<&str>) -> Result<Receipt> {
    tx.advance::<ReceiptMachine>(
        id,
        if happened { ReceiptEvent::FoundDone } else { ReceiptEvent::FoundNotDone },
        note,
    )?;
    tx.wake_jobs(&format!("receipt:{id}"))?;
    get(tx, id)
}

/// On startup nothing can still be in flight: whatever was `sending` has an unknown outcome.
pub(crate) fn recover(tx: &Tx) -> Result<usize> {
    let ids: Vec<String> = {
        let mut q = tx.prepare("SELECT id FROM receipts WHERE state='sending'")?;
        q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
    };
    for id in &ids {
        tx.advance::<ReceiptMachine>(
            id,
            ReceiptEvent::LoseTrack,
            Some("Chausar stopped before the answer arrived"),
        )?;
    }
    Ok(ids.len())
}
