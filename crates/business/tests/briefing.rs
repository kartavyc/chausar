//! The daily briefing: built from records, sent once a day at the owner's time, never late, never
//! in quiet hours, never empty; a model may only shorten it. And watched subjects: a real change,
//! with its source, raised once.
//!
//! `agents.ask` and `web.fetch` here are stand-ins registered by this test, answering with the text
//! the test gives them; the real ones live in the agents and connect modules.

use chausar_business::{Business, briefing_send};
use chausar_kernel::testkit::{self, owner};
use chausar_kernel::{Clock, Ctx, Effect, Kernel, Module, Op, Setup};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const DAY: i64 = 86_400_000;
const HOUR: i64 = 3_600_000;
/// 2026-01-05 00:00 in Asia/Kolkata, the workspace's zone.
const MIDNIGHT: i64 = testkit::START - 10 * HOUR;

#[derive(Clone, Default)]
struct Said {
    model: Arc<Mutex<Option<String>>>,
    page: Arc<Mutex<String>>,
    asked: Arc<Mutex<u32>>,
}
struct StandIns(Said);
#[async_trait::async_trait]
impl Module for StandIns {
    fn name(&self) -> &'static str {
        "standins"
    }
    fn register(&self, s: &mut Setup) {
        s.provide(Arc::new(chausar_kernel::kernel::LeadAskReady(|_, _| Ok(()))));
        let said = self.0.clone();
        s.ops.add(Op::read("agents.ask", "Ask an agent"), move |_c: Ctx, _i: Value| {
            let said = said.clone();
            async move {
                *said.asked.lock().unwrap() += 1;
                let t = said.model.lock().unwrap().clone();
                Ok(json!({ "text": t.unwrap_or_default() }))
            }
        });
        let said = self.0.clone();
        s.ops.add(Op::new(Effect::Fetch, "web.fetch", "Read a web page"), move |_c: Ctx, i: Value| {
            let said = said.clone();
            async move {
                let text = said.page.lock().unwrap().clone();
                Ok(json!({ "url": i["url"], "title": "Prices", "text": text, "untrusted": true }))
            }
        });
    }
}

async fn engine(with_model: bool) -> (Kernel, Ctx, Said) {
    let said = Said::default();
    let mut m: Vec<Box<dyn Module>> = vec![Box::new(Business)];
    if with_model {
        m.push(Box::new(StandIns(said.clone())));
    }
    let k = testkit::kernel(m).await;
    let c = owner(&k);
    (k, c, said)
}
async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}
async fn customer(c: &Ctx, name: &str) -> String {
    call(c, "objects.create", json!({"type": "customer", "fields": {"name": name}})).await["id"]
        .as_str()
        .unwrap()
        .to_string()
}
/// An invoice for 2,950 rupees, due today (issued a week ago, seven days to pay).
async fn due_today(c: &Ctx) -> String {
    let cu = customer(c, "Asha Rao").await;
    let d = call(
        c,
        "money.invoice_create",
        json!({"customer": cu, "lines": [{"description": "Logo", "unit_minor": 295_000}]}),
    )
    .await;
    call(c, "money.invoice_issue", json!({"id": d["id"], "issue_date": "2025-12-29"})).await;
    d["id"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn an_empty_day_says_so_in_one_line() {
    let (_k, c, _) = engine(false).await;
    let b = call(&c, "briefings.today", json!({})).await;
    assert_eq!(b["empty"], true);
    assert_eq!(b["lines"], json!(["Nothing is planned, due or waiting today."]));
    assert!(b["summary"].is_null());
}

#[tokio::test]
async fn figures_come_from_records_and_link_to_them() {
    let (_k, c, _) = engine(false).await;
    let inv = due_today(&c).await;
    let starts = testkit::START + 3 * HOUR;
    call(
        &c,
        "objects.create",
        json!({"type": "appointment", "fields": {"title": "Fitting with Meera", "starts_at": starts}}),
    )
    .await;
    let b = call(&c, "briefings.today", json!({})).await;
    assert_eq!(b["empty"], false);
    assert_eq!(b["due"]["INR"]["minor"], 295_000);
    assert_eq!(b["due"]["INR"]["ids"], json!([inv]), "the figure names its records");
    let lines: Vec<String> = serde_json::from_value(b["lines"].clone()).unwrap();
    assert!(lines.contains(&"1 appointment today: Fitting with Meera.".to_string()), "{lines:?}");
    assert!(lines.contains(&"1 invoice due today, ₹2,950 in all.".to_string()), "{lines:?}");
    assert!(b["summary"].is_null(), "no AI connected: the briefing is complete without it");
}

#[tokio::test]
async fn since_the_owner_last_looked() {
    let (k, c, _) = engine(false).await;
    let inv = due_today(&c).await;
    let looked = k.now();
    k.clock().advance(HOUR);
    let p = call(&c, "money.payment_record", json!({"invoice": inv, "amount_minor": 100_000})).await;
    let h = call(&c, "briefings.home", json!({"since": looked})).await;
    assert_eq!(h["kind"], "today");
    assert_eq!(h["since"]["received"]["INR"]["minor"], 100_000);
    assert_eq!(h["since"]["received"]["INR"]["ids"], json!([p["id"]]));
    assert_eq!(h["lines"][0], "Since you last looked: ₹1,000 received.");
    // In the evening, Home shows the end of the day.
    k.clock().advance(9 * HOUR);
    assert_eq!(call(&c, "briefings.home", json!({})).await["kind"], "end_of_day");
}

#[tokio::test]
async fn a_model_may_only_shorten_and_keep_the_figures() {
    let (_k, c, said) = engine(true).await;
    due_today(&c).await;
    *said.model.lock().unwrap() = Some("₹3,000 due today.".into());
    let b = call(&c, "briefings.today", json!({})).await;
    assert!(b["summary"].is_null(), "a rounded figure is thrown away: {}", b["summary"]);
    *said.model.lock().unwrap() = Some("One invoice, ₹2,950, due today.".into());
    let b = call(&c, "briefings.today", json!({})).await;
    assert_eq!(b["summary"], "One invoice, ₹2,950, due today.");
    let asked = *said.asked.lock().unwrap();
    call(&c, "briefings.today", json!({})).await;
    assert_eq!(*said.asked.lock().unwrap(), asked, "not asked again while the facts are the same");
}

#[tokio::test]
async fn an_agent_reading_the_briefing_cannot_cache_a_request_acknowledgement() {
    let (k, c, said) = engine(true).await;
    due_today(&c).await;
    *said.model.lock().unwrap() = Some("Asked.".into());
    let reader = testkit::agent(&k, "agt_reader");
    let b = call(&reader, "briefings.today", json!({})).await;
    assert_eq!(b["due"]["INR"]["minor"], 295_000);
    assert!(b["summary"].is_null());
    assert_eq!(*said.asked.lock().unwrap(), 0);
}

fn tick(k: &Kernel, at: i64) -> i64 {
    let ws = testkit::first_workspace(k);
    k.db().write(|tx| briefing_send::tick(tx, &ws, at)).unwrap()
}
async fn notices(c: &Ctx) -> Vec<Value> {
    call(c, "briefings.notices", json!({})).await.as_array().unwrap().clone()
}

#[tokio::test]
async fn once_a_day_at_the_chosen_time_however_often_it_starts() {
    let home = testkit::temp_home();
    let clock = Clock::manual(MIDNIGHT + 7 * HOUR);
    let k = testkit::open(home.clone(), clock.clone(), vec![Box::new(Business)]);
    k.start().await.unwrap();
    let c = owner(&k);
    due_today(&c).await;
    assert_eq!(tick(&k, MIDNIGHT + 7 * HOUR), MIDNIGHT + 8 * HOUR, "next look at eight");
    assert!(notices(&c).await.is_empty(), "not before its time");
    tick(&k, MIDNIGHT + 8 * HOUR + 5 * 60_000);
    let n = notices(&c).await;
    assert_eq!(n.len(), 1);
    assert_eq!(n[0]["summary"], "₹2,950 due today.", "counts and money, never a name");
    tick(&k, MIDNIGHT + 8 * HOUR + 10 * 60_000);
    k.shutdown().await;
    // The engine starts again the same morning.
    clock.advance(2 * HOUR);
    let k = testkit::open(home, clock, vec![Box::new(Business)]);
    k.start().await.unwrap();
    let c = owner(&k);
    tick(&k, MIDNIGHT + 9 * HOUR);
    let n = notices(&c).await;
    assert_eq!(n.len(), 1, "still one");
    call(&c, "briefings.notice_shown", json!({"id": n[0]["id"]})).await;
    assert!(notices(&c).await.is_empty(), "shown once, on whichever screen was first");
    assert_eq!(call(&c, "briefings.notice_shown", json!({"id": n[0]["id"]})).await["shown"], false);
    tick(&k, MIDNIGHT + 10 * HOUR);
    assert!(notices(&c).await.is_empty(), "not again that day");
    let rows: i64 = k
        .db()
        .read(
            |c| Ok(c.query_row("SELECT count(*) FROM briefing_sends WHERE kind='today'", [], |r| r.get(0))?),
        )
        .unwrap();
    assert_eq!(rows, 1);
    k.shutdown().await;
}

#[tokio::test]
async fn a_day_missed_while_off_is_not_made_up_and_nothing_is_not_sent() {
    let (k, c, _) = engine(false).await;
    // Nothing to say: nothing is sent.
    tick(&k, MIDNIGHT + 8 * HOUR + 60_000);
    assert!(notices(&c).await.is_empty());
    due_today(&c).await;
    // The computer was off from seven until after midnight: the next day's briefing is not sent
    // at midnight, and the missed one is not sent at all.
    tick(&k, MIDNIGHT + DAY + 5 * 60_000);
    assert!(notices(&c).await.is_empty(), "not at midnight");
    let next = tick(&k, MIDNIGHT + DAY + 12 * HOUR);
    assert!(notices(&c).await.is_empty(), "four hours late is missed");
    assert_eq!(next, MIDNIGHT + 2 * DAY + 8 * HOUR);
    let states: Vec<String> = k
        .db()
        .read(|c| {
            let mut q = c.prepare("SELECT state FROM briefing_sends ORDER BY day")?;
            Ok(q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
        })
        .unwrap();
    assert_eq!(states, ["nothing", "missed"]);
}

#[tokio::test]
async fn quiet_hours_and_settings() {
    // Early in the day: at ten the engine's own job could write the morning one before this test looks.
    let said = Said::default();
    let k = testkit::open(
        testkit::temp_home(),
        Clock::manual(MIDNIGHT + 5 * HOUR),
        vec![Box::new(Business), Box::new(StandIns(said.clone()))],
    );
    k.start().await.unwrap();
    let c = owner(&k);
    due_today(&c).await;
    let s = call(&c, "briefings.settings", json!({})).await;
    assert_eq!(
        (s["morning"].clone(), s["evening"].clone()),
        (json!(true), json!(false)),
        "morning on, evening off"
    );
    assert_eq!(s["timezone"], "Asia/Kolkata");
    let e = c
        .call(
            "briefings.settings_save",
            json!({"morning": true, "morning_at": "8am", "evening": true, "evening_at": "18:00", "quiet_from": "07:00", "quiet_to": "09:00"}),
        )
        .await
        .unwrap_err();
    assert_eq!(e.message, "The morning time needs to be a time like 08:00.");
    call(
        &c,
        "briefings.settings_save",
        json!({"morning": true, "morning_at": "08:00", "evening": true, "evening_at": "18:00", "quiet_from": "07:00", "quiet_to": "09:00"}),
    )
    .await;
    let next = tick(&k, MIDNIGHT + 8 * HOUR + 60_000);
    assert_eq!(next, MIDNIGHT + 9 * HOUR, "held until the quiet hours end");
    assert!(notices(&c).await.is_empty());
    tick(&k, MIDNIGHT + 9 * HOUR);
    assert_eq!(notices(&c).await.len(), 1);
    // The evening one, when switched on, is about tomorrow.
    call(&c, "objects.create", json!({"type": "appointment", "fields": {"title": "Fitting", "starts_at": MIDNIGHT + DAY + 11 * HOUR}})).await;
    tick(&k, MIDNIGHT + 18 * HOUR + 60_000);
    let n = notices(&c).await;
    assert_eq!(n.len(), 2, "{n:?}");
    assert_eq!(n[1]["kind"], "end_of_day");
    assert_eq!(n[1]["summary"], "1 appointment tomorrow.");
    assert_eq!(*said.asked.lock().unwrap(), 0, "both scheduled notices use local facts");
}

#[tokio::test]
async fn a_watched_page_raises_a_real_change_once_with_its_source() {
    let (k, c, said) = engine(true).await;
    *said.page.lock().unwrap() =
        "Blouse stitching from 800 rupees a piece\nOpen every day of the week\n12 January 2026".into();
    let w = call(&c, "watches.save", json!({"subject": "Sharma Tailors prices", "kind": "page", "url": "https://sharma-tailors.example/prices"})).await;
    let id = w["id"].as_str().unwrap();
    assert_eq!(w["tool"], "web.fetch");
    let first = call(&c, "watches.look", json!({"id": id})).await;
    assert_eq!(first["raised"], false, "the first look only remembers");
    // At most once a day.
    *said.page.lock().unwrap() =
        "Blouse stitching from 650 rupees a piece\nOpen every day of the week".into();
    assert_eq!(call(&c, "watches.look", json!({"id": id})).await["raised"], false);
    k.clock().advance(DAY);
    // A date that moved is not a change; new wording is.
    let r = call(&c, "watches.look", json!({"id": id})).await;
    assert_eq!(r["raised"], true);
    let i = call(&c, "insights.list", json!({})).await;
    let i = i.as_array().unwrap().iter().find(|x| x["kind"] == "watch_change").unwrap().clone();
    assert!(
        i["body"].as_str().unwrap().contains("https://sharma-tailors.example/prices"),
        "names its source"
    );
    assert!(i["body"].as_str().unwrap().contains("650"), "{}", i["body"]);
    let brief = i["suggestion"]["input"]["brief"].as_str().unwrap();
    assert!(brief.contains("<outside source=\"https://sharma-tailors.example/prices\">"), "{brief}");
    assert_eq!(i["suggestion"]["op"], "tasks.create");
    call(&c, "insights.dismiss", json!({"id": i["id"]})).await;
    // The same page again the next day: nothing new.
    k.clock().advance(DAY);
    assert_eq!(call(&c, "watches.look", json!({"id": id})).await["raised"], false);
    // Only a date changes: quiet.
    *said.page.lock().unwrap() =
        "Blouse stitching from 650 rupees a piece\nOpen every day of the week\n19 January 2026".into();
    k.clock().advance(DAY);
    assert_eq!(call(&c, "watches.look", json!({"id": id})).await["raised"], false);
    // The price returns to the dismissed value. The second change replaces the first.
    for (old, new) in [(650, 700), (700, 650)] {
        *said.page.lock().unwrap() =
            format!("Blouse stitching from {new} rupees a piece\nOpen every day of the week");
        k.clock().advance(DAY);
        call(&c, "watches.look", json!({"id": id})).await;
        let list = call(&c, "insights.list", json!({})).await;
        let changes: Vec<_> =
            list.as_array().unwrap().iter().filter(|v| v["kind"] == "watch_change").collect();
        assert_eq!(changes.len(), 1);
        assert_ne!(changes[0]["id"], i["id"]);
        let body = changes[0]["body"].as_str().unwrap();
        let (before, after) = body.split_once("Now:").unwrap();
        assert!(before.contains(&old.to_string()) && after.contains(&new.to_string()), "{body}");
    }
    let stale = call(&c, "insights.list", json!({"states":["stale"]})).await;
    assert_eq!(stale.as_array().unwrap().len(), 1);
    // Paused: not looked at.
    call(&c, "watches.pause", json!({"id": id})).await;
    *said.page.lock().unwrap() = "Closed for good".into();
    k.clock().advance(DAY);
    assert_eq!(call(&c, "watches.look", json!({"id": id})).await["raised"], false);
}

#[tokio::test]
async fn a_market_needs_a_search_service_with_an_allowance() {
    let (_k, c, _) = engine(true).await;
    let e = c
        .call(
            "watches.save",
            json!({"subject": "Saree prices in Pune", "kind": "market", "query": "saree prices Pune"}),
        )
        .await
        .unwrap_err();
    assert!(e.message.contains("search service"), "{e:?}");
    assert!(e.recovery.unwrap().contains("allowance"));
    // An agent cannot set one up.
    let agent = testkit::agent(&_k, "agt_x");
    assert!(
        agent
            .call("watches.save", json!({"subject": "x", "kind": "page", "url": "https://example.test/"}))
            .await
            .is_err()
    );
}

struct Search(Arc<Mutex<Vec<Value>>>);

#[async_trait::async_trait]
impl Module for Search {
    fn name(&self) -> &'static str {
        "search"
    }

    fn register(&self, s: &mut Setup) {
        s.ops.add(Op::read("connections.list", "List connections"), |_: Ctx, _: Value| async {
            Ok(json!([{"id":"con_sample","state":"ready","connector":"exa"}]))
        });
        s.ops.add(Op::read("connections.allowance", "Check allowance"), |_: Ctx, _: Value| async {
            Ok(json!({"priced":false}))
        });
        let results = self.0.clone();
        s.ops.add(Op::new(Effect::Fetch, "exa.search", "Look up prices"), move |_: Ctx, _: Value| {
            let results = results.lock().unwrap().clone();
            async move { Ok(json!({"results":results})) }
        });
    }
}

#[tokio::test]
async fn search_removals_retire_the_notice_and_a_returning_result_is_new() {
    let results = Arc::new(Mutex::new(Vec::new()));
    // No job runner, so Look now is always the only reader of this fixture.
    let k = testkit::open(
        testkit::temp_home(),
        Clock::manual(testkit::START),
        vec![Box::new(Business), Box::new(Search(results.clone()))],
    );
    let c = owner(&k);
    let w =
        call(&c, "watches.save", json!({"subject":"Sample prices","kind":"market","query":"sample prices"}))
            .await;
    let look = json!({"id":w["id"]});
    assert_eq!(call(&c, "watches.look", look.clone()).await["raised"], false);
    let mut ids = Vec::new();
    for present in [true, false, true] {
        *results.lock().unwrap() = if present {
            vec![json!({"title":"New prices","url":"https://sample.test/prices"})]
        } else {
            vec![]
        };
        k.clock().advance(DAY);
        assert_eq!(call(&c, "watches.look", look.clone()).await["raised"], present);
        let list = call(&c, "insights.list", json!({})).await;
        if present {
            assert_eq!(list.as_array().unwrap().len(), 1);
            ids.push(list[0]["id"].clone());
        } else {
            assert!(list.as_array().unwrap().is_empty());
        }
        k.clock().advance(DAY);
        assert_eq!(call(&c, "watches.look", look.clone()).await["raised"], false);
    }
    assert_ne!(ids[0], ids[1]);
}
