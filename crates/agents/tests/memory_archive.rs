//! Archive lookup is a deliberate local read. It grants no new recall path to a run.
mod common;
use chausar_kernel::{Actor, Autonomy, Code, MINUTE, Reach, Role, testkit};
use chausar_providers::testkit::Scripted;
use common::*;
use serde_json::{Value, json};

const ARCHIVE: &str = "memory.search_archive";

fn arrangement(day: &str) -> Value {
    json!({"text":format!("Orchid deliveries on {day}"), "kind":"preference", "subject":"courier.schedule"})
}

#[tokio::test(flavor = "multi_thread")]
async fn history_keeps_the_actual_end_date_and_never_becomes_an_instruction() {
    let d = Desk::new(Scripted::echo()).await;
    let old = d.ok("memory.save", arrangement("Monday")).await;
    d.clock.advance(MINUTE);
    let current = d.ok("memory.save", arrangement("Friday")).await;
    let guessed =
        testkit::agent(&d.k, &id(&d.lead().await)).call("memory.save", arrangement("Tuesday")).await.unwrap();
    assert_eq!(guessed["state"], "disputed");
    d.clock.advance(MINUTE);
    d.ok("memory.update", json!({"id":old["id"],"text":"Orchid deliveries on Monday mornings"})).await;
    let d = d.restart().await;
    let query = json!({"query":"ORCHID"});
    let page = d.ok(ARCHIVE, query.clone()).await;
    assert_eq!(page["notes"].as_array().unwrap().len(), 1);
    let hit = &page["notes"][0];
    assert_eq!(hit["id"], old["id"]);
    assert_eq!(hit["subject"], "courier.schedule");
    assert_eq!(hit["created_at"], old["created_at"]);
    assert_eq!(hit["ended_at"], current["created_at"]);
    assert!(hit.get("origin").is_none());
    assert_eq!(d.ok(ARCHIVE, json!({"query":"courier morn"})).await, page);
    assert_eq!(d.ok(ARCHIVE, json!({"query":"orchid tuesday"})).await["notes"], json!([]));

    let active = d.ok("memory.search", query).await;
    assert_eq!(active, json!([current]));
    let chat = d.chat().await;
    let sent = d.say(&chat, "When are the Orchid deliveries?").await;
    d.until(&text(&sent, "run_id"), "done").await;
    let prompt = d.heard();
    assert!(prompt.contains("Orchid deliveries on Friday"), "{prompt}");
    assert!(
        !prompt.contains("Orchid deliveries on Monday") && !prompt.contains("Orchid deliveries on Tuesday")
    );
    assert!(!prompt.contains(ARCHIVE));
    assert_eq!(d.ok("memory.why", json!({"id":old["id"]})).await["memory"]["uses"], 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_owner_searches_exactly_one_notebook_in_the_current_workspace() {
    let d = Desk::new(Scripted::echo()).await;
    let a = d.agent("Mira").await;
    let b = d.agent("Lina").await;
    for (agent, day) in [(&a, "Monday"), (&b, "Tuesday")] {
        for when in [day, "Saturday"] {
            let mut note = arrangement(when);
            note["private"] = json!(true);
            testkit::agent(&d.k, agent).call("memory.save", note).await.unwrap();
        }
    }
    d.ok("memory.save", arrangement("Wednesday")).await;
    d.ok("memory.save", arrangement("Thursday")).await;
    for (agent, day) in [(Some(&a), "Monday"), (Some(&b), "Tuesday"), (None, "Wednesday")] {
        let page = d.ok(ARCHIVE, json!({"query":"orchid","agent_id":agent})).await;
        assert_eq!(page["notes"].as_array().unwrap().len(), 1);
        assert_eq!(page["notes"][0]["text"], arrangement(day)["text"]);
    }

    let input = json!({"query":"orchid","agent_id":a});
    let shared = json!({"query":"orchid"});
    let other = id(&d.ok("workspaces.create", json!({"kind":"business","name":"Other shop"})).await);
    let elsewhere = d.k.ctx(Actor::Owner, Some(&other));
    assert_eq!(elsewhere.call(ARCHIVE, shared.clone()).await.unwrap()["notes"], json!([]));
    assert_eq!(elsewhere.call(ARCHIVE, input.clone()).await.unwrap_err().code, Code::NotFound);
    for caller in [
        d.owner().with_paired(true),
        d.owner().with_remote_origin(true),
        d.owner().with_local_script(),
        d.owner().with_actor(Actor::Person { role: Role::Member, device_id: "test".into() }),
        d.owner().with_actor(Actor::Person { role: Role::Viewer, device_id: "test".into() }),
    ] {
        assert!(caller.call(ARCHIVE, input.clone()).await.is_err());
        assert!(caller.call(ARCHIVE, shared.clone()).await.is_err());
    }
    for autonomy in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        d.ok("agents.update", json!({"id":a,"autonomy":autonomy})).await;
        let workflow = d.owner().with_actor(Actor::Workflow {
            workflow_id: "w".into(),
            run_id: "r".into(),
            step: None,
            reach: Some(Reach { agents: vec![a.clone()], autonomy, tools: None, author: None }),
        });
        for caller in [workflow, testkit::agent(&d.k, &a)] {
            assert!(caller.call(ARCHIVE, input.clone()).await.is_err());
            assert!(caller.call(ARCHIVE, shared.clone()).await.is_err());
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn expiry_forgetting_and_reinstatement_apply_to_the_same_rows() {
    let d = Desk::new(Scripted::echo()).await;
    let mut note = arrangement("Monday");
    note["expires_at"] = json!(d.k.now() + MINUTE);
    d.ok("memory.save", note).await;
    let returned = d.ok("memory.save", arrangement("Tuesday")).await;
    let removed = d.ok("memory.save", arrangement("Wednesday")).await;
    let current = d.ok("memory.save", arrangement("Saturday")).await;
    let query = json!({"query":"orchid"});
    assert_eq!(d.ok(ARCHIVE, query.clone()).await["notes"].as_array().unwrap().len(), 3);
    d.clock.advance(MINUTE);
    assert_eq!(d.ok(ARCHIVE, json!({"query":"Monday"})).await["notes"], json!([]));
    d.ok("memory.forget", json!({"id":removed["id"]})).await;
    assert_eq!(d.ok(ARCHIVE, json!({"query":"Wednesday"})).await["notes"], json!([]));
    let remaining = d.ok(ARCHIVE, query.clone()).await;
    assert_eq!(remaining["notes"].as_array().unwrap().len(), 1);
    assert_eq!(remaining["notes"][0]["id"], returned["id"]);
    d.ok("memory.update", json!({"id":returned["id"],"confirm":true})).await;
    let d = d.restart().await;
    let remaining = d.ok(ARCHIVE, query.clone()).await;
    assert_eq!(remaining["notes"].as_array().unwrap().len(), 1);
    assert_eq!(remaining["notes"][0]["id"], current["id"]);
    assert_eq!(d.ok("memory.search", query).await[0]["id"], returned["id"]);
    let copies: i64 = d
        .owner()
        .read(|db| {
            Ok(db.query_row(
                "SELECT count(*) FROM memories_fts WHERE memories_fts MATCH 'Wednesday'",
                [],
                |row| row.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(copies, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn keywords_are_required_literal_and_bounded_even_with_identical_end_dates() {
    let d = Desk::new(Scripted::echo()).await;
    for query in ["", "  ", "* ()", &"x".repeat(161)] {
        assert_eq!(d.call(ARCHIVE, json!({"query":query})).await.unwrap_err().code, Code::InvalidInput);
    }
    for i in 0..22 {
        d.ok("memory.save", arrangement(&format!("सोमवार {i}"))).await;
    }
    let first = d.ok(ARCHIVE, json!({"query":"सोमवार"})).await;
    let last = d.ok(ARCHIVE, json!({"query":"सोमवार","offset":20})).await;
    assert_eq!(first["more"], true);
    assert_eq!(first["notes"].as_array().unwrap().len(), 20);
    assert_eq!(first["notes"][0]["text"], arrangement("सोमवार 20")["text"]);
    assert_eq!(last["more"], false);
    assert_eq!(last["notes"].as_array().unwrap().len(), 1);
    assert_eq!(last["notes"][0]["text"], arrangement("सोमवार 0")["text"]);
    assert_eq!(d.ok(ARCHIVE, json!({"query":"unknown OR Orchid*"})).await["notes"], json!([]));
}
