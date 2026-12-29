//! Tool attempts are charged at the host, before discovery, validation or dispatch.
//! The same transaction checks the whole family and increments just this worker.
//! Stream events are observations: some adapters omit them or emit several per call.
use super::{Connection, Result, Tx, family_used};
use chausar_kernel::{Code, Error};
use rusqlite::params;

pub(crate) const LIMIT: &str = "This work reached its tool call limit.";
pub(crate) const FAMILY: &str = "The whole job reached its shared tool call limit.";
pub(crate) const REVIEW: &str =
    "Check the completed steps before raising the total or asking for something narrower.";

pub(crate) const FAMILY_REVIEW: &str =
    "Check the parent job and its completed steps. Raise the shared total there or start a narrower request.";

pub(crate) fn recovery(reason: &str) -> &'static str {
    if reason == FAMILY { FAMILY_REVIEW } else { REVIEW }
}

const LIMITS: &str = "WITH RECURSIVE chain(id,parent,cap) AS (
 SELECT id,parent_run_id,budget->>'$.tool_calls' FROM runs WHERE id=?1
 UNION ALL SELECT r.id,r.parent_run_id,r.budget->>'$.tool_calls' FROM runs r JOIN chain c ON r.id=c.parent
) SELECT id,cap FROM chain WHERE cap IS NOT NULL";

pub(crate) fn bounded(db: &Connection, id: &str) -> Result<bool> {
    Ok(db.prepare_cached(LIMITS)?.exists([id])?)
}

pub(crate) fn reached(db: &Connection, id: &str) -> Result<Option<&'static str>> {
    let mut stmt = db.prepare_cached(LIMITS)?;
    let mut limits = stmt.query([id])?;
    while let Some(row) = limits.next()? {
        let worker: String = row.get(0)?;
        if family_used(db, &worker)?.tool_calls >= row.get::<_, u32>(1)? {
            return Ok(Some(if id == worker { LIMIT } else { FAMILY }));
        }
    }
    Ok(None)
}

pub(crate) fn charge(tx: &Tx, id: &str) -> Result<()> {
    if let Some(reason) = reached(tx, id)? {
        return Err(Error::new(Code::BudgetExceeded, reason).recovery(recovery(reason)));
    }
    tx.execute(
        "UPDATE runs SET used=json_set(used,'$.tool_calls',min(coalesce(used->>'$.tool_calls',0)+1,4294967295)),updated_at=? WHERE id=?",
        params![tx.now, id],
    )?;
    Ok(())
}
