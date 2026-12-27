//! The suggestion is arbitrary. A receipt for the same tool, or even a successful
//! substep, cannot prove that the entire suggestion succeeded. Keep the attempt
//! on its own workspace's insight. Only a returned result can finish it as done.

use super::{Insight, InsightEvent, InsightMachine, get, step};
use chausar_kernel::{Code, Ctx, Error, Result, Tx, new_id};
use rusqlite::params;
use serde_json::{Value, json};

pub(super) fn unknown() -> Error {
    Error::new(Code::Uncertain, "Chausar could not confirm whether this step happened. It will not run again.")
        .recovery("Check Activity and the original record or service. Mark the finding done if the step happened, or dismiss it if it did not.")
}

fn save(tx: &Tx, ws: &str, id: &str, event: InsightEvent, result: &Value) -> Result<()> {
    if tx.execute(
        "UPDATE insights SET result=? WHERE workspace_id=? AND id=?",
        params![result.to_string(), ws, id],
    )? == 0
    {
        return Err(Error::not_found("insight", id));
    }
    tx.advance::<InsightMachine>(id, event, None)?;
    Ok(())
}

fn interrupted() -> Value {
    let e = unknown();
    json!({"ok": false, "code": e.code, "error": e.message, "recovery": e.recovery})
}

/// Startup also covers old acting rows without evidence. A file can arrive
/// without receipts, so a missing receipt is never permission to try again.
pub(crate) fn recover(tx: &Tx, workspace: Option<&str>) -> Result<()> {
    let mut q = tx.prepare(
        "SELECT workspace_id,id FROM insights WHERE state='acting' AND (?1 IS NULL OR workspace_id=?1)",
    )?;
    let rows = q
        .query_map([workspace], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (ws, id) in rows {
        let result = get(tx, &ws, &id)?.result.unwrap_or_default();
        let mut review = interrupted();
        review["attempt"] = result["attempt"].clone();
        save(tx, &ws, &id, InsightEvent::Interrupt, &review)?;
    }
    Ok(())
}

struct Attempt<'a> {
    c: &'a Ctx,
    ws: &'a str,
    id: &'a str,
    evidence: Value,
    pending: bool,
}

impl<'a> Attempt<'a> {
    fn begin(c: &'a Ctx, insight: &'a Insight, op: &str, input: &Value) -> Result<Self> {
        let ws = c.workspace()?;
        let id = insight.id.as_str();
        let evidence = json!({
            "id":new_id("attempt"), "op":op, "started_at":c.k.now(),
            "input_sha256":crate::util::sha256_hex(&serde_json::to_vec(input)?)
        });
        c.write(|tx| {
            if get(tx, ws, id)?.suggestion != insight.suggestion {
                return Err(Error::conflict("The suggested step changed. Review it again."));
            }
            save(tx, ws, id, InsightEvent::Act, &json!({"attempt":evidence}))
        })?;
        Ok(Self { c, ws, id, evidence, pending: true })
    }

    fn finish(&mut self, event: InsightEvent, mut result: Value) -> Result<()> {
        result["attempt"] = self.evidence.clone();
        self.c.write(|tx| {
            let current = get(tx, self.ws, self.id)?;
            if current.state != "acting" || current.result.unwrap_or_default()["attempt"] != self.evidence {
                return Err(unknown());
            }
            save(tx, self.ws, self.id, event, &result)
        })?;
        self.pending = false;
        Ok(())
    }
}

// The outer operation can time out or be cancelled while its nested call is
// pending. Don't leave it invisible until the next restart.
impl Drop for Attempt<'_> {
    fn drop(&mut self) {
        if self.pending
            && let Err(e) = self.finish(InsightEvent::Interrupt, interrupted())
        {
            tracing::warn!(insight = self.id, error = %e, "could not record interrupted insight");
        }
    }
}

pub async fn act(c: &Ctx, id: &str) -> Result<Insight> {
    let (insight, op, input) = step(c, id).await?;
    let mut attempt = Attempt::begin(c, &insight, &op, &input)?;
    match Box::pin(c.call(&op, input)).await {
        Ok(output) => {
            attempt.finish(InsightEvent::Succeed, json!({"ok":true, "output":output}))?;
            c.read(|db| get(db, attempt.ws, id))
        }
        Err(e) => {
            let (event, result) = match e.code {
                Code::ApprovalRequired => {
                    // Answering the nested request can still run it independently.
                    let pending = Error::new(Code::ApprovalRequired, "This step needs a separate approval.")
                        .recovery("Check the request and its outcome before settling this finding.");
                    (
                        InsightEvent::Interrupt,
                        json!({
                            "ok": false, "code": pending.code, "error": pending.message, "recovery": pending.recovery,
                            "approval_id": e.data.as_ref().and_then(|data| data["approval_id"].as_str())
                        }),
                    )
                }
                Code::Uncertain | Code::Timeout | Code::Cancelled | Code::Internal | Code::Unavailable => {
                    let mut review = interrupted();
                    if let Some(receipt) = e.data.as_ref().and_then(|data| data["receipt_id"].as_str()) {
                        review["receipt_id"] = json!(receipt);
                    }
                    (InsightEvent::Interrupt, review)
                }
                _ => (InsightEvent::Fail, json!({"ok": false, "error": e.message, "code": e.code})),
            };
            attempt.finish(event, result)?;
            Err(e)
        }
    }
}
