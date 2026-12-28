//! Recovery of an owner-approved note written by a sequential loop.

use chausar_business::Business;
use chausar_kernel::rusqlite::{Connection, OpenFlags, functions::FunctionFlags};
use chausar_kernel::{Clock, Ctx, Kernel, Module, testkit};
use chausar_workflows::Workflows;
use serde_json::{Value, json};

fn modules() -> Vec<Box<dyn Module>> {
    vec![Box::new(Business), Box::new(Workflows)]
}

async fn op(c: &Ctx, name: &str, input: Value) -> Value {
    c.call(name, input).await.unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

fn interrupt_after_note_commit(k: &Kernel) {
    // The separate reader sees only committed notes. Let the write save its own result, but
    // cut off a later attempt to record it and leave the job and loop unfinished for restart.
    let reader = Connection::open_with_flags(k.db().path(), OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    k.db()
        .write(|tx| {
            tx.create_scalar_function("note_committed", 0, FunctionFlags::SQLITE_UTF8, move |_| {
                reader.query_row("SELECT EXISTS (SELECT 1 FROM objects WHERE type='note')", [], |row| {
                    row.get::<_, bool>(0)
                })
            })?;
            tx.execute_batch(
                "CREATE TEMP TRIGGER interrupt_late_note_result BEFORE UPDATE OF result ON main.approvals
                 WHEN OLD.tool='objects.create' AND note_committed()
                 BEGIN SELECT RAISE(ABORT, 'interrupted approval result'); END;
                 CREATE TEMP TRIGGER interrupt_approved_job BEFORE UPDATE OF state ON main.jobs
                 WHEN OLD.kind='kernel.approved_call' AND NEW.state IN ('done','failed')
                 BEGIN SELECT RAISE(ABORT, 'interrupted approval job'); END;
                 CREATE TEMP TRIGGER interrupt_note_step BEFORE UPDATE OF wait_kind ON main.workflow_steps
                 WHEN OLD.node_id='note' AND OLD.wait_kind='approval' AND NEW.wait_kind IS NULL
                 BEGIN SELECT RAISE(ABORT, 'interrupted workflow step'); END;",
            )?;
            Ok(())
        })
        .unwrap();
}

#[tokio::test]
async fn a_reviewed_note_keeps_its_id_when_the_approval_job_is_interrupted() {
    let k = testkit::kernel(modules()).await;
    let owner = testkit::owner(&k);
    op(
        &owner,
        "permissions.save",
        json!({"policy":{"title":"Review new notes","rule":"ask","scope":{"tools":["objects.create"]}}}),
    )
    .await;
    let run = op(
        &owner,
        "workflows.run",
        json!({"definition":{
            "nodes":[
                {"id":"start","kind":"trigger","config":{"on":"manual"}},
                {"id":"each","kind":"each","config":{"items":["Seedlings"],"concurrency":1}},
                {"id":"note","kind":"tool","config":{"tool":"objects.create","input":{
                    "type":"note","fields":{"title":"{{ item }}","body":"Check the trays."}
                }}},
                {"id":"end","kind":"end","config":{"result":"{{ nodes.each.output.results }}"}}
            ],
            "edges":[{"from":"start","to":"each"},{"from":"each","port":"item","to":"note"},
                {"from":"each","port":"done","to":"end"}]
        }}),
    )
    .await;
    let run_id = run["id"].as_str().unwrap();
    let note_wait = "SELECT wait_key FROM workflow_steps
                     WHERE run_id=? AND node_id='note' AND iter='each:0' AND wait_kind='approval'";
    testkit::eventually("the note step waits for review", || {
        owner.read(|db| Ok(db.prepare(note_wait)?.exists([run_id])?)).unwrap()
    })
    .await;
    let wait: String = owner.read(|db| Ok(db.query_row(note_wait, [run_id], |row| row.get(0))?)).unwrap();
    let approval_id = wait.strip_prefix("approval:").unwrap();
    let approval = json!({"id":approval_id});
    let request = op(&owner, "approvals.get", approval.clone()).await;
    assert_eq!(request["state"], "pending");
    assert_eq!(request["input"]["fields"], json!({"title":"Seedlings","body":"Check the trays."}));

    interrupt_after_note_commit(&k);
    op(&owner, "approvals.answer", json!({"id":approval_id,"seen":request["facts"]["bound"],"approve":true}))
        .await;
    let note_ids = |k: &Kernel| -> Vec<String> {
        k.db()
            .read(|db| {
                let mut q = db.prepare("SELECT id FROM objects WHERE type='note'")?;
                Ok(q.query_map([], |row| row.get(0))?.collect::<Result<_, _>>()?)
            })
            .unwrap()
    };
    testkit::eventually("the note commits", || !note_ids(&k).is_empty()).await;
    let ids = note_ids(&k);
    assert_eq!(ids.len(), 1);
    let original = op(&owner, "objects.get", json!({"id":ids[0]})).await;
    let job_state = |k: &Kernel| -> String {
        k.db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT state FROM jobs WHERE kind='kernel.approved_call' AND json_extract(payload,'$.id')=?",
                    [approval_id],
                    |row| row.get(0),
                )?)
            })
            .unwrap()
    };
    assert_eq!(job_state(&k), "running");
    assert_eq!(op(&owner, "workflows.run_get", json!({"id":run_id})).await["state"], "waiting");
    let before_restart = op(&owner, "approvals.get", approval.clone()).await;

    let home = testkit::power_cut(&k).home(&k).await;
    let k = testkit::open(home, Clock::manual(testkit::START), modules());
    k.start().await.unwrap();
    let owner = testkit::owner(&k);
    testkit::eventually("the recovered approval job and workflow finish", || {
        job_state(&k) == "done"
            && owner
                .read(|db| {
                    Ok(db
                        .prepare("SELECT 1 FROM workflow_runs WHERE id=? AND state IN ('done','failed')")?
                        .exists([run_id])?)
                })
                .unwrap()
    })
    .await;
    assert_eq!(note_ids(&k), ids);
    let approvals: i64 =
        owner.read(|db| Ok(db.query_row("SELECT count(*) FROM approvals", [], |row| row.get(0))?)).unwrap();
    assert_eq!(approvals, 1);
    let recovered = op(&owner, "approvals.get", approval).await;
    assert_eq!(recovered["state"], "done");
    assert_eq!(recovered["result"], original);
    assert_eq!(before_restart, recovered);
    let finished = op(&owner, "workflows.run_get", json!({"id":run_id})).await;
    assert_eq!(finished["state"], "done", "{finished}");
    assert_eq!(finished["output"], json!([original]));
    k.shutdown().await;
}
