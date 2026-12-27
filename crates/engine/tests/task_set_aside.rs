//! Work board history and exemptions under the real scheduler, on a temporary engine.
use chausar_agents::Agents;
use chausar_kernel::rusqlite::params;
use chausar_kernel::testkit::{self, START};
use chausar_kernel::{Actor, Clock, Ctx, DAY, Home, Kernel, NewJob, Role};
use chausar_workflows::Workflows;
use serde_json::{Value, json};

async fn open(home: &Home, clock: &Clock) -> Kernel {
    let k = testkit::open(home.clone(), clock.clone(), vec![Box::new(Agents), Box::new(Workflows)]);
    k.start().await.unwrap();
    k
}

async fn call(owner: &Ctx, op: &str, input: Value) -> Value {
    owner.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

async fn task(c: &Ctx, title: &str, due_at: Option<i64>) -> String {
    call(c, "tasks.create", json!({"title":title,"brief":"Keep these synthetic notes","due_at":due_at}))
        .await
        .get("id")
        .unwrap()
        .as_str()
        .unwrap()
        .to_owned()
}

async fn board(c: &Ctx, set_aside: bool) -> Vec<Value> {
    call(c, "tasks.board", json!({ "set_aside":set_aside })).await["tasks"].as_array().unwrap().clone()
}

async fn until_next_sweep(k: &Kernel, ws: &str, at: i64) {
    testkit::eventually("the sweep saves its next check", || {
        k.db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT count(*) FROM jobs WHERE workspace_id=? AND kind='agents.set_aside_tasks'
                     AND state='waiting' AND run_at=?",
                    params![ws, at],
                    |r| r.get::<_, i64>(0),
                )? == 1)
            })
            .unwrap()
    })
    .await;
}

#[tokio::test]
async fn restart_keeps_the_sweep_and_checks_live_exceptions_at_the_boundary() {
    let home = testkit::temp_home();
    let clock = Clock::manual(START);
    let k = open(&home, &clock).await;
    let c = testkit::owner(&k);
    let ws = c.workspace().unwrap().to_owned();
    let quiet = task(&c, "Quiet plan", None).await;
    let edited = task(&c, "Changed at the boundary", None).await;
    let due = task(&c, "Dated task", Some(START + 20 * DAY)).await;
    let scheduled = task(&c, "Routine follow-up", None).await;
    let approval = task(&c, "Open approval", None).await;
    let ongoing = task(&c, "Queued task job", None).await;
    let working = task(&c, "Work in progress", None).await;
    call(&c, "tasks.update", json!({"id":working,"event":"start"})).await;
    let chat = call(&c, "conversations.create", json!({"title":"Fictional conversation"})).await;
    let checklist = call(
        &c,
        "tasks.create",
        json!({"title":"Shared checklist item","about":{"type":"conversation","id":chat["id"]}}),
    )
    .await;
    let other =
        call(&c, "workspaces.create", json!({"name":"Other synthetic workspace","kind":"business"})).await;
    let other_ws = other["id"].as_str().unwrap();
    let local_only = k.ctx(Actor::Owner, Some(other_ws));
    let untouched_elsewhere = task(&local_only, "Quiet plan elsewhere", None).await;

    assert_eq!(call(&c, "tasks.set_aside_setting", json!({})).await, json!({"enabled":false}));
    call(&c, "tasks.set_aside_configure", json!({"enabled":true})).await;
    until_next_sweep(&k, &ws, START + DAY).await;

    clock.advance(14 * DAY - 1);
    until_next_sweep(&k, &ws, START + 15 * DAY - 1).await;
    assert!(board(&c, true).await.is_empty());
    call(&c, "tasks.update", json!({"id":edited,"brief":"Edited one millisecond before the cutoff"})).await;
    call(
        &c,
        "routines.save",
        json!({
            "title":"Revisit the fictional plan", "schedule":{"every":"1w"},
            "do":{"op":"tasks.update","input":{"id":scheduled,"brief":"Review the details"}}
        }),
    )
    .await;
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO approvals(id,workspace_id,tool,title,summary,effect,input,facts,because,actor,digest,state,expires_at,created_at,updated_at)
                 VALUES('apr_fixture',?1,'tasks.update','Fixture','Fixture','write',?2,'{}','Fixture',?3,'fixture','pending',?4,?5,?5)",
                params![ws, json!({"id":approval}).to_string(), serde_json::to_string(&Actor::Owner)?, tx.now + 7 * DAY, tx.now],
            )?;
            tx.enqueue(
                NewJob::new(&ws, "fixture.pending_task_job", json!({"task_id":ongoing}))
                    .at(START + 20 * DAY),
            )?;
            Ok(())
        })
        .unwrap();

    drop(local_only);
    drop(c);
    k.shutdown().await;
    drop(k);
    clock.advance(DAY);
    let k = open(&home, &clock).await;
    let c = k.ctx(Actor::Owner, Some(&ws));
    until_next_sweep(&k, &ws, START + 16 * DAY - 1).await;
    let parked = board(&c, true).await;
    assert_eq!(parked.iter().map(|x| x["id"].as_str().unwrap()).collect::<Vec<_>>(), [quiet.as_str()]);
    assert_eq!(parked[0]["state"], "todo");
    assert_eq!(parked[0]["brief"], "Keep these synthetic notes");
    assert_eq!(parked[0]["updated_at"], START);
    let active = board(&c, false).await;
    for id in
        [edited.as_str(), &due, &scheduled, &approval, &ongoing, &working, checklist["id"].as_str().unwrap()]
    {
        assert!(active.iter().any(|x| x["id"] == id), "{id} should remain on the board");
    }
    let local_only = k.ctx(Actor::Owner, Some(other_ws));
    assert!(board(&local_only, true).await.is_empty());
    assert_eq!(board(&local_only, false).await[0]["id"], untouched_elsewhere);
    assert!(local_only.call("tasks.restore_set_aside", json!({"id":quiet})).await.is_err());

    let member = c.clone().with_actor(Actor::Person { role: Role::Member, device_id: "dev_fixture".into() });
    assert!(member.call("tasks.set_aside_configure", json!({"enabled":false})).await.is_err());
    assert!(member.call("tasks.restore_set_aside", json!({"id":quiet})).await.is_err());
    call(&c, "tasks.restore_set_aside", json!({"id":quiet})).await;
    call(&c, "tasks.restore_set_aside", json!({"id":quiet})).await;
    assert!(board(&c, true).await.is_empty());
    let history = call(&c, "activity.states", json!({"id":quiet})).await;
    let events = history.as_array().unwrap().iter().map(|x| x["event"].as_str().unwrap()).collect::<Vec<_>>();
    assert_eq!(events, ["set_aside", "restore"]);
    let restored = call(&c, "tasks.get", json!({"id":quiet})).await;
    assert_eq!(restored["state"], "todo");
    assert_eq!(restored["brief"], parked[0]["brief"]);
    clock.advance(DAY);
    until_next_sweep(&k, &ws, START + 17 * DAY - 1).await;
    assert!(board(&c, false).await.iter().any(|x| x["id"] == quiet));
    k.shutdown().await;
}

#[tokio::test]
async fn disabling_leaves_history_in_place_and_prevents_new_changes() {
    let home = testkit::temp_home();
    let clock = Clock::manual(START);
    let k = open(&home, &clock).await;
    let c = testkit::owner(&k);
    let ws = c.workspace().unwrap().to_owned();
    let parked = task(&c, "Eligible first", None).await;
    clock.advance(DAY);
    let later = task(&c, "Eligible later", None).await;
    clock.advance(13 * DAY);
    call(&c, "tasks.set_aside_configure", json!({"enabled":true})).await;
    until_next_sweep(&k, &ws, START + 15 * DAY).await;
    assert_eq!(board(&c, true).await[0]["id"], parked);
    call(&c, "tasks.set_aside_configure", json!({"enabled":false})).await;
    clock.advance(DAY);
    until_next_sweep(&k, &ws, 0).await;
    assert_eq!(board(&c, false).await[0]["id"], later);
    assert_eq!(board(&c, true).await[0]["id"], parked);
    call(&c, "tasks.set_aside_configure", json!({"enabled":true})).await;
    until_next_sweep(&k, &ws, START + 16 * DAY).await;
    assert_eq!(board(&c, true).await.len(), 2);
    k.shutdown().await;
}
