//! Steps done again for each item or until something is true.

use super::*;

impl Flow<'_, '_> {
    // ---- loops ----------------------------------------------------------------------------

    pub(super) fn keep_rounds(&self, each: &mut Step, old: &Step) -> Result<()> {
        each.input.clone_from(&old.input);
        each.progress.clone_from(&old.progress);
        self.tx.execute(
            "INSERT INTO workflow_rounds(step_id,n,result,error,started_at,finished_at)
             SELECT ?1,n,result,error,started_at,finished_at FROM workflow_rounds WHERE step_id=?2",
            params![each.id, old.id],
        )?;
        Ok(())
    }

    /// Install the verified checkpoint before this attempt can be admitted from the queue.
    pub(in crate::engine) fn keep_loop(&mut self, old: &Step) -> Result<()> {
        let mut each = self.place(self.node(&old.node_id)?, &old.iter)?;
        self.keep_rounds(&mut each, old)?;
        each.started_at = old.started_at;
        let wait = Wait::new(WaitKind::Loop, format!("loop:{}", each.id), "Working through the list.");
        self.wait(each, wait)
    }

    pub(super) fn resume_kept_passes(&mut self) -> Result<()> {
        let mut q = self.tx.prepare_cached(
            "SELECT s.*, r.n FROM workflow_steps s JOIN workflow_rounds r ON r.step_id=s.id
             WHERE s.run_id=? AND s.state='waiting' AND s.wait_kind='loop' AND r.finished_at IS NULL
             ORDER BY length(s.iter) DESC, s.rowid, r.n",
        )?;
        let passes = q
            .query_map([&self.run.id], |r| Ok(store::round_iter(&store::load_step(r)?, r.get("n")?)))?
            .collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?;
        for iter in passes {
            self.moved(&iter)?;
        }
        Ok(())
    }

    pub(super) fn each_of(&self, iter: &str) -> Result<(Step, u32)> {
        let (outer, last) = iter.rsplit_once('/').unwrap_or(("", iter));
        let (id, n) = last.split_once(':').unwrap_or((last, "0"));
        let s = self
            .tx
            .prepare_cached("SELECT * FROM workflow_steps WHERE run_id=? AND node_id=? AND iter=?")?
            .query_row([&self.run.id, id, outer], store::load_step)?;
        Ok((s, n.parse().unwrap_or(0)))
    }
    pub(super) fn round_over(&mut self, iter: &str, error: Option<Error>) -> Result<()> {
        let scope = self.scope_of(iter)?;
        let (mut each, n) = self.each_of(iter)?;
        let result = if error.is_some() { Value::Null } else { self.result(iter, scope)? };
        let error = error.map(|e| serde_json::to_string(&e)).transpose()?;
        let counted = self.tx.execute(
            "UPDATE workflow_rounds SET result=?, error=?, finished_at=? WHERE step_id=? AND n=? AND finished_at IS NULL",
            params![result.to_string(), error, self.tx.now, each.id, n],
        )?;
        if counted == 0 {
            return Ok(());
        }
        let p = each.progress.get_or_insert_with(Progress::default);
        p.finished += 1;
        p.failed += u32::from(error.is_some());
        store::put_step(self.tx, &each)?;
        if self.starting.contains(&each.id) { Ok(()) } else { self.rounds(&each.id) }
    }
    /// Start as many rounds as may run at once, or close the loop when there are none left.
    pub(super) fn rounds(&mut self, each_id: &str) -> Result<()> {
        self.starting.insert(each_id.into());
        let r = self.rounds_inner(each_id);
        self.starting.remove(each_id);
        r
    }
    pub(super) fn rounds_inner(&mut self, each_id: &str) -> Result<()> {
        loop {
            let mut each = store::step(self.tx, each_id)?;
            if each.state != StepState::Waiting || !self.active() {
                return Ok(());
            }
            let cfg: EachConfig =
                self.plan.node(self.node(&each.node_id)?).config().map_err(|e| Error::internal(e.0))?;
            let p = each.progress.clone().unwrap_or_default();
            let met = match &cfg.until {
                Some(u) if p.finished > 0 && p.finished == p.started => {
                    match self.until(&each, u, p.finished - 1) {
                        Ok(m) => m,
                        Err(e) => return self.failed(each, e),
                    }
                }
                _ => false,
            };
            if met || p.finished >= p.total {
                let output = self.gathered(&each, &p, met || cfg.until.is_none())?;
                return self.settle(each, Verdict::Done { output, ports: vec!["done".into(), OUT.into()] });
            }
            let width = if cfg.until.is_some() { 1 } else { cfg.concurrency.unwrap_or(1).clamp(1, 20) };
            if p.started >= p.total || p.started - p.finished >= width {
                return Ok(());
            }
            let n = p.started;
            each.progress = Some(Progress { started: n + 1, ..p });
            store::put_step(self.tx, &each)?;
            self.tx.execute(
                "INSERT INTO workflow_rounds(step_id,n,started_at) VALUES(?,?,?)",
                params![each.id, n, self.tx.now],
            )?;
            self.moved(&store::round_iter(&each, n))?;
        }
    }
    pub(super) fn until(&self, each: &Step, u: &ConditionConfig, n: u32) -> Result<bool> {
        let iter = store::round_iter(each, n);
        let mut v = data::values(
            self.tx,
            &self.run,
            &self.plan,
            &iter,
            &data::wanted(&serde_json::to_value(u)?),
            self.tx.now,
        )?;
        let last: Option<String> = self.tx.query_row(
            "SELECT result FROM workflow_rounds WHERE step_id=? AND n=?",
            params![each.id, n],
            |r| r.get(0),
        )?;
        v["item"] = last.map(|s| serde_json::from_str(&s)).transpose()?.unwrap_or(Value::Null);
        v["index"] = json!(n);
        compare::condition(u, &crate::expr::context(&v), self.tx.now)
    }
    pub(super) fn gathered(&self, each: &Step, p: &Progress, met: bool) -> Result<Value> {
        let mut q =
            self.tx.prepare_cached("SELECT result, error FROM workflow_rounds WHERE step_id=? ORDER BY n")?;
        let mut results = vec![];
        for row in
            q.query_map([&each.id], |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?)))?
        {
            let (result, error) = row?;
            results.push(match error {
                Some(e) => {
                    let e: Error = serde_json::from_str(&e)?;
                    json!({"error": {"code": e.code, "message": e.message}})
                }
                None => result.map(|s| serde_json::from_str(&s)).transpose()?.unwrap_or(Value::Null),
            });
        }
        Ok(
            json!({"last": results.last(), "results": results, "count": p.finished, "failed": p.failed, "met": met}),
        )
    }
}
