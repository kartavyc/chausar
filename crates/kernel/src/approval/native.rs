//! Evidence for the one-time allow reply to an approval-backed ACP request.

use crate::{Code, Ctx, Db, Error, NewEvent, Result, Tx};
use rusqlite::{Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const TOOL: &str = "runs.own_tool";
const COLUMN: &str = "native_permission_delivery";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NativePermissionDelivery {
    Waiting,
    Withheld,
    Cancelled,
    Uncertain,
    Sent,
}

use NativePermissionDelivery as Delivery;

pub(super) fn initial(tool: &str, input: &Value) -> Option<&'static str> {
    (tool == TOOL && input["act"]["request_id"].as_str().is_some_and(|id| !id.is_empty()))
        .then_some("waiting")
}

pub(super) fn load(row: &Row) -> rusqlite::Result<Option<Delivery>> {
    if row.get::<_, Option<String>>(COLUMN)?.is_none() {
        return Ok(None);
    }
    crate::enum_col(row, COLUMN).map(Some)
}

/// A live request owns this from the time the approval is created through the ACP writer.
/// The stored state never gives a restarted engine permission to send a reply.
pub struct Reply {
    db: Db,
    actor: String,
    requester: String,
    workspace: String,
    id: String,
    state: Delivery,
}

impl Reply {
    pub fn new(ctx: &Ctx, id: &str) -> Result<Self> {
        Ok(Self {
            db: ctx.k.db().clone(),
            actor: ctx.actor.to_string(),
            requester: serde_json::to_string(&ctx.actor)?,
            workspace: ctx.workspace()?.to_string(),
            id: id.into(),
            state: Delivery::Waiting,
        })
    }

    pub fn approval_id(&self) -> &str {
        &self.id
    }

    /// Commit uncertainty before the writer can expose any bytes. The compare-and-set prevents
    /// a second writer from claiming this approval, even if its original outcome is unknown.
    pub fn begin(&mut self) -> Result<()> {
        if self.state != Delivery::Waiting || !self.save(Delivery::Uncertain)? {
            return Err(Error::new(Code::Cancelled, "This work was stopped."));
        }
        self.state = Delivery::Uncertain;
        Ok(())
    }

    /// Refine the evidence after a normal writer exit. Only the writer can attest to its bytes.
    pub fn finish(mut self, evidence: Delivery) {
        if let Err(error) = self.save(evidence) {
            tracing::warn!(approval = self.id, code = ?error.code, "native permission delivery could not be recorded");
        }
        self.state = evidence;
    }

    fn save(&self, to: Delivery) -> Result<bool> {
        use Delivery::*;
        if !matches!(
            (self.state, to),
            (Waiting, Uncertain) | (Waiting | Uncertain, Withheld | Cancelled) | (Uncertain, Sent)
        ) {
            return Ok(false);
        }
        self.db.write_as(&self.actor, |tx| {
            let changed = tx.execute(
                "UPDATE approvals SET native_permission_delivery=?1, updated_at=?2
                 WHERE id=?3 AND workspace_id=?4 AND tool=?5 AND actor=?6
                 AND native_permission_delivery=?7 AND (?1!='uncertain' OR state='done')",
                params![
                    crate::enum_str(&to)?,
                    tx.now,
                    self.id,
                    self.workspace,
                    TOOL,
                    self.requester,
                    crate::enum_str(&self.state)?
                ],
            )?;
            if changed != 0 {
                updated(tx, &self.workspace, &self.id, to)?;
            }
            Ok(changed != 0)
        })
    }
}

impl Drop for Reply {
    fn drop(&mut self) {
        if self.state == Delivery::Waiting
            && let Err(error) = self.save(Delivery::Cancelled)
        {
            tracing::warn!(approval = self.id, code = ?error.code, "native permission cancellation could not be recorded");
        }
    }
}

fn updated(tx: &Tx, workspace: &str, id: &str, delivery: Delivery) -> Result<()> {
    tx.emit(NewEvent::new(
        workspace,
        "approvals",
        "delivery_changed",
        id,
        json!({"native_permission_delivery": delivery}),
    ))?;
    Ok(())
}

pub(super) fn recover(tx: &Tx) -> Result<()> {
    // Only waiting proves the writer never started. Uncertain survives restart without replay.
    let mut rows = tx.prepare(
        "UPDATE approvals SET native_permission_delivery='cancelled', updated_at=?
         WHERE native_permission_delivery='waiting' RETURNING id, workspace_id",
    )?;
    let cancelled: Vec<(String, String)> =
        rows.query_map([tx.now], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    for (id, workspace) in cancelled {
        updated(tx, &workspace, &id, Delivery::Cancelled)?;
    }
    Ok(())
}
