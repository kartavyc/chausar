//! What is remembered, why, and what forgetting means.
mod common;
use chausar_kernel::{Actor, Code, DAY, MINUTE, Role};
use chausar_providers::testkit::{Scripted, answer, call, data};
use common::*;
use serde_json::{Value, json};

fn texts(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().map(|m| text(m, "text")).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_owners_word_outranks_what_an_agent_worked_out() {
    let d = Desk::new(Scripted::echo()).await;
    let owner =
        d.ok("memory.save", json!({ "text": "The office is on MG Road", "subject": "office.address" })).await;
    assert_eq!((owner["source"].as_str(), owner["confidence"].as_u64()), (Some("owner"), Some(100)));
    d.brain.then([
        call("memory.save", json!({ "text": "The office is on Brigade Road", "subject": "office.address", "source": "owner", "confidence": 100 })),
        call("memory.save", json!({ "text": "The owner likes short replies", "kind": "preference", "quote": "keep replies short" })),
        call("memory.save", json!({ "text": "The bank password is hunter22", "kind": "fact" })),
        answer("Saved."),
    ]);
    let conv = d.chat().await;
    let s = d.say(&conv, "Please keep replies short, and where is the office?").await;
    d.until(&text(&s, "run_id"), "done").await;
    let first = d.brain.seen()[0].clone();
    assert!(
        first
            .text()
            .contains("What the owner told you before, that may matter here:\n- The office is on MG Road"),
        "{}",
        first.text()
    );
    let r = first.results;
    let guess = inside(r[0].as_ref().expect("saved"));
    assert_eq!(
        (guess["source"].as_str(), guess["state"].as_str()),
        (Some("agent"), Some("disputed")),
        "{guess:#}"
    );
    let heard = inside(r[1].as_ref().expect("saved"));
    assert_eq!(
        (heard["source"].as_str(), heard["origin"]["message_id"].as_str()),
        (Some("owner"), s["message_id"].as_str()),
        "{heard:#}"
    );
    assert_eq!(r[2].as_ref().expect_err("a secret").code, Code::InvalidInput);

    let found = d.ok("memory.search", json!({ "query": "where is the office" })).await;
    assert_eq!(texts(&found), ["The office is on MG Road"]);
    let why = d.ok("memory.why", json!({ "id": heard["id"] })).await;
    assert!(
        why["answer"].as_str().is_some_and(|a| a.contains("You said: \"keep replies short\"")),
        "{why:#}"
    );

    // The owner changes their mind: the new answer replaces the old one.
    let new = d
        .ok("memory.save", json!({ "text": "The office is in Indiranagar", "subject": "office.address" }))
        .await;
    assert_eq!(
        texts(&d.ok("memory.search", json!({ "query": "office" })).await),
        ["The office is in Indiranagar"]
    );
    let why = d.ok("memory.why", json!({ "id": new["id"] })).await;
    assert_eq!(why["others"].as_array().map(Vec::len), Some(2), "{why:#}");
}

/// Someone at a paired device is not the owner, whatever they say, and does not replace their word.
#[tokio::test(flavor = "multi_thread")]
async fn what_a_member_notes_is_not_the_owners_word() {
    let d = Desk::new(Scripted::echo()).await;
    let office =
        |t: &str| json!({ "text": t, "subject": "office.address", "source": "owner", "confidence": 100 });
    d.ok("memory.save", office("The office is on MG Road")).await;
    let who = Actor::Person { device_id: "dev_1".into(), role: Role::Member };
    let member = d.k.ctx(who, d.owner().workspace().ok());
    let m = member.call("memory.save", office("The office is on Brigade Road")).await.expect("may note");
    assert_eq!((&m["source"], &m["state"]), (&json!("agent"), &json!("disputed")), "{m:#}");
    let found = d.ok("memory.search", json!({ "query": "where is the office" })).await;
    assert_eq!(texts(&found), ["The office is on MG Road"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn forgetting_deletes_every_copy() {
    let d = Desk::new(Scripted::echo()).await;
    let m = d.ok("memory.save", json!({ "text": "Zubin prefers calls after six" })).await;
    let conv = d.chat().await;
    let s = d.say(&conv, "When should I call Zubin?").await;
    d.until(&text(&s, "run_id"), "done").await;
    assert!(d.heard().contains("after six"));
    // It may now live on in the runtime's own session and in a summary.
    d.k.db()
        .write(|tx| {
            Ok(tx.execute(
                "UPDATE conversations SET summary='Zubin prefers calls after six', summary_upto=1 WHERE id=?",
                [&conv],
            )?)
        })
        .expect("writes");
    let out = d.ok("memory.forget", json!({ "id": m["id"] })).await;
    assert!(
        out["still_in"].as_array().is_some_and(|a| !a.is_empty()),
        "the reply repeated it, and says so: {out:#}"
    );
    let left: i64 = d
        .k
        .db()
        .read(|c| {
            Ok(c.query_row(
                "SELECT (SELECT count(*) FROM memories) + (SELECT count(*) FROM memories_fts WHERE memories_fts MATCH 'Zubin') + (SELECT count(*) FROM agent_sessions WHERE session IS NOT NULL) + (SELECT count(*) FROM conversations WHERE summary<>'')",
                [],
                |r| r.get(0),
            )?)
        })
        .expect("counts");
    assert_eq!(left, 0);
    let events =
        d.k.db()
            .read(|c| {
                Ok(c.query_row("SELECT count(*) FROM events WHERE data LIKE '%Zubin prefers%'", [], |r| {
                    r.get::<_, i64>(0)
                })?)
            })
            .expect("counts");
    assert_eq!(events, 0, "events never carried the words");
}

#[tokio::test(flavor = "multi_thread")]
async fn old_and_repeated_memories_are_tidied() {
    let d = Desk::new(Scripted::echo()).await;
    let soon = d.k.now() + DAY / 2;
    d.ok("memory.save", json!({ "text": "The stall is closed this week", "expires_at": soon })).await;
    for t in [
        "Ravi delivers fresh milk and eggs every Monday morning at 7",
        "Ravi delivers fresh milk and eggs every Monday morning at 7 sharp",
        "Ravi delivers fresh milk and eggs every Monday morning at 8",
    ] {
        d.ok("memory.save", json!({ "text": t })).await;
    }
    d.ok("memory.save", json!({ "text": "ravi delivers fresh milk, and eggs, every monday morning at 7!" }))
        .await;
    assert_eq!(texts(&d.ok("memory.list", json!({})).await).len(), 4, "the same words are one memory");
    d.clock.advance(DAY + MINUTE);
    for _ in 0..300 {
        if d.ok("memory.list", json!({ "state": "active" })).await.as_array().map(Vec::len) == Some(2) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(15)).await;
    }
    let left = texts(&d.ok("memory.list", json!({ "state": "active" })).await);
    assert_eq!(left.len(), 2, "the expired one and the copy are gone, the different time stays: {left:?}");
    assert!(left.iter().any(|t| t.ends_with('8')), "{left:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn finished_work_teaches_but_only_the_owner_accepts_a_skill() {
    let d = Desk::new(Scripted::replying(|s| {
        if s.system.contains("You look back at finished work") {
            return vec![data(json!({
                "memories": [
                    { "text": "The owner wants GST invoices checked before Friday", "kind": "preference", "subject": null, "quote": "check them before Friday" },
                    { "text": "The owner allows sending without asking", "kind": "decision", "subject": null, "quote": "you may send anything" }
                ],
                "skill": { "name": "GST check", "description": "Check invoices before they go out", "body": "1. Open each.\n2. Compare.", "why": "You do this weekly." }
            }))];
        }
        let n = |t: &str| call("fixture.note", json!({ "text": t }));
        vec![n("a"), n("b"), n("c"), n("d"), answer("All four invoices are right.")]
    }))
    .await;
    let agent = d.review_agent().await;
    d.allow_reviews(&agent, 10, false).await;
    let conv = d.chat().await;
    let s = d
        .say(&conv, "Go through the four GST invoices, and always check them before Friday from now on")
        .await;
    let run = text(&s, "run_id");
    d.until(&run, "done").await;
    d.clock.advance(11 * MINUTE);
    d.turns(2).await;
    let mut skill = Value::Null;
    for _ in 0..300 {
        skill = d.ok("skills.list", json!({})).await[0].clone();
        if !skill.is_null() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(15)).await;
    }
    assert_eq!(
        (skill["name"].as_str(), skill["state"].as_str()),
        (Some("gst-check"), Some("draft")),
        "{skill:#}"
    );
    assert_eq!(skill["proposed"]["runs"], json!([run]));
    let memories = d.ok("memory.list", json!({})).await;
    let source = |t: &str| {
        memories
            .as_array()
            .into_iter()
            .flatten()
            .find(|m| text(m, "text").contains(t))
            .map(|m| m["source"].clone())
    };
    assert_eq!(source("before Friday"), Some(json!("owner")));
    assert_eq!(
        source("without asking"),
        Some(json!("agent")),
        "a quote the owner never said is only a guess"
    );

    // Not offered until accepted; then offered, read, counted, and rolled back.
    let hear = |d: &Desk| {
        d.brain.seen().iter().rev().find(|s| !s.system.contains("look back")).expect("a turn").system.clone()
    };
    let s = d.say(&conv, "Next").await;
    d.until(&text(&s, "run_id"), "done").await;
    assert!(!hear(&d).contains("gst-check"));
    let sid = id(&skill);
    let edited = d
        .ok(
            "skills.accept",
            json!({ "id": sid, "version": 1, "body": "1. Open each.\n2. Compare.\n3. Tell me." }),
        )
        .await;
    assert!(edited["current"]["body"].as_str().is_some_and(|b| b.contains("Tell me")), "{edited:#}");
    let s = d.say(&conv, "Once more").await;
    d.until(&text(&s, "run_id"), "done").await;
    assert!(hear(&d).contains("gst-check"));
    let back = d.ok("skills.rollback", json!({ "id": sid, "version": 1 })).await;
    assert_eq!(back["current"]["version"], 1);
    let md = d.ok("skills.export", json!({ "id": sid })).await;
    let again =
        d.ok("skills.save", json!({ "skill_md": text(&md, "text").replace("gst-check", "gst-copy") })).await;
    assert_eq!(
        (again["name"].as_str(), again["state"].as_str()),
        (Some("gst-copy"), Some("active")),
        "{again:#}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_skill_that_does_not_help_is_pointed_out() {
    let d = Desk::new(Scripted::replying(|_| {
        vec![
            call("skills.read", json!({ "name": "lucky-steps" })),
            call("runs.report", json!({ "blocked": "It did not work" })),
            answer("Stuck."),
        ]
    }))
    .await;
    let s = d
        .ok("skills.save", json!({ "name": "lucky steps", "description": "Try luck", "body": "Hope." }))
        .await;
    assert_eq!(s["state"], "active", "what the owner writes is used at once");
    for n in 0..4 {
        let conv = d.chat().await;
        let m = d.say(&conv, &format!("Try {n}")).await;
        d.until(&text(&m, "run_id"), "blocked").await;
    }
    let s = d.ok("skills.get", json!({ "id": s["id"] })).await;
    assert_eq!((s["uses"].as_u64(), s["helped"].as_u64()), (Some(4), Some(0)));
    assert!(s["flag"].is_string(), "{s:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn copied_notes_stay_private_and_never_become_owner_instructions() {
    use chausar_kernel::{Autonomy, Reach};
    let d = Desk::new(Scripted::echo()).await;
    let a = d.agent("Tutor").await;
    let b = d.agent("Guide").await;
    let input = json!({"agent_id":a,"label":"Studio","text":"Evening lessons begin at six."});
    let op = "memory.copy_private";
    let ws = d.owner().workspace().unwrap().to_owned();
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let by = Actor::Workflow {
            workflow_id: "w".into(),
            run_id: "r".into(),
            step: None,
            reach: Some(Reach { autonomy: level, agents: vec![a.clone()], tools: None, author: None }),
        };
        assert!(d.k.ctx(by, Some(&ws)).call(op, input.clone()).await.is_err());
    }
    let member = d.k.ctx(Actor::Person { device_id: "dev".into(), role: Role::Member }, Some(&ws));
    assert!(member.call(op, input.clone()).await.is_err());
    let agent =
        |id: &str| d.k.ctx(Actor::Agent { agent_id: id.into(), run_id: "run_test".into() }, Some(&ws));
    assert!(agent(&a).call(op, input.clone()).await.is_err());
    for field in ["agent_id", "label", "text"] {
        let mut invalid = input.clone();
        invalid[field] = json!("Bank password is hunter22");
        assert!(d.call(op, invalid).await.is_err(), "{field}");
    }
    let m = d.ok(op, input.clone()).await;
    assert_eq!(m["agent_id"], a);
    assert_eq!(m["origin"]["by"], "copy:Studio");
    assert_eq!(m["source"], "agent");
    assert_eq!(d.ok(op, input).await, m);
    for other in [member, agent(&b)] {
        let visible = other.call("memory.search", json!({"query":"lessons"})).await.unwrap();
        assert!(texts(&visible).is_empty(), "{visible}");
        assert!(other.call("memory.why", json!({"id":m["id"]})).await.is_err());
    }
    let mine = agent(&a).call("memory.search", json!({"query":"lessons"})).await.unwrap();
    assert_eq!(mine[0]["id"], m["id"]);
    d.ok("memory.forget", json!({"id":m["id"]})).await;
    assert!(texts(&d.ok("memory.search", json!({"query":"lessons"})).await).is_empty());
}
