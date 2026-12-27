//! A chat that waits for a routine gets one card that follows it, while the routine keeps reporting
//! where it always did. Only the provider and one counting operation are stand-ins.
use chausar_agents::Agents;
use chausar_kernel::{Clock, Ctx, Effect, Error, HOUR, Home, Kernel, Module, Op, Setup, testkit};
use chausar_providers::testkit::{Scripted, answer, call as tool, module};
use chausar_workflows::Workflows;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[derive(Default)]
struct Beds {
    broken: AtomicBool,
    counted: AtomicUsize,
}
struct Counter(Arc<Beds>);
impl Module for Counter {
    fn name(&self) -> &'static str {
        "fixture"
    }
    fn register(&self, s: &mut Setup) {
        let beds = self.0.clone();
        s.ops.add(Op::new(Effect::Read, "fixture.count", "Count the beds"), move |_: Ctx, _: Value| {
            let beds = beds.clone();
            async move {
                beds.counted.fetch_add(1, Ordering::SeqCst);
                if beds.broken.load(Ordering::SeqCst) {
                    return Err(Error::invalid("The shed is locked."));
                }
                Ok(json!({ "beds": 6 }))
            }
        });
    }
}

struct Desk {
    k: Kernel,
    c: Ctx,
    clock: Clock,
    model: Arc<Scripted>,
    beds: Arc<Beds>,
}
async fn open(home: Home, clock: Clock, model: Arc<Scripted>, beds: Arc<Beds>) -> Desk {
    let k = testkit::open(
        home,
        clock.clone(),
        vec![
            Box::new(module(model.clone())),
            Box::new(Counter(beds.clone())),
            Box::new(Agents),
            Box::new(Workflows),
        ],
    );
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    Desk { k, c, clock, model, beds }
}
impl Desk {
    async fn new(model: Arc<Scripted>) -> Desk {
        open(testkit::temp_home(), Clock::manual(testkit::START), model, Arc::default()).await
    }
    /// The power goes out and a new engine opens what was on disk.
    async fn crash(self) -> Desk {
        let home = testkit::power_cut(&self.k).home(&self.k).await;
        self.k.shutdown().await;
        open(home, self.clock, self.model, self.beds).await
    }
    async fn ok(&self, op: &str, input: Value) -> Value {
        self.c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
    }
    async fn chat(&self, title: &str) -> String {
        self.ok("conversations.create", json!({ "title": title })).await["id"].as_str().unwrap().into()
    }
    async fn run_in(&self, chat: &str, state: &str) -> Value {
        for _ in 0..500 {
            let runs = self.ok("runs.list", json!({ "conversation_id": chat })).await;
            if let Some(r) = runs.as_array().unwrap().iter().find(|r| r["state"] == state) {
                return r.clone();
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("no {state} work: {}", self.ok("runs.list", json!({ "conversation_id": chat })).await);
    }
    async fn parts(&self, chat: &str) -> Vec<Value> {
        let messages = self.ok("messages.list", json!({ "conversation_id": chat })).await;
        messages
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|m| m["parts"].as_array().cloned().unwrap_or_default())
            .collect()
    }
    /// The one routine card in a chat, as the screen reads it.
    async fn card(&self, chat: &str) -> Value {
        let cards: Vec<Value> = self
            .parts(chat)
            .await
            .into_iter()
            .filter(|p| p["type"] == "card" && p["kind"] == "routine")
            .collect();
        assert_eq!(cards.len(), 1, "one card, updated where it is: {cards:?}");
        self.ok("runs.routine_card", json!({ "id": cards[0]["id"] })).await
    }
    async fn status(&self, chat: &str, wanted: &str) -> Value {
        for _ in 0..500 {
            let card = self.card(chat).await;
            if card["status"] == wanted {
                return card;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("card never {wanted}: {}", self.card(chat).await);
    }
    fn heard(&self) -> String {
        self.model.last().expect("a turn").text()
    }
}
fn wait_for(routine: &Value) -> chausar_providers::testkit::Step {
    tool("runs.wait", json!({ "what": "the count", "routine_id": routine["id"] }))
}

#[tokio::test]
async fn the_waiting_chat_follows_the_routine_and_the_report_stays_where_it_goes() {
    let d = Desk::new(Scripted::new([
        tool("messages.ask", json!({ "question": "Count the greenhouse too?" })),
        answer("Waiting for the count."),
    ]))
    .await;
    let reports = d.chat("Morning reports").await;
    let routine = d
        .ok(
            "routines.save",
            json!({ "title": "Count seedlings", "schedule": { "every": "1h" },
                "do": { "prompt": "Count the seedlings", "conversation_id": reports } }),
        )
        .await;
    d.ok("routines.run_now", json!({ "id": routine["id"] })).await;
    let asked = d.run_in(&reports, "waiting").await;
    let question =
        asked["waiting"][0]["key"].as_str().unwrap().strip_prefix("question:").unwrap().to_string();

    let chat = d.chat("Planting plan").await;
    d.model.then([wait_for(&routine), answer("I will carry on once it has run.")]);
    d.ok("messages.send", json!({ "conversation_id": chat, "text": "Plan beds after the count" })).await;
    let held = d.run_in(&chat, "waiting").await;
    assert_eq!(held["waiting"][0]["kind"], "routine");
    let card = d.card(&chat).await;
    assert!(["held", "running"].contains(&card["status"].as_str().unwrap()), "{card}");

    let d = d.crash().await;
    assert!(["held", "running"].contains(&d.card(&chat).await["status"].as_str().unwrap()));
    d.model.then([answer("Six seedlings.")]).then([answer("Planned for six.")]);
    d.ok("messages.answer", json!({ "id": question, "answer": "Yes" })).await;
    let done = d.status(&chat, "done").await;
    assert_eq!(done["said"], "Six seedlings.");
    assert_eq!(done["title"], "Count seedlings");
    assert_eq!(d.run_in(&chat, "done").await["id"], held["id"], "the same work went on");
    let heard = d.heard();
    assert!(heard.contains("has run") && heard.contains("Six seedlings."), "{heard}");
    assert!(heard.contains("<outside"), "the report is outside text: {heard}");

    let said = |parts: Vec<Value>, words: &str| parts.iter().any(|p| p["text"] == words);
    assert!(said(d.parts(&reports).await, "Six seedlings."));
    assert!(!said(d.parts(&chat).await, "Six seedlings."));
    let after = d.ok("routines.get", json!({ "id": routine["id"] })).await;
    assert_eq!(after["do"]["conversation_id"], reports);
    assert_eq!(after["next_at"], routine["next_at"]);
    let turns = d.model.seen().len();
    let d = d.crash().await;
    assert_eq!(d.status(&chat, "done").await["said"], "Six seedlings.");
    assert_eq!(d.model.seen().len(), turns, "nobody is told twice");
    d.k.shutdown().await;
}

#[tokio::test]
async fn a_scheduled_time_that_fails_after_a_restart_updates_the_same_card() {
    let d = Desk::new(Scripted::new([])).await;
    let routine = d
        .ok("routines.save", json!({ "title": "Open the shed", "schedule": { "every": "1h" }, "do": { "op": "fixture.count" } }))
        .await;
    let chat = d.chat("Tools").await;
    d.model.then([wait_for(&routine), answer("Waiting for the shed.")]);
    d.ok("messages.send", json!({ "conversation_id": chat, "text": "Tell me about the shed" })).await;
    let held = d.run_in(&chat, "waiting").await;
    let card = d.card(&chat).await;
    assert_eq!(card["status"], "waiting");
    assert_eq!(card["next_at"], routine["next_at"]);

    let d = d.crash().await;
    d.beds.broken.store(true, Ordering::SeqCst);
    d.model.then([answer("The shed stayed shut.")]);
    d.clock.advance(HOUR + 1000);
    let failed = d.status(&chat, "failed").await;
    assert!(failed["said"].as_str().unwrap().contains("locked"), "{failed}");
    assert_eq!(d.run_in(&chat, "done").await["id"], held["id"]);
    assert!(d.heard().contains("did not work"), "{}", d.heard());
    d.k.shutdown().await;
}

#[tokio::test]
async fn a_card_closes_when_nothing_is_coming() {
    let d = Desk::new(Scripted::new([])).await;
    let routine = d
        .ok(
            "routines.save",
            json!({ "title": "Water", "schedule": { "every": "1h" }, "do": { "op": "fixture.count" } }),
        )
        .await;
    // Removed before it ran: the work is told, and goes on without it.
    let chat = d.chat("Watering").await;
    d.model.then([wait_for(&routine), answer("Waiting.")]);
    d.ok("messages.send", json!({ "conversation_id": chat, "text": "After the watering" })).await;
    d.run_in(&chat, "waiting").await;
    // Stopped by the person: the card stops waiting, and the routine later wakes nothing.
    let other = d.chat("Elsewhere").await;
    d.model.then([wait_for(&routine), answer("Also waiting.")]);
    d.ok("messages.send", json!({ "conversation_id": other, "text": "Me too" })).await;
    let stopped = d.run_in(&other, "waiting").await;
    d.ok("runs.stop", json!({ "id": stopped["id"] })).await;
    assert_eq!(d.card(&other).await["status"], "closed");

    d.model.then([answer("Carried on without it.")]);
    d.ok("routines.remove", json!({ "id": routine["id"] })).await;
    d.status(&chat, "closed").await;
    d.run_in(&chat, "done").await;
    assert!(d.heard().contains("will not run again"), "{}", d.heard());
    assert_eq!(d.ok("runs.get", json!({ "id": stopped["id"] })).await["state"], "stopped");
    assert_eq!(d.beds.counted.load(Ordering::SeqCst), 0);

    // Another workspace cannot read the card.
    let id = d.parts(&chat).await.into_iter().find(|p| p["kind"] == "routine").unwrap()["id"].clone();
    let orchard = d.ok("workspaces.create", json!({ "name": "Orchard", "kind": "business" })).await;
    let orchard = d.k.ctx(chausar_kernel::Actor::Owner, orchard["id"].as_str());
    assert!(orchard.call("runs.routine_card", json!({ "id": id })).await.is_err());
    d.k.shutdown().await;
}

#[tokio::test]
async fn waiting_tells_nothing_to_work_that_may_not_read_routines_at_any_level() {
    let d = Desk::new(Scripted::new([])).await;
    let routine = d
        .ok("routines.save", json!({ "title": "Private tally", "schedule": { "every": "1h" }, "do": { "op": "fixture.count" } }))
        .await;
    d.ok("routines.run_now", json!({ "id": routine["id"] })).await;
    let lead = d.ok("agents.lead", json!({})).await;
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        d.ok("agents.update", json!({ "id": lead["id"], "autonomy": level, "tools": ["files.*"] })).await;
        let chat = d.chat(level).await;
        d.model.then([wait_for(&routine), answer("I may not.")]);
        d.ok("messages.send", json!({ "conversation_id": chat, "text": "Tell me the tally" })).await;
        d.run_in(&chat, "done").await;
        let refused = d.model.last().unwrap().results.remove(0).unwrap_err().message;
        assert!(refused.contains("may not read"), "{level}: {refused}");
        assert!(d.parts(&chat).await.iter().all(|p| p["kind"] != "routine"), "{level}");
    }
    d.k.shutdown().await;
}

#[tokio::test]
async fn a_routine_cannot_wait_for_itself_and_waiting_again_adds_no_card() {
    let d = Desk::new(Scripted::new([])).await;
    let chat = d.chat("Loop").await;
    let routine = d
        .ok(
            "routines.save",
            json!({ "title": "Count", "schedule": { "every": "1h" }, "do": { "prompt": "Count", "conversation_id": chat } }),
        )
        .await;
    d.model.then([wait_for(&routine), answer("Counted.")]);
    d.ok("routines.run_now", json!({ "id": routine["id"] })).await;
    d.run_in(&chat, "done").await;
    let refused = d.model.last().unwrap().results.remove(0).unwrap_err().message;
    assert!(refused.contains("cannot wait for it"), "{refused}");
    assert!(d.parts(&chat).await.iter().all(|p| p["kind"] != "routine"));

    let other = d.chat("Twice").await;
    d.model.then([wait_for(&routine), wait_for(&routine), answer("Waiting.")]);
    d.ok("messages.send", json!({ "conversation_id": other, "text": "Watch the next count" })).await;
    let held = d.run_in(&other, "waiting").await;
    assert_eq!(held["waiting"].as_array().unwrap().len(), 1);
    // The count that already ran is not taken for the one waited for.
    assert_eq!(d.card(&other).await["status"], "waiting");
    d.k.shutdown().await;
}

#[tokio::test]
async fn a_person_waits_without_starting_work_and_no_agent_can_do_it_for_them() {
    let d = Desk::new(Scripted::new([])).await;
    let routine = d
        .ok("routines.save", json!({ "title": "Open the shed", "schedule": { "every": "1h" }, "do": { "op": "fixture.count" } }))
        .await;
    let chat = d.chat("Tools").await;
    let ask = json!({ "conversation_id": chat, "routine_id": routine["id"] });
    let first = d.ok("conversations.wait_for_routine", ask.clone()).await;
    assert_eq!(first["added"], true);
    let again = d.ok("conversations.wait_for_routine", ask.clone()).await;
    assert_eq!(again, json!({ "card_id": first["card_id"], "added": false }));
    assert_eq!(d.card(&chat).await["status"], "waiting");
    assert_eq!(d.ok("routines.get", json!({ "id": routine["id"] })).await["next_at"], routine["next_at"]);

    let d = d.crash().await;
    d.clock.advance(HOUR + 1000);
    d.status(&chat, "done").await;
    assert_eq!(d.ok("runs.list", json!({ "conversation_id": chat })).await, json!([]));
    assert!(d.model.seen().is_empty(), "no model is asked");
    // Once that time has ended, asking again follows the next one.
    assert_eq!(d.ok("conversations.wait_for_routine", ask.clone()).await["added"], true);

    let lead = d.ok("agents.lead", json!({})).await;
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        d.ok("agents.update", json!({ "id": lead["id"], "autonomy": level })).await;
        let other = d.chat(level).await;
        d.model.then([tool("conversations.wait_for_routine", ask.clone()), answer("I may not.")]);
        d.ok("messages.send", json!({ "conversation_id": other, "text": "Watch the shed for me" })).await;
        d.run_in(&other, "done").await;
        assert!(d.model.last().unwrap().results.remove(0).is_err(), "{level}");
    }
    let cards = d.parts(&chat).await.into_iter().filter(|p| p["kind"] == "routine").count();
    assert_eq!(cards, 2);
    d.k.shutdown().await;
}
