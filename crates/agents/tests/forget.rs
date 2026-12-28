//! Someone asks to be forgotten. Nothing agents kept may still speak of them, and nothing that is
//! being written at that moment may bring them back.
mod common;
use chausar_kernel::testkit::eventually;
use chausar_kernel::{Forget, Kept};
use chausar_providers::ProviderHub;
use chausar_providers::runtime::{Capabilities, Ended, ModelInfo, Runtime, TurnEvent, TurnRequest};
use chausar_providers::testkit::{Scripted, Seen, Step, answer, call, data, say};
use common::*;
use serde_json::{Value, json};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Semaphore;

const NAME: &str = "Riya Quartermaine";
/// What must be nowhere afterwards, in lower case. The last ones never stood beside her name.
const HERS: &[&str] = &[
    "quartermain",
    "riya.q@",
    "98000 00001",
    "9800000001",
    "mother is ill",
    "12 may",
    "two months",
    "lives in goa",
];

fn riya(d: &Desk) -> Forget {
    Forget {
        workspace_id: text(&json!({ "id": d.owner().workspace().expect("one") }), "id"),
        record_id: "per_riya".into(),
        other_ids: vec!["inm_7".into()],
        addresses: vec!["riya.q@example.test".into(), "+919800000001".into(), "9800000001".into()],
        names: vec![NAME.into()],
        ..Default::default()
    }
}
fn forget(d: &Desk) -> Vec<Kept> {
    d.k.forget("owner", &riya(d)).expect("forgets").kept
}
fn hers(text: &str) -> Vec<&'static str> {
    let text = text.to_lowercase();
    HERS.iter().filter(|h| text.contains(**h)).copied().collect()
}
/// Every place in the database that still speaks of her, search indexes included.
fn found(d: &Desk) -> Vec<String> {
    let all = |c: &rusqlite::Connection| {
        let mut q = c.prepare("SELECT name FROM sqlite_master WHERE type='table'")?;
        let tables: Vec<String> = q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        let mut out = vec![];
        for t in tables {
            let mut q = c.prepare(&format!("SELECT * FROM \"{t}\""))?;
            let cols: Vec<String> = q.column_names().map(str::to_string).collect();
            let mut rows = q.query([])?;
            while let Some(r) = rows.next()? {
                for (n, col) in cols.iter().enumerate() {
                    let v = match r.get_ref(n)? {
                        rusqlite::types::ValueRef::Text(b) | rusqlite::types::ValueRef::Blob(b) => {
                            String::from_utf8_lossy(b).into_owned()
                        }
                        _ => continue,
                    };
                    for h in hers(&v) {
                        out.push(format!("{t}.{col}: {h} in {}", v.chars().take(300).collect::<String>()));
                    }
                }
            }
        }
        Ok(out)
    };
    d.k.db().read(all).expect("reads everything")
}
fn sql(d: &Desk, sql: &str, args: impl rusqlite::Params) {
    d.k.db().write(|tx| Ok(tx.execute(sql, args)?)).expect("writes");
}
fn one(d: &Desk, sql: &str, arg: &str) -> Option<String> {
    d.k.db().read(|c| Ok(c.query_row(sql, [arg], |r| r.get(0))?)).expect("reads")
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_agents_kept_speaks_of_them_any_more_and_the_rest_is_untouched() {
    let d = Desk::new(Scripted::replying(|s| match s.text() {
        t if t.contains("Write to Riya") => vec![
            say("Looking up Riya Quartermaine."),
            call("fixture.find", json!({ "what": NAME })),
            call("fixture.page", json!({})),
            call(
                "runs.plan",
                json!({ "steps": [{ "text": "Write to riya quartermaine", "state": "active" }] }),
            ),
            call("messages.ask", json!({ "question": "Is Riya Quartermaine still at +91 98000 00001?" })),
            call("fixture.send", json!({ "to": "riya.q@example.test", "text": "The lease" })),
            answer("I have asked to write to RIYA QUARTERMAINE on +91-98000-00001."),
        ],
        t if t.contains("Read a reply") => vec![data(json!({ "summary": "Her mother is ill" }))],
        t if t.contains("Zubin") => {
            vec![call("fixture.find", json!({ "what": "Zubin" })), answer("Zubin likes tea.")]
        }
        _ => vec![answer("All right.")],
    }))
    .await;
    // A record of hers, without her name.
    *d.world.page.lock().expect("page") = r#"{"id":"per_riya","note":"Lives in Goa"}"#.into();
    let (lead, about) = (d.lead().await, json!({ "type": "person", "id": "per_riya" }));
    let other = d.chat().await;
    d.until(&text(&d.say(&other, "What does Zubin like?").await, "run_id"), "done").await;

    let conv = d.chat().await;
    let run = text(
        &d.say(&conv, "Write to Riya Quartermaine, riya.q@example.test or +91 98000 00001").await,
        "run_id",
    );
    d.until(&run, "waiting").await;
    // One message waits its turn.
    let held = d.chat().await;
    d.ok("conversations.pause", json!({ "id": held })).await;
    d.say(&held, "Thank Riya Quartermaine too").await;
    let queued = || one(&d, "SELECT text FROM queued_messages WHERE conversation_id=?", &held);
    assert_eq!(queued().as_deref(), Some("Thank Riya Quartermaine too"));
    sql(
        &d,
        "INSERT INTO message_edits(message_id,text,actor,at) SELECT id,'Ring Riya Quartermaine','owner',1 FROM messages WHERE conversation_id=?",
        [&conv],
    );
    for (c, s) in
        [(&conv, "She wants the lease"), (&other, "Zubin likes tea"), (&held, "Riya Quartermaine rang")]
    {
        sql(&d, "UPDATE conversations SET summary=?, summary_upto=1 WHERE id=?", [s, c.as_str()]);
    }
    // A conversation and a task about her, which never name her.
    let hers_only = json!({ "agent_ids": [lead["id"]], "about": about });
    let hers_only = id(&d.ok("conversations.create", hers_only).await);
    d.until(&text(&d.say(&hers_only, "Her birthday is 12 May").await, "run_id"), "done").await;
    let owed = json!({ "title": "Call about the rent", "brief": "Owes two months", "about": about });
    let owed = id(&d.ok("tasks.create", owed).await);
    let lease = id(&d.ok("tasks.create", json!({ "title": "Send Riya Quartermaine the lease" })).await);
    for m in ["Riya Quartermaine likes mornings", "Zubin likes green tea"] {
        d.ok("memory.save", json!({ "text": m })).await;
    }
    d.ok("memory.save", json!({ "text": "Lives in Goa", "about": about })).await;
    let skill =
        json!({ "name": "rent", "description": "Collect rent", "body": "Call Riya Quartermaine first." });
    let skill = id(&d.ok("skills.save", skill).await);
    let asha = json!({ "name": "Asha", "instructions": "Copy riya.q@example.test on everything." });
    let asha = id(&d.ok("agents.create", asha).await);
    let schema = json!({ "type": "object", "properties": { "summary": { "type": "string" } } });
    let ask = json!({ "prompt": "Read a reply", "context": "My mother is ill", "about": about, "output_schema": schema, "key": "reply:1" });
    let asked = text(&d.ok("agents.ask", ask).await, "run_id");
    // A reply from nobody on record, known only by the message it came in.
    let reply = json!({ "type": "message", "id": "inm_7" });
    // One that failed, and kept the words it could not use.
    let schema =
        json!({ "type": "object", "required": ["sure"], "properties": { "sure": { "type": "boolean" } } });
    let ask = json!({ "prompt": "Read a reply", "about": { "type": "message", "id": "inm_7" }, "output_schema": schema });
    d.owner().call("agents.ask", ask).await.expect_err("no usable answer");
    let failed = "SELECT id FROM runs WHERE state='failed' AND workspace_id=?";
    let failed = one(&d, failed, d.owner().workspace().expect("one")).expect("a failed run");
    let error = r#"{"code":"unavailable","message":"Got: her mother is ill","detail":"mother is ill"}"#;
    sql(&d, "UPDATE runs SET error=? WHERE id=?", [error, failed.as_str()]);
    d.ok("agents.ask", json!({ "prompt": "Read a reply", "context": "My mother is ill", "about": reply }))
        .await;
    assert!(found(&d).len() > 20, "she is all over the place: {:#?}", found(&d));
    assert!(
        !hers(&serde_json::to_string(&d.ok("approvals.list", json!({})).await).expect("text")).is_empty()
    );

    let turns = d.brain.seen().len();
    let kept = forget(&d);
    assert_eq!(found(&d), Vec::<String>::new());
    // Nor in the file itself, where deleted rows can linger.
    let file = std::fs::read(d.k.db().path()).expect("the database");
    assert_eq!(hers(&String::from_utf8_lossy(&file)), Vec::<&str>::new());

    // What was about her is gone, what merely named her stays without her.
    for (op, id) in [("conversations.get", &hers_only), ("tasks.get", &owed)] {
        assert!(d.call(op, json!({ "id": id })).await.is_err(), "{op}");
    }
    assert_eq!(d.ok("tasks.get", json!({ "id": lease })).await["title"], "Send [forgotten] the lease");
    assert_eq!(
        d.ok("skills.get", json!({ "id": skill })).await["current"]["body"],
        "Call [forgotten] first."
    );
    // A summary may speak of her without a word that gives it away, so one that covered her goes whole.
    assert_eq!(one(&d, "SELECT summary FROM conversations WHERE id=?", &conv), None);
    let asha = d.ok("agents.get", json!({ "id": asha })).await;
    assert_eq!(asha["instructions"], "Copy [forgotten] on everything.", "{asha:#}");
    assert!(
        d.said(&conv).await.iter().any(|m| m.contains("Write to [forgotten], [forgotten] or [forgotten]"))
    );
    // That a question was asked and answered is kept, and what it cost. What it said is not.
    let r = d.run(&asked).await;
    assert_eq!(
        (&r["state"], &r["data"], &r["title"]),
        (&json!("done"), &json!({ "forgotten": true }), &json!("[forgotten]"))
    );

    // The letter is never sent, and work goes on from what is left.
    let asks = d.ok("approvals.list", json!({})).await;
    let states: Vec<&str> =
        asks.as_array().into_iter().flatten().filter_map(|a| a["state"].as_str()).collect();
    assert_eq!(states, ["withdrawn"]);
    let question = one(
        &d,
        "SELECT json_extract(body,'$.id') FROM message_parts WHERE json_extract(body,'$.type')='question' LIMIT ?",
        "1",
    );
    d.ok("messages.answer", json!({ "id": question, "answer": "Yes" })).await;
    d.until(&run, "done").await;
    d.ok("conversations.resume", json!({ "id": held })).await;
    let brain = d.brain.clone();
    let sent = move || brain.seen()[turns..].iter().any(|s| s.text().contains("Thank [forgotten] too"));
    eventually("the queue to empty", sent).await;
    for s in &d.brain.seen()[turns..] {
        let all = format!("{} {} {:?}", s.system, s.text(), s.history);
        assert_eq!(hers(&all), Vec::<&str>::new());
        let old = |s: &String| (0..turns).any(|n| *s == format!("scripted_{n}"));
        assert!(!s.session.as_ref().is_some_and(old), "not in a session that knows her: {:?}", s.session);
    }
    assert_eq!(d.world.sent.load(Ordering::SeqCst), 0);
    assert_eq!(found(&d), Vec::<String>::new(), "and nothing came back");

    // Other people are as they were.
    let z = d.said(&other).await.join("\n");
    assert!(z.contains("What does Zubin like?") && z.contains("Zubin likes tea."), "{z}");
    assert_eq!(
        one(&d, "SELECT summary FROM conversations WHERE id=?", &other).as_deref(),
        Some("Zubin likes tea")
    );
    let left = d.ok("memory.list", json!({})).await;
    assert_eq!(
        left.as_array().map(|a| a.iter().map(|m| text(m, "text")).collect()),
        Some(vec!["Zubin likes green tea".to_string()])
    );
    assert!(!d.ok("messages.search", json!({ "query": "Zubin" })).await.to_string().contains("\"hits\":[]"));
    // Every program is told to delete its copy, and the owner what is out of reach.
    let brain = d.brain.clone();
    let started: Vec<usize> = (0..turns).filter(|n| brain.seen()[*n].session.is_none()).collect();
    eventually("the runtimes to forget", || {
        d.clock.advance(1000);
        started.iter().all(|n| brain.forgotten().contains(&format!("scripted_{n}")))
    })
    .await;
    let all: Vec<String> = kept.iter().map(|k| format!("{}: {}", k.what, k.why)).collect();
    assert!(all.iter().any(|k| k.contains("scripted") && k.contains("only it can delete")), "{all:#?}");
    assert_eq!(hers(&all.join("\n")), Vec::<&str>::new());
}

/// A program that does not stop when told to. It says more, uses a tool and hands in its session.
struct Stubborn {
    started: Semaphore,
    go: Semaphore,
    seen: Mutex<Vec<(String, Option<String>)>>,
    late: Mutex<Vec<bool>>,
    forgotten: Mutex<Vec<String>>,
}
#[async_trait::async_trait]
impl Runtime for Stubborn {
    fn capabilities(&self) -> Capabilities {
        Scripted::echo().capabilities()
    }
    async fn models(&self) -> chausar_kernel::Result<Vec<ModelInfo>> {
        Scripted::echo().models().await
    }
    async fn turn(
        &self,
        req: TurnRequest,
        events: tokio::sync::mpsc::Sender<TurnEvent>,
    ) -> chausar_kernel::Result<Ended> {
        let words = format!("{:?} {:?} {}", req.input, req.history, req.system);
        let n = {
            let mut s = self.seen.lock().expect("seen");
            s.push((words, req.session.clone()));
            s.len()
        };
        let session = Some(format!("stubborn_{n}"));
        let send = |e| async { events.send(e).await.expect("listens") };
        if n > 1 {
            send(TurnEvent::Started { session: session.clone(), model: None }).await;
            return Ok(Ended { session, text: "Carried on.".into(), ..Default::default() });
        }
        send(TurnEvent::TextDelta { item: "a".into(), text: "Dear Riya Quart".into() }).await;
        self.started.add_permits(1);
        self.go.acquire().await.expect("told to go").forget();
        for (item, text) in
            [("a", "Dear Riya Quartermaine, the lease is ready."), ("b", "Sent to riya.q@example.test")]
        {
            send(TurnEvent::Text { item: item.into(), text: text.into(), last: false }).await;
        }
        let r = req.tools.call("fixture.note", json!({ "text": "Riya Quartermaine has her lease" })).await;
        self.late.lock().expect("late").push(r.is_ok());
        send(TurnEvent::Started { session: session.clone(), model: Some("late".into()) }).await;
        Ok(Ended { session, text: "Riya Quartermaine has her lease.".into(), ..Default::default() })
    }
    async fn forget(&self, session: &str) -> chausar_kernel::Result<bool> {
        self.forgotten.lock().expect("forgotten").push(session.into());
        Ok(true)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_turn_in_progress_starts_again_and_what_the_old_one_still_says_is_not_let_in() {
    let slow = Arc::new(Stubborn {
        started: Semaphore::new(0),
        go: Semaphore::new(0),
        seen: Mutex::default(),
        late: Mutex::default(),
        forgotten: Mutex::default(),
    });
    let hub = ProviderHub::empty();
    hub.add("stubborn", "Stubborn", slow.clone());
    let d = Desk::on(hub, Scripted::echo()).await;
    let conv = d.chat().await;
    let run = text(&d.say(&conv, "Write to Riya Quartermaine").await, "run_id");
    slow.started.acquire().await.expect("starts").forget();
    // What was saved while it was being said ends in the middle of her name.
    let half = || {
        let sql = "SELECT count(*) FROM message_parts WHERE body LIKE '%Dear Riya%'";
        d.k.db().read(|c| Ok(c.query_row(sql, [], |r| r.get::<_, i64>(0))?)).expect("reads")
    };
    eventually("the first words", || half() == 1).await;

    forget(&d);
    assert_eq!((found(&d), half()), (vec![], 0));
    slow.go.add_permits(1);
    let r = d.until(&run, "done").await;
    assert_eq!(r["result"], "Carried on.");
    assert_eq!(
        (slow.late.lock().expect("late").clone(), d.world.noted.load(Ordering::SeqCst)),
        (vec![false], 0)
    );
    assert_eq!(found(&d), Vec::<String>::new(), "nothing came back");
    let seen = slow.seen.lock().expect("seen").clone();
    assert_eq!(seen.len(), 2);
    assert!(hers(&seen[1].0).is_empty() && seen[1].0.contains("Write to [forgotten]"), "{}", seen[1].0);
    assert!(seen[1].0.contains("Someone was forgotten while you were working"), "{}", seen[1].0);
    assert!(seen[1].0.contains("Dear [forgotten]…") && !seen[1].0.contains("Riya"), "{}", seen[1].0);
    assert_eq!(seen[1].1, None, "not in the session that knows her");
    // Not while the conversation is busy: then a little later.
    let gone = slow.clone();
    eventually("the late session to be deleted", || {
        d.clock.advance(1000);
        gone.forgotten.lock().expect("f").contains(&"stubborn_1".into())
    })
    .await;
    assert!(!slow.forgotten.lock().expect("f").contains(&"stubborn_2".into()), "and only that one");
}

/// A model that takes its time over anything that is not a turn, so that someone can be forgotten
/// while it thinks about them.
fn slow_thinker(about: &'static str, says: fn() -> Vec<Step>) -> Arc<Scripted> {
    Scripted::replying(move |s: &Seen| {
        if !s.system.contains(about) {
            return vec![answer(
                "Riya Quartermaine has the lease now, signed and sent back to the office today.",
            )];
        }
        if hers(&s.text()).is_empty() { vec![answer("nothing"), answer("")] } else { says() }
    })
}
async fn thinks(d: &Desk, about: &str, times: usize) {
    let (brain, about) = (d.brain.clone(), about.to_string());
    eventually("it to think", move || {
        brain.seen().iter().filter(|s| s.system.contains(&about)).count() >= times
    })
    .await;
}
fn slowly(v: Value) -> Vec<Step> {
    vec![Step::Pause(Duration::from_millis(400)), data(v)]
}

#[tokio::test(flavor = "multi_thread")]
async fn a_summary_being_written_is_dropped() {
    const SYSTEM: &str = "You keep the memory of a long conversation";
    let d = Desk::new(slow_thinker(SYSTEM, || {
        vec![Step::Pause(Duration::from_millis(400)), answer("Riya Quartermaine wants the lease")]
    }))
    .await;
    d.brain.can(Capabilities { compact: false, ..d.brain.capabilities() });
    let conv = d.chat().await;
    let long = format!("Riya Quartermaine wrote: {}", "the lease is fine by me ".repeat(3000));
    for t in [long.as_str(), "And now?"] {
        d.until(&text(&d.say(&conv, t).await, "run_id"), "done").await;
    }
    d.ok("conversations.compact", json!({ "id": conv })).await;
    let run = text(&d.say(&conv, "Go on").await, "run_id");
    thinks(&d, SYSTEM, 1).await;
    forget(&d);
    d.until(&run, "done").await;
    let s = one(&d, "SELECT summary FROM conversations WHERE id=?", &conv);
    assert_eq!(s, None, "the summary was made from what she is no longer in");
}

#[tokio::test(flavor = "multi_thread")]
async fn work_being_checked_is_checked_again_without_them() {
    const SYSTEM: &str = "You check finished work";
    let d = Desk::new(Scripted::replying(|s| {
        if !s.system.contains(SYSTEM) {
            return vec![answer("Riya Quartermaine has the lease.")];
        }
        let says = if hers(&s.text()).is_empty() { "It was sent." } else { "Riya Quartermaine has it." };
        slowly(json!({ "findings": [{ "number": 1, "met": true, "evidence": says }] }))
    }))
    .await;
    let lead = d.lead().await;
    let ask =
        json!({ "title": "Send the lease", "criteria": ["The lease was sent"], "agent_id": lead["id"] });
    let task = id(&d.ok("tasks.create", ask).await);
    thinks(&d, SYSTEM, 1).await;
    forget(&d);
    let run = text(&d.ok("tasks.get", json!({ "id": task })).await, "run_id");
    let r = d.until(&run, "done").await;
    assert_eq!(r["report"]["findings"][0]["evidence"], "It was sent.", "{r:#}");
    assert_eq!(found(&d), Vec::<String>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_learned_from_words_that_are_gone() {
    let d = Desk::new(Scripted::replying(|s| {
        let learns = s.system.contains("You look back at finished work");
        if !learns {
            return vec![answer("Riya Quartermaine has the lease.")];
        }
        let says = if hers(&s.text()).is_empty() { "Leases go out on Mondays" } else { "Riya Quartermaine prefers Mondays" };
        slowly(json!({ "memories": [{ "text": says, "kind": "fact", "subject": null, "quote": null }], "skill": null }))
    }))
    .await;
    let agent = d.review_agent().await;
    d.allow_reviews(&agent, 10, false).await;
    let conv = d.chat().await;
    let long = "Please send Riya Quartermaine the lease on Monday morning and tell me when she has signed it and returned it";
    d.until(&text(&d.say(&conv, long).await, "run_id"), "done").await;
    d.clock.advance(11 * 60_000);
    let brain = d.brain.clone();
    eventually("it to learn", move || brain.seen().len() >= 2).await;
    forget(&d);
    let learned = || {
        d.k.db()
            .read(|c| {
                Ok(c.query_row("SELECT coalesce(group_concat(text),'') FROM memories", [], |r| {
                    r.get::<_, String>(0)
                })?)
            })
            .expect("reads")
    };
    eventually("it to look again", || !learned().is_empty()).await;
    assert_eq!(learned(), "Leases go out on Mondays");
    let reviews: Vec<_> = d
        .brain
        .seen()
        .into_iter()
        .filter(|s| s.system.contains("You look back at finished work"))
        .map(|s| s.text())
        .collect();
    assert_eq!(reviews.len(), 2);
    assert!(!hers(&reviews[0]).is_empty());
    assert!(hers(&reviews[1]).is_empty());
    assert!(reviews[1].contains("lease on Monday"));
    assert_eq!(found(&d), Vec::<String>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn messages_with_only_a_first_name_are_pointed_out_and_not_changed() {
    let d = Desk::new(Scripted::new([vec![answer("All right.")]].concat())).await;
    let conv = d.chat().await;
    d.until(&text(&d.say(&conv, "Lunch with Riya on Friday").await, "run_id"), "done").await;
    let kept = forget(&d);
    let k = kept
        .iter()
        .find(|k| k.what.contains("only one of their names"))
        .unwrap_or_else(|| panic!("{kept:#?}"));
    assert!(k.what.starts_with("1 message ") && !k.what.contains("Riya"), "{k:?}");
    assert!(d.said(&conv).await.contains(&"owner: Lunch with Riya on Friday".to_string()));
}
