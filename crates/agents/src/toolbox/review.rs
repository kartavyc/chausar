use super::{REVOKED, Toolbox, profile_allows};
use chausar_kernel::{Code, Ctx, Error, Result, ToolSpec};
use rusqlite::{Connection, params};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::Mutex;

/// The oldest admission for each successful model read. Repeating a read
/// cannot clear the verdict's dependence on the earlier result.
#[derive(Default)]
pub(super) struct Reads(Mutex<BTreeMap<String, i64>>);

impl Toolbox {
    pub(super) async fn call_for_review(
        &self,
        ctx: Ctx,
        name: &str,
        spec: &ToolSpec,
        input: Value,
    ) -> Result<Value> {
        self.check_reviewer()?;
        let mark = self.ctx.read(crate::forget::mark)?;
        self.check_tool(name)?;
        // The reviewer's looking around is not part of the work it reviews.
        let result = ctx.without_optional_fetches().call(name, input).await;
        self.check_reviewer()?;
        let read = result.is_ok();
        let shown = self.say("", spec, result, None)?;
        if read {
            self.ctx.read(|db| {
                if self.review_grant_survives(db, name, mark)? {
                    Ok(())
                } else {
                    Err(Error::new(Code::Denied, REVOKED))
                }
            })?;
            let mut reads = self.review_reads.0.lock().unwrap_or_else(|p| p.into_inner());
            let first = reads.entry(name.to_owned()).or_insert(mark);
            *first = (*first).min(mark);
        }
        Ok(shown)
    }

    /// Call under the report writer transaction so a profile edit and verdict
    /// commit are ordered even if they arrive together.
    pub(crate) fn review_reads_revoked(&self, db: &Connection) -> Result<bool> {
        let reads = self.review_reads.0.lock().unwrap_or_else(|p| p.into_inner());
        for (name, &mark) in reads.iter() {
            if !self.review_grant_survives(db, name, mark)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn review_grant_survives(&self, db: &Connection, name: &str, mark: i64) -> Result<bool> {
        match self.scope.check(db, name) {
            Ok(()) => {}
            Err(e) if matches!(e.code, Code::Denied | Code::Cancelled) => return Ok(false),
            Err(e) => return Err(e),
        }
        let agent = self.ctx.actor.agent_id().ok_or_else(|| Error::internal("review has no agent"))?;
        let mut edits = db.prepare_cached(
            "SELECT data->'$.tools' FROM events WHERE entity_id=? AND seq>? AND topic='agents'
               AND kind='updated' AND json_type(data, '$.tools')='array'",
        )?;
        let ceilings = edits.query_map(params![agent, mark], |row| row.get::<_, String>(0))?;
        for ceiling in ceilings {
            let tools: Vec<String> = serde_json::from_str(&ceiling?)?;
            if !profile_allows(&tools, name) {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
