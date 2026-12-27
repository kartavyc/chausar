//! Memory allowances count retained records, independent of audience or provenance changes.
mod common;
use chausar_kernel::{Actor, Autonomy, Code, MINUTE, Reach, Role, testkit};
use chausar_providers::testkit::{Scripted, answer, call, data};
use common::*;
use serde_json::json;

const LIMIT: &str = "memory.set_budget";
const SEE: &str = "memory.budget";
const ADD: &str = "memory.add_private";
const LIST: &str = "memory.budget_notes";

#[tokio::test(flavor = "multi_thread")]
async fn only_the_owner_controls_counts_and_each_agent_keeps_its_own_limit() {
    let d = Desk::new(Scripted::echo()).await;
    let a = d.agent("Anu").await;
    let b = d.agent("Bina").await;
    let change = json!({"agent_id":a,"limit":1});
    let note = json!({"agent_id":a,"text":"Amber rooms face east."});
    let query = json!({"agent_id":a});
    let page = json!({"agent_id":a,"offset":0});
    let other = id(&d.ok("workspaces.create", json!({"kind":"business","name":"Different office"})).await);
    for caller in [
        d.owner().with_actor(Actor::Person { role: Role::Member, device_id: "test".into() }),
        d.owner().with_actor(Actor::Person { role: Role::Viewer, device_id: "test".into() }),
        testkit::agent(&d.k, &a),
        d.k.ctx(Actor::Owner, Some(&other)),
    ] {
        for (op, input) in [(LIMIT, &change), (SEE, &query), (ADD, &note), (LIST, &page)] {
            assert!(caller.call(op, input.clone()).await.is_err(), "{op}");
        }
    }
    assert!(d.call(LIMIT, json!({"agent_id":a,"limit":1000001})).await.is_err());
    assert_eq!(d.ok(LIMIT, change.clone()).await["limit"], 1);
    assert_eq!(d.call(LIMIT, change).await.unwrap_err().code, Code::Conflict);
    let first = d.ok(ADD, note.clone()).await;
    assert_eq!(first["agent_id"], a);
    assert_eq!(first["source"], "owner");
    assert_eq!(first["id"], d.ok(ADD, note).await["id"]);
    assert!(
        d.call("memory.copy_private", json!({"agent_id":a,"text":"Call tomorrow","label":"Outside"}))
            .await
            .is_err()
    );
    assert!(
        testkit::agent(&d.k, &a)
            .call("memory.save", json!({"text":"No room for a shared fact"}))
            .await
            .is_err()
    );
    assert!(
        testkit::agent(&d.k, &b)
            .call("memory.search", json!({"query":"Amber"}))
            .await
            .unwrap()
            .as_array()
            .unwrap()
            .is_empty()
    );
    d.ok("memory.copy_private", json!({"agent_id":b,"text":"Evening classes","label":"External"})).await;
    let d = d.restart().await;
    assert_eq!(d.ok(SEE, query.clone()).await, json!({"private":1,"retained":1,"limit":1}));
    assert_eq!(d.ok(SEE, json!({"agent_id":b})).await, json!({"private":1,"retained":1,"limit":null}));
    d.ok(LIMIT, json!({"agent_id":a,"limit":0,"previous":1})).await;
    d.ok("memory.update", json!({"id":first["id"],"text":"Amber rooms face west."})).await;
    assert_eq!(d.ok(LIST, page).await[0]["text"], "Amber rooms face west.");
    d.ok("memory.forget", json!({"id":first["id"]})).await;
    assert_eq!(d.ok(SEE, query).await["retained"], 0);
    assert!(d.call(ADD, json!({"agent_id":a,"text":"Still out of space."})).await.is_err());
    d.ok(LIMIT, json!({"agent_id":a,"previous":0,"limit":null})).await;
    d.ok(ADD, json!({"agent_id":a,"text":"Space again."})).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn one_remaining_slot_cannot_be_taken_twice_or_bypassed_through_a_workflow() {
    let d = Desk::new(Scripted::echo()).await;
    let a = d.agent("Anu").await;
    d.ok(LIMIT, json!({"agent_id":a,"limit":1})).await;
    let (l, r) = tokio::join!(
        d.call(ADD, json!({"agent_id":a,"text":"One"})),
        d.call(ADD, json!({"agent_id":a,"text":"Two"}))
    );
    assert_ne!(l.is_ok(), r.is_ok());
    let first = l.or(r).unwrap();
    let flow = d.owner().with_actor(Actor::Workflow {
        workflow_id: "w".into(),
        run_id: "r".into(),
        step: None,
        reach: Some(Reach {
            agents: vec![a.clone()],
            author: Some(format!("agent:{a}")),
            tools: None,
            autonomy: Autonomy::Prepare,
        }),
    });
    let note = json!({"text":"Follow up on Wednesday"});
    assert_eq!(flow.call("memory.save", note.clone()).await.unwrap_err().code, Code::NotAllowedNow);
    d.ok("memory.forget", json!({"id":first["id"]})).await;
    let shared = flow.call("memory.save", note).await.unwrap();
    assert!(shared["agent_id"].is_null());
    d.ok("memory.update", json!({"id":shared["id"],"text":"Follow up on Thursday"})).await;
    d.ok("memory.save", json!({"text":"A note from the owner"})).await;
    assert_eq!(d.ok(SEE, json!({"agent_id":a})).await, json!({"limit":1,"private":0,"retained":1}));
    assert_eq!(d.ok(LIST, json!({"agent_id":a,"offset":0})).await[0]["id"], shared["id"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn automatic_learning_keeps_its_first_note_and_finishes_when_the_limit_is_reached() {
    let d = Desk::new(Scripted::replying(|s| {
        if s.system.contains("You look back at finished work") {
            return vec![data(json!({"memories":[
                {"kind":"fact","text":"The class meets on Monday","subject":"class.day","quote":null},
                {"kind":"fact","text":"The class meets on Friday","subject":"class.day","quote":null}
            ],"skill":null}))];
        }
        vec![
            call("fixture.note", json!({"text":"A"})),
            call("fixture.note", json!({"text":"B"})),
            call("fixture.note", json!({"text":"C"})),
            call("fixture.note", json!({"text":"D"})),
            answer("Done."),
        ]
    }))
    .await;
    let agent = d.review_agent().await;
    d.allow_reviews(&agent, 10, false).await;
    let a = id(&d.lead().await);
    d.ok(LIMIT, json!({"agent_id":a,"limit":1})).await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Review class dates").await, "run_id");
    d.until(&run, "done").await;
    d.clock.advance(11 * MINUTE);
    d.turns(2).await;
    testkit::eventually("saved note", || {
        d.owner()
            .read(
                |db| Ok(db.query_row("SELECT count(*) FROM memories", [], |row| row.get::<_, i64>(0))? == 1),
            )
            .unwrap()
    })
    .await;
    let notes = d.ok(LIST, json!({"agent_id":a,"offset":0})).await;
    assert_eq!(notes[0]["text"], "The class meets on Monday");
    assert_eq!(notes[0]["state"], "active");
    assert_eq!(d.ok(SEE, json!({"agent_id":a})).await, json!({"limit":1,"private":0,"retained":1}));
}

#[test]
fn upgrading_attributes_only_unedited_shared_notes_with_matching_runs() {
    let db = rusqlite::Connection::open_in_memory().unwrap();
    db.execute_batch(r#"
        CREATE TABLE agents(id TEXT, workspace_id TEXT);
        CREATE TABLE runs(id TEXT, agent_id TEXT, workspace_id TEXT);
        CREATE TABLE memories(seq INTEGER,workspace_id TEXT,agent_id TEXT,origin TEXT,created_at INTEGER,updated_at INTEGER);
        INSERT INTO agents VALUES ('a','w'),('b','w'),('c','x');
        INSERT INTO runs VALUES ('r','a','w'),('s','c','x');
        INSERT INTO memories VALUES
          (1,'w',NULL,'{"by":"agent:a","run_id":"r"}',1,1),
          (2,'w',NULL,'{"by":"agent:b","run_id":"r"}',1,1),
          (3,'w',NULL,'{"by":"agent:c","run_id":"s"}',1,1),
          (4,'w',NULL,'{"by":"copy:agent:a","run_id":"r"}',1,1),
          (5,'w',NULL,'{"by":"agent:a","run_id":"r"}',1,2),
          (6,'w','b','{"by":"owner"}',1,1);
    "#).unwrap();
    db.execute_batch(include_str!("../src/memory/budget.sql")).unwrap();
    let ids: String = db
        .query_row(
            "SELECT group_concat(seq||':'||coalesce(agent_id,saved_by_agent) ORDER BY seq) FROM memories",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(ids, "1:a,6:b");
}
