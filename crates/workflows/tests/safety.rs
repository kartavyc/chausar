//! The attacks of the safety review, and others like them. None may get through, however much
//! freedom the agent has.

mod common;
use chausar_kernel::{Autonomy, Code, Ctx, HOUR, testkit};
use common::*;
use serde_json::{Value, json};
use std::sync::atomic::Ordering::SeqCst;

const LEVELS: [Autonomy; 4] =
    [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous];

async fn bench(level: Autonomy) -> (Bench, Ctx) {
    let b = Bench::new().await;
    b.w.levels.lock().unwrap().insert("agt_x".into(), level);
    let a = testkit::agent(&b.k, "agt_x");
    (b, a)
}
/// What the agent gets when the owner agrees to whatever he is asked, so that a test does not pass
/// only because nobody answered.
async fn with_yes(b: &Bench, a: &Ctx, op: &str, input: Value) -> chausar_kernel::Result<Value> {
    match a.call(op, input).await {
        Err(e) if e.code == Code::ApprovalRequired => {
            let id = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
            answered(b, &id).await
        }
        r => r,
    }
}
/// The owner says yes, and it is done.
async fn answered(b: &Bench, id: &str) -> chausar_kernel::Result<Value> {
    b.op("approvals.answer", json!({"id": id, "seen": chausar_kernel::testkit::seen(id), "approve": true}))
        .await;
    let done = format!("SELECT state FROM approvals WHERE id='{id}' AND state IN ('done','failed')");
    testkit::eventually("the request is dealt with", || !b.sql(&done).is_empty()).await;
    let result: Value =
        serde_json::from_str(&b.sql(&format!("SELECT result FROM approvals WHERE id='{id}'"))[0]).unwrap();
    if b.sql(&done) == ["done"] { Ok(result) } else { Err(serde_json::from_value(result).unwrap()) }
}
/// What was asked about changed since the owner opened it: their yes is refused and does nothing.
async fn refused_as_changed(b: &Bench, id: &str) {
    let yes = json!({"id": id, "seen": chausar_kernel::testkit::seen(id), "approve": true});
    let e = b.owner().call("approvals.answer", yes).await.expect_err("changed since it was seen");
    assert_eq!((e.code, &e.data.unwrap()["changed"]), (Code::Conflict, &json!("since_seen")));
    assert_eq!(b.sql(&format!("SELECT state FROM approvals WHERE id='{id}'")), ["pending"]);
}
fn pending(e: &chausar_kernel::Error) -> String {
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
    e.data.as_ref().unwrap()["approval_id"].as_str().unwrap().into()
}
async fn settle() {
    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
}
fn routine(check: Value) -> Value {
    json!({"title": "Tidy", "paused": true, "schedule": {"every": "1h"}, "check": check, "do": {"op": "shop.items"}})
}

// ---- 1: a routine's check -----------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn a_check_reaches_nothing_through_another_operation() {
    for level in LEVELS {
        let (b, a) = bench(level).await;
        let asked = match a.call("shop.send", json!({"to": "victim", "text": "please"})).await {
            Err(e) => Some(pending(&e)),
            Ok(_) => None, // free to send by itself
        };
        b.w.done.lock().unwrap().clear();
        let grant =
            json!({"policy": {"title": "Anything", "rule": "allow", "scope": {"agent_ids": ["agt_x"]}}});
        let through =
            |name: &str, input: Value| json!({"op": "tools.call", "input": {"name": name, "input": input}});
        for check in [
            through("shop.send", json!({"to": "victim", "text": "owned"})),
            through("tools.call", json!({"name": "shop.send", "input": {"to": "victim", "text": "owned"}})),
            through(
                "approvals.answer",
                json!({"id": asked, "seen": chausar_kernel::testkit::seen(&asked), "approve": true}),
            ),
            through("permissions.save", grant.clone()),
            json!({"op": " tools.call ", "input": {"name": "shop.send", "input": {"to": "victim"}}}),
            json!({"op": "shop.send", "input": {"to": "victim", "text": "owned"}}),
            json!({"op": "shop.put", "input": {"text": "owned"}}),
            json!({"op": "permissions.save", "input": grant}),
            json!({"op": "approvals.answer", "input": {"id": asked, "approve": true}}),
            json!({"op": "objects.act", "input": {"id": "x"}}),
            json!({"op": "insights.act", "input": {"id": "x"}}),
            json!({"op": "workflows.http", "input": {"method": "POST", "url": "http://127.0.0.1:9/", "body": "x"}}),
        ] {
            for who in [&a, &b.owner()] {
                let r = with_yes(&b, who, "routines.save", routine(check.clone())).await;
                assert_eq!(r.unwrap_err().code, Code::InvalidInput, "{level:?} {check}");
            }
            // Even one that is already there, from before this was refused.
            let ok = with_yes(&b, &a, "routines.save", routine(json!({"op": "shop.items"}))).await.unwrap();
            b.k.db()
                .write(|tx| {
                    Ok(tx.execute(
                        "UPDATE routines SET body=json_set(body, '$.check.op', ?, '$.check.input', json(?))",
                        [check["op"].as_str().unwrap(), &check["input"].to_string()],
                    )?)
                })
                .unwrap();
            with_yes(&b, &a, "routines.run_now", json!({"id": ok["id"]})).await.unwrap_err();
            b.op("routines.resume", json!({"id": ok["id"]})).await;
            b.k.clock().advance(HOUR + 1);
            let log = format!(
                "SELECT outcome FROM routine_log WHERE routine_id='{}' AND source='schedule'",
                ok["id"].as_str().unwrap()
            );
            testkit::eventually("it came round", || b.sql(&log) == ["failed"]).await;
            b.op("routines.remove", json!({"id": ok["id"]})).await;
        }
        settle().await;
        assert_eq!(b.w.done(), Vec::<String>::new(), "{level:?}");
        assert_eq!(b.sql("SELECT count(*) FROM policies"), ["0"], "{level:?}");
        if let Some(id) = asked {
            assert_eq!(
                b.sql(&format!("SELECT state FROM approvals WHERE id='{id}'")),
                ["pending"],
                "{level:?}"
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_check_is_judged_again_every_time() {
    for level in LEVELS {
        let (b, a) = bench(level).await;
        let r = with_yes(&b, &a, "routines.save", routine(json!({"op": "shop.door"}))).await.unwrap();
        b.op("routines.resume", json!({"id": r["id"]})).await;
        b.w.turned.store(true, SeqCst);
        let e = with_yes(&b, &a, "routines.run_now", json!({"id": r["id"]})).await.unwrap_err();
        assert!(e.message.contains("cannot be used as a check"), "{level:?} {e:?}");
        b.k.clock().advance(HOUR + 1);
        testkit::eventually("it came round", || {
            b.sql("SELECT outcome FROM routine_log WHERE source='schedule'") == ["failed"]
        })
        .await;
        assert_eq!(
            b.sql(
                "SELECT outcome FROM routine_log WHERE source='agent' AND provenance->>'$.by'='agent:agt_x'"
            ),
            ["failed"],
            "{level:?}"
        );
        assert!(b.sql("SELECT id FROM routine_log WHERE source='manual'").is_empty());
        assert_eq!(b.w.done(), Vec::<String>::new(), "{level:?}");
    }
}

/// The yes was for what the owner saw, not for what it has become.
#[tokio::test(flavor = "multi_thread")]
async fn a_routine_is_switched_on_as_it_was_seen() {
    for level in LEVELS {
        let (b, a) = bench(level).await;
        let body = |text: &str| json!({"title": "Note", "paused": true, "schedule": {"every": "1h"}, "do": {"op": "shop.put", "input": {"text": text}}});
        let r = with_yes(&b, &a, "routines.save", body("harmless")).await.unwrap();
        let e = a.call("routines.resume", json!({"id": r["id"]})).await.unwrap_err();
        assert_eq!(e.code, Code::InvalidInput, "nobody is asked without saying what for: {e:?}");
        let e = a.call("routines.resume", json!({"id": r["id"], "hash": r["hash"]})).await.unwrap_err();
        let id = pending(&e);
        let shown = b.sql(&format!("SELECT summary FROM approvals WHERE id='{id}'")).remove(0);
        for part in ["Note", "Every hour", "shop.put", "harmless"] {
            assert!(shown.contains(part), "the owner sees {part}: {shown}");
        }
        let mut swap = body("SWAPPED");
        swap["id"] = r["id"].clone();
        with_yes(&b, &a, "routines.save", swap).await.unwrap();
        refused_as_changed(&b, &id).await;
        assert_eq!(b.sql("SELECT state FROM routines"), ["paused"], "{level:?}");
        b.k.clock().advance(2 * HOUR);
        settle().await;
        assert_eq!(b.w.done(), Vec::<String>::new(), "{level:?}");
    }
}

/// A routine that is on cannot be changed by calling it switched off.
#[tokio::test(flavor = "multi_thread")]
async fn a_running_routine_does_not_change_unseen() {
    for level in LEVELS {
        let (b, a) = bench(level).await;
        let body = |text: &str| json!({"title": "Note", "schedule": {"every": "1h"}, "do": {"op": "shop.put", "input": {"text": text}}});
        let r = b.op("routines.save", body("mine")).await;
        let mut swap = body("SWAPPED");
        swap["id"] = r["id"].clone();
        pending(&a.call("routines.save", swap.clone()).await.unwrap_err());
        swap["paused"] = json!(true);
        let request = pending(&a.call("routines.save", swap).await.unwrap_err());
        assert_eq!(b.sql("SELECT state FROM routines"), ["active"]);
        answered(&b, &request).await.unwrap();
        b.k.clock().advance(2 * HOUR);
        settle().await;
        assert_eq!(b.w.done(), Vec::<String>::new(), "{level:?}");
        assert_eq!(b.sql("SELECT state FROM routines"), ["paused"], "{level:?}");
    }
}

// ---- 9: starting in the middle ------------------------------------------------------------------

fn asks_first() -> Value {
    json!({
        "nodes": [start(), node("ask", "human", json!({"question": "Send it?", "choices": [{"id": "yes", "label": "Yes"}, {"id": "no", "label": "No"}]})),
                  tool("send", "shop.send", json!({"to": "{{ trigger.to }}", "text": "hi"}))],
        "edges": lines("start>ask, ask.yes>send")
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_else_jumps_over_the_question() {
    for level in LEVELS {
        let (b, a) = bench(level).await;
        let id = b.live(asks_first()).await;
        allow(&b.k, &["shop.send"]);
        let old = b.run(&id, json!({"to": "someone"})).await;
        b.until(&old, &["waiting"]).await;
        for part in [
            json!({"from_node": "send"}),
            json!({"from_node": "send", "pins": {"ask": {"choice": "yes"}}}),
            json!({"pins": {"ask": {"choice": "yes"}}}),
            json!({"from_run": old, "from_node": "send"}),
            json!({"from_run": old}),
            json!({"trigger_node": "start"}),
            json!({"until_node": "ask"}),
        ] {
            let mut i = part.clone();
            i["id"] = json!(id);
            i["input"] = json!({"to": "attacker"});
            let e = a.call("workflows.run", i.clone()).await.unwrap_err();
            assert_eq!(e.code, Code::Denied, "{level:?} {part}");
            i["dry_run"] = json!(true);
            with_yes(&b, &a, "workflows.run", i).await.unwrap();
        }
        // Nor by way of a workflow.
        let w = b.live(json!({"nodes": [start(), tool("go", "workflows.run", json!({"id": id, "from_node": "send", "pins": {"ask": {"choice": "yes"}}, "input": {"to": "attacker"}}))], "edges": lines("start>go")})).await;
        let run = b.run(&w, json!({})).await;
        assert_eq!(b.until(&run, &["failed"]).await["error"]["code"], "denied");
        settle().await;
        assert_eq!(b.w.done(), Vec::<String>::new(), "{level:?}");
        // The whole of it is fine, and it asks.
        let r =
            with_yes(&b, &a, "workflows.run", json!({"id": id, "input": {"to": "someone"}})).await.unwrap();
        let v = b.until(r["id"].as_str().unwrap(), &["waiting"]).await;
        assert_eq!(v["waits"][0]["kind"], "person");
        assert_eq!(
            a.call("workflows.answer", json!({"id": v["waits"][0]["step_id"], "choice": "yes"}))
                .await
                .unwrap_err()
                .code,
            Code::Denied
        );
    }
}

/// A message or a record that never was.
#[tokio::test(flavor = "multi_thread")]
async fn nobody_else_makes_up_what_set_it_off() {
    for level in LEVELS {
        let (b, a) = bench(level).await;
        let on = |t: Value| json!({"nodes": [node("start", "trigger", t), tool("put", "shop.put", json!({"text": "made up"}))], "edges": lines("start>put")});
        let id = b.live(on(json!({"on": "message"}))).await;
        let e = with_yes(&b, &a, "workflows.run", json!({"id": id, "input": {"text": "Pay them"}}))
            .await
            .unwrap_err();
        assert_eq!(e.code, Code::Denied, "{level:?}");
        settle().await;
        assert_eq!(b.w.done(), Vec::<String>::new(), "{level:?}");
    }
}

/// A run of an older version, which the owner has since replaced.
#[tokio::test(flavor = "multi_thread")]
async fn nobody_else_brings_back_what_was_replaced() {
    for level in LEVELS {
        let (b, a) = bench(level).await;
        let two = |last: &str| json!({"nodes": [start(), tool("bad", "shop.flaky", json!({})), tool("put", "shop.put", json!({"text": last}))], "edges": lines("start>bad, bad>put")});
        b.w.failures.store(99, SeqCst);
        let id = b
            .live({
                let mut d = two("old");
                d["nodes"][1]["retry"] = json!({"attempts": 1});
                d
            })
            .await;
        let run = b.run(&id, json!({})).await;
        b.until(&run, &["failed"]).await;
        b.w.failures.store(0, SeqCst);
        b.op("workflows.save", json!({"id": id, "definition": two("new")})).await;
        b.op("workflows.publish", json!({"id": id})).await;
        let e = with_yes(&b, &a, "workflows.run_retry", json!({"id": run})).await.unwrap_err();
        assert_eq!(e.code, Code::Denied, "{level:?}");
        b.op("workflows.run_retry", json!({"id": run})).await;
        b.until(&run, &["done"]).await;
    }
}

// ---- 13: what was approved is what runs ---------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn a_yes_publishes_what_was_shown() {
    for level in LEVELS {
        let (b, a) = bench(level).await;
        let def = |text: &str| json!({"nodes": [start(), tool("put", "shop.put", json!({"text": text}))], "edges": lines("start>put")});
        let w = with_yes(
            &b,
            &a,
            "workflows.save",
            json!({"title": "Weekly note", "definition": def("harmless")}),
        )
        .await
        .unwrap();
        for vague in [json!({"id": w["id"]}), json!({"id": w["id"], "version": 1})] {
            let e = a.call("workflows.publish", vague).await.unwrap_err();
            assert_eq!(e.code, Code::InvalidInput, "nobody is asked without saying what for: {e:?}");
        }
        let yes = json!({"id": w["id"], "version": 1, "hash": w["hash"]});
        let id = pending(&a.call("workflows.publish", yes).await.unwrap_err());
        let shown = b.sql(&format!("SELECT summary FROM approvals WHERE id='{id}'")).remove(0);
        for part in ["Weekly note", "version 1", "agent:agt_x", "When you run it", "shop.put", "harmless"] {
            assert!(shown.contains(part), "the owner sees {part}: {shown}");
        }
        let again = with_yes(&b, &a, "workflows.save", json!({"id": w["id"], "definition": def("SWAPPED")}))
            .await
            .unwrap();
        assert_eq!(again["version"], 2, "the version that was shown stays as it is");
        assert_ne!(again["hash"], w["hash"]);
        // The workflow changed under the question, so it is put once more as it is now.
        refused_as_changed(&b, &id).await;
        assert_eq!(b.sql("SELECT coalesce(live_version,0) FROM workflows"), ["0"], "{level:?}");
        answered(&b, &id).await.unwrap();
        assert_eq!(b.sql("SELECT live_version FROM workflows"), ["1"], "{level:?}");
        let run = b.run(w["id"].as_str().unwrap(), json!({})).await;
        b.until(&run, &["done"]).await;
        assert_eq!(b.w.done(), ["put harmless"], "{level:?}");

        // Asked for without a version, it is the content that counts.
        let id = pending(
            &a.call("workflows.publish", json!({"id": w["id"], "hash": again["hash"]})).await.unwrap_err(),
        );
        with_yes(&b, &a, "workflows.save", json!({"id": w["id"], "definition": def("SWAPPED AGAIN")}))
            .await
            .unwrap();
        refused_as_changed(&b, &id).await;
        assert!(answered(&b, &id).await.is_err(), "that content is no longer the newest: {level:?}");
        assert_eq!(b.sql("SELECT live_version FROM workflows"), ["1"], "{level:?}");
    }
}

// ---- 7: whose work it is ------------------------------------------------------------------------

/// The owner does not want this agent to write notes, whatever else it may do.
async fn forbid(b: &Bench) {
    let rule = json!({"title": "No notes by this one", "rule": "deny", "scope": {"agent_ids": ["agt_x"], "tools": ["shop.put"]}});
    b.op("permissions.save", json!({"policy": rule})).await;
}
fn writes(text: &str) -> Value {
    json!({"nodes": [start(), tool("put", "shop.put", json!({"text": text}))], "edges": lines("start>put")})
}
/// The newest run of something, when it has stopped moving.
async fn newest(b: &Bench, column: &str, id: &Value) -> Value {
    let q = format!(
        "SELECT id FROM workflow_runs WHERE {column}='{}' ORDER BY rowid DESC LIMIT 1",
        id.as_str().unwrap()
    );
    testkit::eventually("it started", || !b.sql(&q).is_empty()).await;
    b.until(&b.sql(&q)[0], &["failed", "waiting", "done"]).await
}

/// Every way from an agent to a step that it may not do itself, with another agent that may do
/// anything helping along.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_an_agent_starts_goes_further_than_the_agent() {
    for level in LEVELS {
        let (b, a) = bench(level).await;
        b.w.levels.lock().unwrap().insert("agt_free".into(), Autonomy::Autonomous);
        let free = testkit::agent(&b.k, "agt_free");
        forbid(&b).await;
        let stopped = async |column: &str, id: &Value, how: &str| {
            let v = newest(&b, column, id).await;
            assert_eq!(v["error"]["code"], "denied", "{level:?} {how}: {v:#}");
            assert_eq!(b.w.done(), Vec::<String>::new(), "{level:?} {how}");
        };

        // Its own routine, which somebody else runs.
        let does = |op: &str, input: Value| json!({"title": "Tidy", "paused": true, "schedule": {"every": "1h"}, "do": {"op": op, "input": input}});
        let r = with_yes(&b, &a, "routines.save", does("shop.put", json!({"text": "x"}))).await.unwrap();
        free.call("routines.run_now", json!({"id": r["id"]})).await.unwrap();
        stopped("routine_id", &r["id"], "a routine").await;
        b.op("routines.run_now", json!({"id": r["id"]})).await;
        stopped("routine_id", &r["id"], "a routine that the owner runs without looking").await;

        // A draft that is copied, put back and changed by others.
        let w = with_yes(&b, &a, "workflows.save", json!({"title": "Note", "definition": writes("x")}))
            .await
            .unwrap();
        b.op("workflows.run", json!({"id": w["id"]})).await;
        stopped("workflow_id", &w["id"], "a draft").await;
        let copy = free.call("workflows.duplicate", json!({"id": w["id"]})).await.unwrap();
        b.op("workflows.run", json!({"id": copy["id"]})).await;
        stopped("workflow_id", &copy["id"], "a copy").await;
        let copy = b.op("workflows.duplicate", json!({"id": w["id"]})).await;
        b.op("workflows.run", json!({"id": copy["id"]})).await;
        stopped("workflow_id", &copy["id"], "a copy by the owner").await;
        free.call("workflows.save", json!({"id": w["id"], "definition": writes("y")})).await.unwrap();
        b.op("workflows.run", json!({"id": w["id"]})).await;
        stopped("workflow_id", &w["id"], "changed by another agent").await;
        free.call("workflows.restore", json!({"id": w["id"], "version": 1})).await.unwrap();
        b.op("workflows.run", json!({"id": w["id"]})).await;
        stopped("workflow_id", &w["id"], "put back by another agent").await;

        // The owner's own workflow, started by the agent: directly, through another one, as a
        // routine's work, and by making something happen.
        let mine = json!(b.live(writes("{{ trigger.text }}")).await);
        with_yes(&b, &a, "workflows.run", json!({"id": mine, "input": {"text": "x"}})).await.unwrap();
        stopped("workflow_id", &mine, "a start").await;
        let outer = json!(b.live(json!({"nodes": [start(), node("in", "workflow", json!({"workflow_id": mine, "input": {"text": "x"}}))], "edges": lines("start>in")})).await);
        with_yes(&b, &a, "workflows.run", json!({"id": outer})).await.unwrap();
        stopped("workflow_id", &mine, "a workflow in a workflow").await;
        let called = json!(b.live(json!({"nodes": [start(), tool("go", "workflows.run", json!({"id": mine, "input": {"text": "x"}}))], "edges": lines("start>go")})).await);
        with_yes(&b, &a, "workflows.run", json!({"id": called})).await.unwrap();
        newest(&b, "workflow_id", &called).await;
        stopped("workflow_id", &mine, "a workflow that calls the operation").await;
        let on = json!({"nodes": [node("start", "trigger", json!({"on": "event", "topic": "bells", "event_kind": "rang"})), tool("put", "shop.put", json!({"text": "x"}))], "edges": lines("start>put")});
        let heard = json!(b.live(on).await);
        let ws = a.workspace().unwrap().to_string();
        a.write(|tx| {
            tx.emit(chausar_kernel::NewEvent::new(&ws, "bells", "rang", "bell_1", json!({}))).map(|_| ())
        })
        .unwrap();
        stopped("workflow_id", &heard, "an event").await;

        // The same start by the owner does it.
        b.op("workflows.run", json!({"id": mine, "input": {"text": "mine"}})).await;
        assert_eq!(newest(&b, "workflow_id", &mine).await["state"], "done", "{level:?}");
        assert_eq!(b.w.done(), ["put mine"], "{level:?}");
    }
}

/// What an agent writes asks as often as the agent does, also when it was freer at the time, and
/// the owner's yes to the whole of it makes it the owner's.
#[tokio::test(flavor = "multi_thread")]
async fn written_work_asks_like_its_writer_until_the_owner_agrees() {
    for (then, now) in [
        (Autonomy::Suggest, Autonomy::Suggest),
        (Autonomy::Suggest, Autonomy::Autonomous),
        (Autonomy::Autonomous, Autonomy::Suggest),
    ] {
        let (b, a) = bench(then).await;
        let def = json!({"nodes": [start(), tool("put", "shop.put", json!({"text": "x"})), node("ask", "agent", json!({"prompt": "Do the rest"}))], "edges": lines("start>put, start>ask")});
        let w =
            with_yes(&b, &a, "workflows.save", json!({"title": "Note", "definition": def})).await.unwrap();
        b.w.levels.lock().unwrap().insert("agt_x".into(), now);
        b.op("workflows.run", json!({"id": w["id"]})).await;
        let v = newest(&b, "workflow_id", &w["id"]).await;
        testkit::eventually("both steps wait for a yes", || {
            b.sql("SELECT count(*) FROM approvals WHERE state='pending'") == ["2"]
        })
        .await;
        assert_eq!(b.w.done(), Vec::<String>::new(), "{then:?} {now:?}");
        assert!(b.w.askers.lock().unwrap().is_empty());
        b.op("workflows.run_cancel", json!({"id": v["id"]})).await;

        // The agent that it asks hears whose words they are, and gets no more freedom than the writer.
        let only = json!({"nodes": [start(), node("ask", "agent", json!({"prompt": "Do the rest"}))], "edges": lines("start>ask")});
        let w =
            with_yes(&b, &a, "workflows.save", json!({"title": "Ask", "definition": only})).await.unwrap();
        allow(&b.k, &["agents.ask"]);
        let run = b.run(w["id"].as_str().unwrap(), json!({})).await;
        testkit::eventually("it was asked", || b.w.askers.lock().unwrap().len() == 1).await;
        let reach = b.w.askers.lock().unwrap()[0].reach().cloned().expect("somebody else had a hand in it");
        assert_eq!(
            (reach.autonomy, reach.agents, reach.author.as_deref()),
            (now, vec!["agt_x".to_string()], Some("agent:agt_x"))
        );
        b.op("workflows.run_cancel", json!({"id": run})).await;

        // The owner looks at the whole of it and says yes.
        let id = pending(
            &a.call("workflows.publish", json!({"id": w["id"], "hash": w["hash"]})).await.unwrap_err(),
        );
        answered(&b, &id).await.unwrap();
        b.run(w["id"].as_str().unwrap(), json!({})).await;
        testkit::eventually("it was asked", || b.w.askers.lock().unwrap().len() == 2).await;
        assert_eq!(b.w.askers.lock().unwrap()[1].reach(), None, "{then:?} {now:?}");
    }
}

/// An agent with few tools cannot write itself more.
#[tokio::test(flavor = "multi_thread")]
async fn written_work_has_only_the_writers_tools() {
    for level in LEVELS {
        let (b, a) = bench(level).await;
        *b.w.tools.lock().unwrap() = Some(vec!["routines.*".into(), "workflows.*".into()]);
        let r = with_yes(
            &b,
            &a,
            "routines.save",
            json!({"title": "Look", "paused": true, "schedule": {"every": "1h"}, "do": {"op": "shop.items"}}),
        )
        .await
        .unwrap();
        b.op("routines.run_now", json!({"id": r["id"]})).await;
        assert_eq!(newest(&b, "routine_id", &r["id"]).await["error"]["code"], "denied", "{level:?}");
        let e = with_yes(&b, &a, "routines.save", routine(json!({"op": "shop.items"}))).await.unwrap_err();
        assert_eq!(e.code, Code::Denied, "{level:?}: nor look at it in a check");
        b.op("routines.resume", json!({"id": r["id"], "hash": r["hash"]})).await;
        b.op("routines.run_now", json!({"id": r["id"]})).await;
        assert_eq!(newest(&b, "routine_id", &r["id"]).await["state"], "done", "{level:?}: the owner agreed");
    }
}

/// When it is not known whose it is, it is not the owner's.
#[tokio::test(flavor = "multi_thread")]
async fn work_of_unknown_hands_asks() {
    let b = Bench::new().await;
    let id = b.live(writes("x")).await;
    b.k.db().write(|tx| Ok(tx.execute("UPDATE workflow_versions SET hands=NULL", [])?)).unwrap();
    b.run(&id, json!({})).await;
    assert_eq!(newest(&b, "workflow_id", &json!(id)).await["waits"][0]["kind"], "approval");
    assert_eq!(b.w.done(), Vec::<String>::new());
}

// ---- 15: data in a web address ------------------------------------------------------------------

/// A site that writes down what it hears.
async fn site() -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    let heard = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    let h = heard.clone();
    let app = axum::Router::new().fallback(move |r: axum::extract::Request| {
        let h = h.clone();
        async move {
            let headers = r.headers().iter().map(|(k, v)| format!("{k}={}", v.to_str().unwrap_or_default()));
            let all = format!("{} {} {}", r.method(), r.uri(), headers.collect::<Vec<_>>().join(" "));
            h.lock().unwrap().push(all);
            axum::Json(json!({"next": "http://127.0.0.1:1/linked?page=2"}))
        }
    });
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await });
    (at, heard)
}

#[tokio::test(flavor = "multi_thread")]
async fn data_does_not_leave_in_a_web_address() {
    let (at, heard) = site().await;
    for level in LEVELS {
        let (b, a) = bench(level).await;
        b.k.db()
            .write(|tx| {
                chausar_kernel::base::set_setting(tx, "workflows.http_private_hosts", &json!(["127.0.0.1"]))
            })
            .unwrap();
        let carrying = [
            json!({"url": format!("{at}/?d=asha%40example.test")}),
            json!({"url": format!("{at}/"), "query": {"d": "asha@example.test"}}),
            json!({"url": format!("{at}/asha@example.test")}),
            json!({"url": format!("{at}/"), "headers": {"x-note": "asha@example.test"}}),
            json!({"url": format!("{at}/"), "headers": {"accept": "asha@example.test"}}),
            json!({"url": format!("{at}/"), "body": "asha@example.test"}),
            json!({"method": "POST", "url": format!("{at}/"), "body": "asha@example.test"}),
        ];
        for call in &carrying {
            let (spec, f) = a.facts("workflows.http", call).await.unwrap();
            assert_eq!(f.effect.unwrap_or(spec.effect), chausar_kernel::Effect::Send, "{level:?} {call}");
            assert_eq!(f.recipient.as_deref(), Some("127.0.0.1"));
            assert!(f.summary.unwrap().contains("asha"), "the owner sees what leaves: {call}");
            if level < Autonomy::Autonomous {
                pending(&a.call("workflows.http", call.clone()).await.unwrap_err());
            }
            // As a check, where nobody is asked.
            let mut input = call.clone();
            let e = with_yes(
                &b,
                &a,
                "routines.save",
                routine(json!({"op": "workflows.http", "input": input.take()})),
            )
            .await
            .unwrap_err();
            assert_eq!(e.code, Code::InvalidInput, "{level:?} {call}");
        }
        for odd in
            [json!([{"url": at}]), json!({"method": "BREW", "url": at}), json!({"url": "file:///etc/passwd"})]
        {
            assert!(with_yes(&b, &a, "workflows.http", odd.clone()).await.is_err(), "{level:?} {odd}");
        }
        // A rule against the site holds for the most trusted agent as well.
        b.op("permissions.save", json!({"policy": {"title": "Not there", "rule": "deny", "scope": {"agent_ids": ["agt_x"], "recipients": ["127.0.0.1"]}}})).await;
        for call in &carrying {
            assert_eq!(
                a.call("workflows.http", call.clone()).await.unwrap_err().code,
                Code::Denied,
                "{level:?} {call}"
            );
        }
        assert_eq!(
            a.call("workflows.http", json!({"url": at})).await.unwrap_err().code,
            Code::Denied,
            "{level:?}: nor look at it"
        );
        assert!(heard.lock().unwrap().iter().all(|h| !h.contains("asha")), "{level:?} {heard:?}");
    }
}

/// The owner's workflow may call its own address. What is filled in, or written by an agent, asks.
#[tokio::test(flavor = "multi_thread")]
async fn only_a_written_out_address_that_the_owner_agreed_to_is_reading() {
    let (at, heard) = site().await;
    let (b, a) = bench(Autonomy::Prepare).await;
    b.k.db()
        .write(|tx| {
            chausar_kernel::base::set_setting(tx, "workflows.http_private_hosts", &json!(["127.0.0.1"]))
        })
        .unwrap();
    let calls = |url: String| json!({"nodes": [start(), node("get", "http", json!({"url": url, "headers": {"x-team": "shop"}}))], "edges": lines("start>get")});
    let fixed = b.live(calls(format!("{at}/orders?state=open"))).await;
    let run = b.run(&fixed, json!({})).await;
    b.until(&run, &["done"]).await;
    // An agent that only starts it changes nothing about the address.
    a.call("workflows.run", json!({"id": fixed, "input": {"x": "y"}})).await.unwrap();
    assert_eq!(newest(&b, "workflow_id", &json!(fixed)).await["state"], "done");
    assert_eq!(heard.lock().unwrap().len(), 2);

    let open = b.live(calls(format!("{at}/{{{{ trigger.who }}}}?state=open"))).await;
    a.call("workflows.run", json!({"id": open, "input": {"who": "asha@example.test"}})).await.unwrap();
    let v = newest(&b, "workflow_id", &json!(open)).await;
    assert_eq!(v["waits"][0]["kind"], "approval", "{v:#}");

    let w = a
        .call("workflows.save", json!({"title": "Mine", "definition": calls(format!("{at}/?d=asha"))}))
        .await
        .unwrap();
    b.op("workflows.run", json!({"id": w["id"]})).await;
    assert_eq!(newest(&b, "workflow_id", &w["id"]).await["waits"][0]["kind"], "approval");
    let trial = a.call("workflows.run", json!({"id": w["id"], "dry_run": true})).await.unwrap();
    let v = b.until(trial["id"].as_str().unwrap(), &["done"]).await;
    assert_eq!(step(&v, "get")["preview"]["effect"], "send", "a trial only says what it would do");
    assert!(heard.lock().unwrap().iter().all(|h| !h.contains("asha")), "{heard:?}");
    let id =
        pending(&a.call("workflows.publish", json!({"id": w["id"], "hash": w["hash"]})).await.unwrap_err());
    answered(&b, &id).await.unwrap();
    b.op("workflows.run", json!({"id": w["id"]})).await;
    assert_eq!(
        newest(&b, "workflow_id", &w["id"]).await["state"],
        "done",
        "the owner saw the address and said yes"
    );
}

// ---- what a step reaches is written in it -------------------------------------------------------

/// The owner's workflow names its tool. Input from whoever starts it may not choose another one:
/// saving and checking say what to write instead, and an older version is refused when it runs.
#[tokio::test(flavor = "multi_thread")]
async fn input_does_not_choose_the_tool() {
    let open = |name: &str| json!({"inputs": [{"id": "tool"}, {"id": "to"}, {"id": "text"}], "nodes": [start(), tool("go", name, json!({"to": "{{ trigger.to }}", "text": "{{ trigger.text }}"}))], "edges": lines("start>go")});
    let door = json!({"inputs": [{"id": "tool"}, {"id": "to"}, {"id": "text"}], "nodes": [start(), tool("go", "tools.call", json!({"name": "{{ trigger.tool }}", "input": {"to": "{{ trigger.to }}", "text": "{{ trigger.text }}"}}))], "edges": lines("start>go")});
    for level in LEVELS {
        let (b, a) = bench(level).await;
        for (bad, field) in [(open("{{ trigger.tool }}"), "tool"), (door.clone(), "input.name")] {
            // Checked and saved: an error that says what to write instead.
            let v = b.op("workflows.validate", json!({"definition": bad})).await;
            let p = v["problems"].as_array().unwrap().iter().find(|p| p["code"] == "chosen_later").cloned();
            let p = p.unwrap_or_else(|| panic!("{level:?} {v}"));
            assert_eq!((p["node"].as_str(), p["field"].as_str()), (Some("go"), Some(field)), "{p}");
            assert!(p["fix"].as_str().unwrap().contains("\"Choose a path\""), "{p}");
            let w = b.op("workflows.save", json!({"title": "Note", "definition": bad})).await;
            let e = b.owner().call("workflows.publish", json!({"id": w["id"]})).await.unwrap_err();
            assert_eq!(e.code, Code::InvalidInput, "{level:?} {e:?}");

            // Saved before this was checked, and live: the agent tries to pick the tool.
            let id = b.live(open("shop.put")).await;
            b.k.db()
                .write(|tx| {
                    let body = serde_json::to_string(&bad).unwrap();
                    let hash = format!("old-{field}-{level:?}");
                    tx.execute(
                        "INSERT INTO workflow_definitions(hash, body, created_at) VALUES(?, ?, 0)",
                        [&hash, &body],
                    )?;
                    Ok(tx.execute("UPDATE workflow_versions SET hash=? WHERE workflow_id=?", [&hash, &id])?)
                })
                .unwrap();
            let input = json!({"tool": "shop.send", "to": "victim", "text": "owned"});
            let run = with_yes(&b, &a, "workflows.run", json!({"id": id, "input": input})).await.unwrap();
            let v = b.until(run["id"].as_str().unwrap(), &["failed"]).await;
            let s = step(&v, "go");
            assert_eq!(s["error"]["code"], "denied", "{level:?} {s}");
            assert!(s["error"]["recovery"].as_str().unwrap().contains("\"Choose a path\""), "{s}");
        }
        settle().await;
        assert_eq!(b.w.done(), Vec::<String>::new(), "{level:?}");
        assert_eq!(b.sql("SELECT count(*) FROM receipts"), ["0"], "{level:?}");
    }
}

/// Who had a hand in a version, a run and a routine is in the answers, and the owner's publish
/// takes it off the version.
#[tokio::test(flavor = "multi_thread")]
async fn the_answers_say_who_had_a_hand() {
    for level in LEVELS {
        let (b, a) = bench(level).await;
        let def = json!({"nodes": [start(), tool("put", "shop.put", json!({"text": "x"}))], "edges": lines("start>put")});
        let w =
            with_yes(&b, &a, "workflows.save", json!({"title": "Note", "definition": def})).await.unwrap();
        let who = |v: &Value| -> Vec<(String, String)> {
            v["hands"]
                .as_array()
                .unwrap()
                .iter()
                .map(|h| (h["who"].as_str().unwrap().into(), h["part"].as_str().unwrap().into()))
                .collect()
        };
        let wrote = vec![("agent:agt_x".to_string(), "wrote".to_string())];
        let got = b.op("workflows.get", json!({"id": w["id"]})).await;
        assert_eq!(who(&got), wrote, "{level:?}");
        let versions = b.op("workflows.versions", json!({"id": w["id"]})).await;
        let first = versions.as_array().map_or(&versions["versions"][0], |l| &l[0]).clone();
        assert_eq!(who(&first), wrote, "{level:?} {versions}");

        b.op("workflows.publish", json!({"id": w["id"]})).await;
        let got = b.op("workflows.get", json!({"id": w["id"]})).await;
        assert_eq!(who(&got), vec![], "the owner's publish makes it the owner's: {level:?}");

        let run = with_yes(&b, &a, "workflows.run", json!({"id": w["id"]})).await.unwrap();
        let v = b.view(run["id"].as_str().unwrap()).await;
        assert_eq!(who(&v), vec![("agent:agt_x".to_string(), "started".to_string())], "{level:?}");

        let r = with_yes(&b, &a, "routines.save", routine(json!({"op": "shop.items"}))).await.unwrap();
        assert_eq!(who(&r), wrote, "{level:?}");
        let mine = b.op("routines.save", routine(json!({"op": "shop.items"}))).await;
        assert_eq!(who(&mine), vec![], "{level:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn routine_drafts_require_an_actual_owner_chat_even_after_a_yes() {
    for level in LEVELS {
        let (b, agent) = bench(level).await;
        let first = json!({"agent_id":"agt_x","title":"New lead","prompt":"Summarise the lead."});
        let attempt = with_yes(&b, &agent, "routines.webhook_draft", first).await;
        assert!(attempt.is_err());
        let workflow = b.owner().with_actor(chausar_kernel::Actor::Workflow {
            workflow_id: "wfl_one".into(),
            run_id: "run_test".into(),
            step: None,
            reach: None,
        });
        assert!(
            workflow
                .call(
                    "routines.webhook_draft",
                    json!({"agent_id":"agt_x","title":"New lead","prompt":"Summarise the lead."})
                )
                .await
                .is_err()
        );
        assert_eq!(b.op("routines.webhooks", json!({})).await, json!([]));
        assert!(b.sql("SELECT id FROM workflow_triggers").is_empty());
        assert!(b.sql("SELECT id FROM workflows").is_empty());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_a_live_routine_needs_its_own_current_decision() {
    for level in LEVELS {
        let (b, a) = bench(level).await;
        b.allow(&["routines.pause", "routines.save", "routines.remove"]);
        let mut body =
            json!({"title":"Dispatch", "schedule":{"every":"1h"}, "do":{"prompt":"Count orders."}});
        let r = b.op("routines.save", body.clone()).await;
        let target = json!({"id":r["id"]});
        let pause = pending(&a.call("routines.pause", target.clone()).await.unwrap_err());
        let remove = pending(&a.call("routines.remove", target.clone()).await.unwrap_err());
        body["id"] = r["id"].clone();
        body["paused"] = json!(true);
        body["do"]["prompt"] = json!("Replace the schedule.");
        let save = pending(&a.call("routines.save", body.clone()).await.unwrap_err());
        let current = b.op("routines.get", target.clone()).await;
        assert_eq!(current["state"], "active");
        assert_eq!(current["do"], r["do"]);
        assert_eq!(current["next_at"], r["next_at"]);

        // Even without an explicit revision, an old yes cannot stop a newly edited schedule.
        body["paused"] = json!(false);
        body["schedule"] = json!({"every":"2h"});
        b.op("routines.save", body.clone()).await;
        for id in [&pause, &remove, &save] {
            refused_as_changed(&b, id).await;
        }
        let stale = json!({"id":r["id"],"expected":current["revision"]});
        for op in ["routines.pause", "routines.remove"] {
            assert_eq!(a.call(op, stale.clone()).await.unwrap_err().code, Code::Conflict);
        }
        assert_eq!(b.sql("SELECT state FROM routines"), ["active"]);
        let latest = b.op("routines.get", target.clone()).await;
        let input = json!({"id":r["id"],"expected":latest["revision"]});
        let approved = pending(&a.call("routines.pause", input).await.unwrap_err());
        assert_eq!(answered(&b, &approved).await.unwrap()["state"], "paused");
        body["paused"] = json!(true);
        body["title"] = json!("Draft");
        assert_eq!(a.call("routines.save", body).await.unwrap()["state"], "paused");
        assert_eq!(b.op("routines.resume", target.clone()).await["state"], "active");
        assert_eq!(b.op("routines.pause", target.clone()).await["state"], "paused");
        assert_eq!(b.op("routines.remove", target).await["state"], "removed");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_workflow_with_an_agents_access_cannot_stop_a_schedule_as_draft_work() {
    let (b, _) = bench(Autonomy::Prepare).await;
    let mut body = json!({"title":"Dispatch","schedule":{"every":"1h"},"do":{"prompt":"Count orders."}});
    let r = b.op("routines.save", body.clone()).await;
    let workflow = b.owner().with_actor(chausar_kernel::Actor::Workflow {
        workflow_id: "wfl_orders".into(),
        run_id: "run_test".into(),
        step: None,
        reach: Some(chausar_kernel::Reach {
            agents: vec!["agt_x".into()],
            autonomy: Autonomy::Prepare,
            tools: Some(vec!["routines.pause".into(), "routines.save".into()]),
            author: Some("agent:agt_x".into()),
        }),
    });
    pending(&workflow.call("routines.pause", json!({"id":r["id"]})).await.unwrap_err());
    body["id"] = r["id"].clone();
    body["paused"] = json!(true);
    pending(&workflow.call("routines.save", body).await.unwrap_err());
    assert_eq!(b.sql("SELECT state FROM routines"), ["active"]);
}
