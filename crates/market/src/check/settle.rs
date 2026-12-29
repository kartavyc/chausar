//! A reply can start a workflow that asks an agent in the background. The agents.run job
//! only starts that turn. It can be done and the workflow waiting while the agent still
//! needs this scenario step's scripted answer.

use chausar_kernel::Kernel;
use std::time::Duration;

/// Take one snapshot so work cannot move from a job to a run or an event between reads.
/// A smaller checking engine may have neither workflows nor agents.
fn busy_query(k: &Kernel) -> String {
    let mut sql = String::from(
        "SELECT EXISTS(SELECT 1 FROM event_cursors WHERE seq<(SELECT coalesce(max(seq),0) FROM events))
             OR EXISTS(SELECT 1 FROM jobs WHERE state='running'
                       OR (state='queued' AND run_at<=?1)
                       OR (state='waiting' AND run_at>0 AND run_at<=?1))",
    );
    if k.ops().get("workflows.runs").is_some() {
        sql.push_str(" OR EXISTS(SELECT 1 FROM workflow_runs WHERE state IN ('queued','running'))");
    }
    if k.ops().get("runs.list").is_some() {
        sql.push_str(" OR EXISTS(SELECT 1 FROM runs WHERE state IN ('queued','working','checking'))");
    }
    sql
}

pub(super) async fn settle_runs(k: &Kernel) -> Result<(), String> {
    let sql = busy_query(k);
    let mut quiet = 0;
    for _ in 0..4800 {
        let busy: bool = k
            .db()
            .read(|db| Ok(db.prepare_cached(&sql)?.query_row([k.now()], |row| row.get(0))?))
            .map_err(|e| e.message)?;
        if busy {
            quiet = 0;
        } else {
            quiet += 1;
            if quiet >= 3 {
                return Ok(());
            }
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    Err("The work this step started did not settle within two minutes.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chausar_kernel::testkit;
    use chausar_providers::testkit::{Scripted, Step, module};
    use serde_json::json;
    use tokio::time::timeout;

    #[tokio::test]
    async fn a_background_turn_keeps_its_scenario_step_after_the_job_finishes() {
        let model = Scripted::new([Step::Hang]);
        let k =
            testkit::kernel(vec![Box::new(module(model.clone())), Box::new(chausar_agents::Agents)]).await;
        let c = testkit::owner(&k);
        let ask =
            c.call("agents.ask", json!({"background": true, "prompt": "Read the reply."})).await.unwrap();
        testkit::eventually("the model to start and its kickoff job to finish", || {
            model.last().is_some()
                && k.db()
                    .read(|db| {
                        Ok(db.query_row(
                            "SELECT EXISTS(SELECT 1 FROM jobs WHERE kind='agents.run' AND state='done')",
                            [],
                            |r| r.get(0),
                        )?)
                    })
                    .unwrap()
        })
        .await;

        assert!(timeout(Duration::from_millis(250), settle_runs(&k)).await.is_err());
        c.call("runs.stop", json!({"id": ask["run_id"]})).await.unwrap();
        timeout(Duration::from_secs(10), settle_runs(&k)).await.unwrap().unwrap();
        k.shutdown().await;
    }
}
