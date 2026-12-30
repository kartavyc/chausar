//! Persisted script decisions through Files, the scheduler, workflows and agent jobs.
//! Only the provider is synthetic. Keep its call history across engine restarts.
use chausar_agents::{Agents, untrusted};
use chausar_files::FilesModule;
use chausar_kernel::{Actor, Clock, Code, Ctx, HOUR, Home, testkit};
use chausar_providers::testkit::{Scripted, answer, module};
use chausar_workflows::Workflows;
use serde_json::{Value, json};
use std::sync::Arc;

const SCRIPT: &str = "Scripts/dispatch.js";
const ORDERS: &str = "Dispatch/orders.json";
const CHECK: &str = r#"const order = JSON.parse(input.found);
return { wake: input.changed && order.packed, result: order.batch };"#;
const REPORT: &str = "The packed batch is ready for collection.";

async fn open(home: Home, clock: Clock, model: &Arc<Scripted>) -> Ctx {
    let c = before_workers(home, clock, model);
    c.k.start().await.unwrap();
    c
}

fn before_workers(home: Home, clock: Clock, model: &Arc<Scripted>) -> Ctx {
    let k = testkit::open(
        home,
        clock,
        vec![
            Box::new(module(model.clone())),
            Box::new(Agents),
            Box::new(FilesModule::default()),
            Box::new(Workflows),
        ],
    );
    testkit::owner(&k)
}

async fn restart(c: Ctx, model: &Arc<Scripted>, hours_offline: i64) -> Ctx {
    let home = c.k.home().clone();
    let clock = c.k.clock().clone();
    c.k.shutdown().await;
    drop(c);
    clock.advance(hours_offline * HOUR);
    open(home, clock, model).await
}

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

async fn write(c: &Ctx, path: &str, text: &str) {
    call(c, "files.write", json!({"path":path,"text":text})).await;
}

async fn draft(c: &Ctx, batch: &str, packed: bool) -> String {
    write(c, SCRIPT, CHECK).await;
    let data = json!({"batch":batch,"packed":packed,"internal":"stockroom-only"});
    write(c, ORDERS, &data.to_string()).await;
    let saved = call(
        c,
        "routines.save",
        json!({
            "title":"Report packed orders", "paused":true, "catch_up":"once",
            "schedule":{"every":"1h","timezone":"Asia/Kolkata"},
            "check":{"script":{"path":SCRIPT},"op":"files.read","input":{"path":ORDERS},"look_at":"text"},
            "do":{"prompt":"Report the batch ready for collection."}
        }),
    )
    .await;
    saved["id"].as_str().unwrap().into()
}

async fn review(c: &Ctx, id: &str) -> Value {
    call(c, "routines.script_review", json!({"id":id})).await
}

fn approval(id: &str, review: &Value) -> Value {
    json!({"id":id,"expected":review["revision"],"sha256":review["sha256"]})
}

async fn enable(c: &Ctx, id: &str, review: &Value) {
    let r = call(c, "routines.script_approve", approval(id, review)).await;
    call(c, "routines.resume", json!({"id":id,"hash":r["hash"],"read":true})).await;
}

// Only settlement records the fingerprint for input.changed. Check the latest
// entry because several manual requests can share the same clock reading.
async fn settled(c: &Ctx, id: &str, source: &str, due: i64) -> Value {
    testkit::eventually("settled dispatch check", || {
        c.read(|db| {
            let mut latest = db.prepare(
                "SELECT 1 FROM (SELECT * FROM routine_log WHERE routine_id=? ORDER BY id DESC LIMIT 1)
                 WHERE source=? AND due_at=? AND outcome<>'started'",
            )?;
            Ok(latest.exists((id, source, due))?)
        })
        .unwrap()
    })
    .await;
    let row = call(c, "routines.history", json!({"id":id,"limit":1})).await;
    assert_eq!(row[0]["source"], source, "{row}");
    assert_eq!(row[0]["due_at"], due, "{row}");
    row[0].clone()
}

fn assert_work(c: &Ctx, count: i64) {
    let sql = "SELECT (SELECT count(*) FROM workflow_runs WHERE workspace_id=?1),
                      (SELECT count(*) FROM runs WHERE workspace_id=?1 AND kind='ask'),
                      (SELECT count(*) FROM conversations WHERE workspace_id=?1
                       AND routine_run_id IS NOT NULL)";
    let totals: (i64, i64, i64) = c
        .read(
            |db| Ok(db.query_row(sql, [c.workspace()?], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?),
        )
        .unwrap();
    assert_eq!(totals, (count, count, count), "workflows, agent runs and work chats");
}

#[tokio::test]
async fn catch_up_uses_the_approved_check_once_and_remembers_the_reported_batch_across_restarts() {
    let model = Scripted::new([answer(REPORT)]);
    let c = open(testkit::temp_home(), Clock::manual(testkit::START), &model).await;
    let id = draft(&c, "orchid-17", true).await;
    let seen = review(&c, &id).await;
    assert_eq!(seen["path"], SCRIPT);
    assert_eq!(seen["text"], CHECK);
    assert!(seen["reads"][0].as_str().unwrap().contains(ORDERS));
    enable(&c, &id, &seen).await;
    assert_work(&c, 0);
    assert!(model.seen().is_empty());

    let c = restart(c, &model, 3).await;
    let log = settled(&c, &id, "schedule", c.k.now()).await;
    assert_eq!(log["outcome"], "done", "{log}");
    assert_eq!(log["provenance"]["missed"], 2);
    assert_eq!(log["provenance"]["script"], "check");
    assert_eq!(log["started_on"], "this_server");
    assert!(!log.to_string().contains(SCRIPT));
    assert_eq!(log["note"], REPORT);
    let run = call(&c, "workflows.run_get", json!({"id":log["run_id"]})).await;
    assert_eq!(run["via"], "scheduled_script");
    assert_eq!(run["started_on"], "this_server");
    assert_eq!(run["input"]["check"], "orchid-17");
    assert_eq!(run["input"]["missed"], 2);
    assert_eq!(run["routine_log"]["id"], log["id"]);
    let turns = model.seen();
    assert_eq!(turns.len(), 1);
    assert_eq!(run["output"]["run_id"], turns[0].run_id);
    let prompt = turns[0].text();
    assert!(prompt.contains(&untrusted("context", "orchid-17")), "{prompt}");
    assert!(!prompt.contains("stockroom-only") && !prompt.contains(CHECK));

    // The same packed order still qualifies, but was already reported.
    let c = restart(c, &model, 1).await;
    let quiet = settled(&c, &id, "schedule", c.k.now()).await;
    assert_eq!(quiet["outcome"], "quiet", "{quiet}");
    assert_eq!(quiet["provenance"]["script"], "check");
    assert!(quiet["started_on"].is_null());
    assert!(quiet["run_id"].is_null() && quiet["thread_id"].is_null());
    let after = review(&c, &id).await;
    assert_eq!(after["state"], "approved");
    assert_eq!(after["approved_at"], testkit::START);
    assert_eq!(after["sha256"], seen["sha256"]);
    let history = call(&c, "routines.history", json!({"id":id})).await;
    assert_eq!(history.as_array().unwrap().len(), 2);
    assert_eq!(history[1]["run_id"], log["run_id"]);
    assert_eq!(history[1]["provenance"], log["provenance"]);
    let rows = call(&c, "workflows.runs", json!({"routine_id":id})).await;
    assert_eq!(rows["runs"][0]["via"], "scheduled_script");
    assert_eq!(rows["runs"][0]["started_on"], "this_server");
    assert_work(&c, 1);
    assert_eq!(model.seen().len(), 1);
    c.k.shutdown().await;
}

#[tokio::test]
async fn restart_rechecks_edited_bytes_and_withdrawal_blocks_new_work_but_preserves_a_completed_request() {
    let model = Scripted::new([answer(REPORT)]);
    let c = open(testkit::temp_home(), Clock::manual(testkit::START), &model).await;
    let id = draft(&c, "iris-41", true).await;
    let seen = review(&c, &id).await;
    enable(&c, &id, &seen).await;
    write(&c, SCRIPT, "return { wake: true, result: 'recount-41' };").await;

    let c = restart(c, &model, 1).await;
    let failed = settled(&c, &id, "schedule", c.k.now()).await;
    assert_eq!(failed["outcome"], "failed", "{failed}");
    assert!(failed["run_id"].is_null());
    assert!(failed["recovery"].as_str().unwrap().contains("approve"));
    let changed = review(&c, &id).await;
    assert_eq!(changed["state"], "changed");
    assert_ne!(changed["sha256"], seen["sha256"]);
    let request = json!({"id":id,"key":"recount"});
    for op in ["routines.run_now", "routines.test"] {
        assert_eq!(c.call(op, request.clone()).await.unwrap_err().code, Code::Conflict, "{op}");
    }
    assert_work(&c, 0);
    assert!(model.seen().is_empty());

    call(&c, "routines.script_approve", approval(&id, &changed)).await;
    let run = call(&c, "routines.run_now", request.clone()).await;
    let done = settled(&c, &id, "manual", c.k.now()).await;
    assert_eq!(done["run_id"], run["id"]);
    assert!(done["provenance"]["script"].is_null());
    assert_eq!(done["outcome"], "done", "{done}");
    assert!(model.last().unwrap().text().contains("recount-41"));
    let live = call(&c, "routines.get", json!({"id":id})).await;
    call(&c, "routines.script_withdraw", json!({"id":id,"expected":live["revision"]})).await;

    let c = restart(c, &model, 2).await;
    let off = call(&c, "routines.get", json!({"id":id})).await;
    assert_eq!(off["state"], "paused");
    assert!(off["next_at"].is_null());
    assert_eq!(off["last"]["id"], done["id"]);
    assert_eq!(review(&c, &id).await["state"], "unreviewed");
    assert_eq!(call(&c, "routines.run_now", request).await["id"], run["id"]);
    let fresh = json!({"id":id,"key":"another-recount"});
    assert_eq!(c.call("routines.run_now", fresh).await.unwrap_err().code, Code::Conflict);
    assert_work(&c, 1);
    assert_eq!(model.seen().len(), 1);
    c.k.shutdown().await;
}

#[tokio::test]
async fn matching_paths_and_script_bytes_do_not_share_approval_or_order_data_between_workspaces() {
    let model = Scripted::new([answer(REPORT)]);
    let east = open(testkit::temp_home(), Clock::manual(testkit::START), &model).await;
    let other = call(&east, "workspaces.create", json!({"name":"West nursery","kind":"business"})).await;
    let west = east.k.ctx(Actor::Owner, other["id"].as_str());
    let a = draft(&east, "east-12", false).await;
    let b = draft(&west, "west-93", true).await;
    let first = review(&east, &a).await;
    enable(&east, &a, &first).await;
    let second = review(&west, &b).await;
    assert_eq!(first["sha256"], second["sha256"]);
    assert_eq!(second["state"], "unreviewed");
    assert_eq!(
        west.call("routines.script_approve", approval(&b, &first)).await.unwrap_err().code,
        Code::Conflict
    );
    let active = review(&east, &a).await;
    for (op, input) in [
        ("routines.script_review", json!({"id":a})),
        ("routines.script_approve", approval(&a, &active)),
        ("routines.script_withdraw", json!({"id":a,"expected":active["revision"]})),
        ("routines.run_now", json!({"id":a})),
        ("routines.history", json!({"id":a})),
    ] {
        assert_eq!(west.call(op, input).await.unwrap_err().code, Code::NotFound, "{op}");
    }
    enable(&west, &b, &second).await;
    east.k.clock().advance(HOUR);
    let quiet = settled(&east, &a, "schedule", east.k.now()).await;
    let report = settled(&west, &b, "schedule", west.k.now()).await;
    assert_eq!(quiet["outcome"], "quiet", "{quiet}");
    assert_eq!(report["outcome"], "done", "{report}");
    let run = json!({"id":report["run_id"]});
    assert_eq!(call(&west, "workflows.run_get", run.clone()).await["input"]["check"], "west-93");
    assert_eq!(east.call("workflows.run_get", run).await.unwrap_err().code, Code::NotFound);
    assert_work(&east, 0);
    assert_work(&west, 1);
    assert_eq!(model.seen().len(), 1);
    let prompt = model.last().unwrap().text();
    assert!(prompt.contains("west-93") && !prompt.contains("east-12"));
    east.k.shutdown().await;
}

#[tokio::test]
async fn an_approved_script_cannot_resume_into_a_deleted_or_foreign_chat() {
    let model = Scripted::new([answer(REPORT)]);
    let c = open(testkit::temp_home(), Clock::manual(testkit::START), &model).await;
    let other = call(&c, "workspaces.create", json!({"name":"West nursery","kind":"business"})).await;
    let west = c.k.ctx(Actor::Owner, other["id"].as_str());
    write(&c, SCRIPT, "return { wake: true };").await;
    for (owner, remove) in [(&c, true), (&west, false), (&c, false)] {
        let chat = call(owner, "conversations.create", json!({"title":"Orders"})).await;
        let r = call(
            &c,
            "routines.save",
            json!({
                "title":"Count orders", "paused":true, "schedule":{"every":"1h"},
                "check":{"script":{"path":SCRIPT}},
                "do":{"prompt":"Count the orders.","conversation_id":chat["id"]}
            }),
        )
        .await;
        let id = r["id"].as_str().unwrap();
        let seen = review(&c, id).await;
        call(&c, "routines.script_approve", approval(id, &seen)).await;
        let current = call(&c, "routines.get", json!({"id":id})).await;
        let request = json!({"id":id,"expected":current["revision"],"hash":current["hash"],"read":true});
        if remove {
            call(&c, "conversations.remove", json!({"id":chat["id"]})).await;
        }
        if remove || owner.workspace().unwrap() != c.workspace().unwrap() {
            assert_eq!(c.call("routines.resume", request).await.unwrap_err().code, Code::Conflict);
            let after = call(&c, "routines.get", json!({"id":id})).await;
            assert_eq!(after["state"], "paused");
            assert!(after["next_at"].is_null());
            assert_eq!(after["revision"], current["revision"]);
        } else {
            assert_eq!(call(&c, "routines.resume", request).await["state"], "active");
        }
    }
    assert!(model.seen().is_empty());
    c.k.shutdown().await;
}

async fn approved_report(c: &Ctx, chat: &Value, agent: &Value) -> Value {
    let r = call(
        c,
        "routines.save",
        json!({
            "title":"Count seedlings", "paused":true, "schedule":{"every":"1h"},
            "check":{"script":{"path":SCRIPT}},
            "do":{"prompt":"Count seedlings.","agent_id":agent,"conversation_id":chat}
        }),
    )
    .await;
    let id = r["id"].as_str().unwrap();
    call(c, "routines.script_approve", approval(id, &review(c, id).await)).await;
    let current = call(c, "routines.get", json!({"id":id})).await;
    json!({"id":id,"expected":current["revision"],"hash":current["hash"],"read":true})
}

async fn blocked_report(c: &Ctx, request: &Value) {
    let err = c.call("routines.resume", request.clone()).await.unwrap_err();
    assert_eq!(err.code, Code::Conflict);
    assert_eq!(err.message, "The report conversation is unavailable.");
    let row = call(c, "routines.get", json!({"id":request["id"]})).await;
    assert_eq!(row["state"], "paused");
    assert!(row["next_at"].is_null());
    assert_eq!(row["revision"], request["expected"]);
    assert_eq!(review(c, request["id"].as_str().unwrap()).await["state"], "approved");
}

#[tokio::test]
async fn approved_reports_recheck_the_main_roster_for_groups_and_discussions() {
    let model = Scripted::new([answer(REPORT)]);
    let clock = Clock::manual(testkit::START);
    let c = open(testkit::temp_home(), clock.clone(), &model).await;
    write(&c, SCRIPT, "return { wake: true };").await;
    let lead = call(&c, "agents.lead", json!({})).await;
    let mira = call(&c, "agents.create", json!({"name":"Mira"})).await;
    let members = json!([lead["id"], mira["id"]]);
    let room =
        call(&c, "conversations.create", json!({"kind":"group","title":"Nursery","agent_ids":members})).await;
    let discussion =
        call(&c, "conversations.discuss", json!({"channel_id":room["id"],"title":"Seedlings"})).await;
    let main = approved_report(&c, &room["id"], &mira["id"]).await;
    let thread = approved_report(&c, &discussion["id"], &mira["id"]).await;
    let fallback = approved_report(&c, &room["id"], &Value::Null).await;
    let update = |ids: Value| json!({"id":room["id"],"agent_ids":ids});

    // An approved check does not give the next reader permission to enable it.
    for role in [chausar_kernel::Role::Member, chausar_kernel::Role::Viewer] {
        let reader = c.clone().with_actor(Actor::Person { device_id: "dev_nursery".into(), role });
        assert!(reader.call("routines.resume", thread.clone()).await.is_err());
    }
    call(&c, "conversations.update", update(json!([lead["id"]]))).await;
    blocked_report(&c, &main).await;
    blocked_report(&c, &thread).await;
    let live = json!({"title":"Count now","schedule":{"every":"1h"},
        "do":{"prompt":"Count seedlings.","agent_id":mira["id"],"conversation_id":discussion["id"]}});
    assert_eq!(c.call("routines.save", live).await.unwrap_err().code, Code::Conflict);

    call(&c, "conversations.update", update(json!([mira["id"]]))).await;
    blocked_report(&c, &fallback).await;
    call(&c, "conversations.update", update(members)).await;
    call(&c, "conversations.archive", json!({"id":room["id"]})).await;
    blocked_report(&c, &main).await;
    blocked_report(&c, &thread).await;
    call(&c, "conversations.restore", json!({"id":room["id"]})).await;
    call(&c, "conversations.archive", json!({"id":discussion["id"]})).await;
    blocked_report(&c, &thread).await;
    assert_work(&c, 0);
    assert!(model.seen().is_empty());

    call(&c, "conversations.restore", json!({"id":discussion["id"]})).await;
    assert_eq!(call(&c, "routines.resume", thread.clone()).await["state"], "active");
    clock.advance(HOUR);
    let log = settled(&c, thread["id"].as_str().unwrap(), "schedule", c.k.now()).await;
    assert_eq!(log["outcome"], "done", "{log}");
    let runs = call(&c, "runs.list", json!({"conversation_id":discussion["id"]})).await;
    assert_eq!(runs[0]["agent_id"], mira["id"]);
    assert_eq!(model.seen().len(), 1);
    assert_eq!(call(&c, "routines.resume", fallback).await["state"], "active");
    c.k.shutdown().await;
}

#[tokio::test]
async fn a_direct_chat_allows_another_agent_but_neither_may_be_archived() {
    let model = Scripted::new([answer(REPORT)]);
    let c = open(testkit::temp_home(), Clock::manual(testkit::START), &model).await;
    write(&c, SCRIPT, "return { wake: true };").await;
    let chat = call(&c, "conversations.create", json!({"title":"Orders"})).await;
    let mira = call(&c, "agents.create", json!({"name":"Mira"})).await;
    let request = approved_report(&c, &chat["id"], &mira["id"]).await;
    call(&c, "agents.archive", json!({"id":mira["id"]})).await;
    blocked_report(&c, &request).await;
    // An agent name matching the saved ID must not take over the approval.
    call(&c, "agents.create", json!({"name":mira["id"]})).await;
    blocked_report(&c, &request).await;
    assert_eq!(
        c.call("routines.run_now", json!({"id":request["id"]})).await.unwrap_err().code,
        Code::NotFound
    );
    call(&c, "agents.restore", json!({"id":mira["id"]})).await;
    call(&c, "conversations.archive", json!({"id":chat["id"]})).await;
    blocked_report(&c, &request).await;
    call(&c, "conversations.restore", json!({"id":chat["id"]})).await;
    assert_eq!(call(&c, "routines.resume", request).await["state"], "active");
    assert!(model.seen().is_empty());
    c.k.shutdown().await;
}

#[tokio::test]
async fn script_preferences_do_not_supply_approval_or_run_a_disabled_check() {
    let model = Scripted::new([answer(REPORT)]);
    let clock = Clock::manual(testkit::START);
    let c = open(testkit::temp_home(), clock.clone(), &model).await;
    let id = draft(&c, "orchid-24", true).await;
    let lead = call(&c, "agents.lead", json!({})).await;
    let change = |agent: Value, choice: &'static str| {
        let c = c.clone();
        async move {
            let previous = call(&c, "agents.script_access", json!({"agent_id":agent})).await;
            call(&c, "agents.set_script_access", json!({"previous":previous,"choice":choice})).await
        }
    };
    let stale = review(&c, &id).await;
    change(Value::Null, "off").await;
    assert_eq!(
        c.call("routines.script_approve", approval(&id, &stale)).await.unwrap_err().code,
        Code::Denied
    );
    change(lead["id"].clone(), "on").await;
    let request = json!({"id":id});
    assert_eq!(c.call("routines.run_now", request.clone()).await.unwrap_err().code, Code::Conflict);
    let seen = review(&c, &id).await;
    assert_eq!(seen["state"], "unreviewed");
    enable(&c, &id, &seen).await;
    change(lead["id"].clone(), "default").await;
    assert_eq!(review(&c, &id).await["state"], "approved");
    for op in ["routines.run_now", "routines.test"] {
        assert_eq!(c.call(op, request.clone()).await.unwrap_err().code, Code::Denied);
    }
    clock.advance(HOUR);
    let log = settled(&c, &id, "schedule", c.k.now()).await;
    assert_eq!(log["outcome"], "failed");
    assert_eq!(log["note"], "Local scripts are off for this agent.");
    assert_work(&c, 0);
    assert!(model.seen().is_empty());

    change(Value::Null, "on").await;
    write(&c, SCRIPT, "return {wake:true};").await;
    assert_eq!(c.call("routines.run_now", request).await.unwrap_err().code, Code::Conflict);
    assert_work(&c, 0);
    c.k.shutdown().await;
}

#[tokio::test]
async fn replacing_approval_at_the_same_time_does_not_revive_a_queued_check() {
    let model = Scripted::new([answer(REPORT)]);
    let c = before_workers(testkit::temp_home(), Clock::manual(testkit::START), &model);
    // Normally created by the startup hooks before workers can dequeue a check.
    call(&c, "agents.lead", json!({})).await;
    let id = draft(&c, "orchid-26", true).await;
    let seen = review(&c, &id).await;
    call(&c, "routines.script_approve", approval(&id, &seen)).await;
    let queued = call(&c, "routines.run_now", json!({"id":id})).await;
    let live = review(&c, &id).await;
    call(&c, "routines.script_withdraw", json!({"id":id,"expected":live["revision"]})).await;
    let fresh = review(&c, &id).await;
    call(&c, "routines.script_approve", approval(&id, &fresh)).await;
    assert_eq!(review(&c, &id).await["approved_at"], live["approved_at"]);
    c.k.start().await.unwrap();
    testkit::eventually("queued check lost its original approval", || {
        c.read(|db| {
            Ok(db
                .prepare("SELECT 1 FROM workflow_runs WHERE id=? AND state='failed'")?
                .exists([queued["id"].as_str().unwrap()])?)
        })
        .unwrap()
    })
    .await;
    assert!(model.seen().is_empty());
    c.k.shutdown().await;
}
