//! Watching what Chausar keeps itself (a record, a date) and what the computer says by itself
//! (`notices.list`): a change told once with before and after; stopping takes it back; requests are
//! one notice each, several at once one notice, and an answered one is no longer listed.
//!
//! `test.send` and `sites.list` are stand-ins registered by this test: an outward step an agent must
//! ask for, and the websites a person may see (the content module's, which is not started here).

use chausar_business::Business;
use chausar_kernel::testkit::{self, owner};
use chausar_kernel::{Code, Ctx, Effect, Kernel, Module, NewEvent, Op, Setup};
use serde_json::{Value, json};

const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;

struct StandIns;
#[async_trait::async_trait]
impl Module for StandIns {
    fn name(&self) -> &'static str {
        "standins"
    }
    fn register(&self, s: &mut Setup) {
        s.ops.add(
            Op::new(Effect::Send, "test.send", "Send a note").input_says("the note"),
            |_c: Ctx, _i: Value| async move { Ok(json!({})) },
        );
        s.ops.add(Op::read("sites.list", "See your websites").ui_only(), |_c: Ctx, _i: Value| async move {
            Ok(json!([]))
        });
    }
}

async fn engine() -> (Kernel, Ctx) {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(StandIns)]).await;
    let c = owner(&k);
    (k, c)
}
async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}
async fn notices(c: &Ctx) -> Vec<Value> {
    call(c, "notices.list", json!({})).await["list"].as_array().unwrap().clone()
}
fn open_watch_insights(list: &Value) -> Vec<Value> {
    list.as_array()
        .unwrap()
        .iter()
        .filter(|i| i["kind"] == "watch_change" && i["state"] == "open")
        .cloned()
        .collect()
}

#[tokio::test]
async fn a_watched_record_tells_each_change_once_with_before_and_after() {
    let (k, c) = engine().await;
    let cu = call(
        &c,
        "objects.create",
        json!({"type": "customer", "fields": {"name": "Meera Iyer", "phone": "+91 90000 11111"}}),
    )
    .await;
    let id = cu["id"].as_str().unwrap();
    let w = call(&c, "watches.save", json!({"subject": "Meera Iyer", "kind": "record", "target": id})).await;
    let wid = w["id"].as_str().unwrap();
    assert_eq!(w["tool"], "records", "no reader, no agent, no allowance");
    assert_eq!(
        call(&c, "watches.look", json!({"id": wid})).await["raised"],
        false,
        "the first look only remembers"
    );

    call(&c, "objects.update", json!({"id": id, "fields": {"phone": "+91 90000 22222"}})).await;
    k.clock().advance(HOUR);
    let r = call(&c, "watches.look", json!({"id": wid})).await;
    assert_eq!(r["raised"], true);
    let found = open_watch_insights(&call(&c, "insights.list", json!({})).await);
    assert_eq!(found.len(), 1);
    let body = found[0]["body"].as_str().unwrap();
    assert!(body.contains("Phone: +919000011111 → +919000022222"), "before and after: {body}");
    assert_eq!(found[0]["title"], "Meera Iyer has changed");
    assert!(notices(&c).await.iter().any(|n| n["kind"] == "watch"), "it is a notice while open");

    // Nothing changed since: told once.
    k.clock().advance(HOUR);
    assert_eq!(call(&c, "watches.look", json!({"id": wid})).await["raised"], false);
    assert_eq!(open_watch_insights(&call(&c, "insights.list", json!({})).await).len(), 1);

    // Asked to stop: what it told is settled, and its notice goes.
    call(&c, "watches.remove", json!({"id": wid})).await;
    assert!(open_watch_insights(&call(&c, "insights.list", json!({})).await).is_empty());
    assert!(!notices(&c).await.iter().any(|n| n["kind"] == "watch"));
    call(&c, "objects.update", json!({"id": id, "fields": {"phone": "+91 90000 33333"}})).await;
    k.clock().advance(HOUR);
    assert_eq!(
        call(&c, "watches.look", json!({"id": wid})).await["raised"],
        false,
        "removed is not looked at"
    );
}

#[tokio::test]
async fn returning_to_a_seen_value_and_repeating_an_edge_are_new_changes() {
    let (_k, c) = engine().await;
    let record = call(&c, "objects.create", json!({"type":"customer","fields":{"name":"Alpha"}})).await;
    let watch =
        call(&c, "watches.save", json!({"subject":"Shop","kind":"record","target":record["id"]})).await;
    let look = json!({"id":watch["id"]});
    assert_eq!(call(&c, "watches.look", look.clone()).await["raised"], false);
    let mut previous = "Alpha";
    let mut ids = Vec::new();
    // The clock stays still. Even the exact same edge can be new.
    for name in ["Beta", "Gamma", "Beta", "Gamma"] {
        call(&c, "objects.update", json!({"id":record["id"],"fields":{"name":name}})).await;
        assert_eq!(call(&c, "watches.look", look.clone()).await["raised"], true);
        assert_eq!(call(&c, "watches.look", look.clone()).await["raised"], false);
        let open = open_watch_insights(&call(&c, "insights.list", json!({})).await);
        assert_eq!(open.len(), 1);
        assert!(open[0]["body"].as_str().unwrap().contains(&format!("{previous} → {name}")));
        assert!(!ids.contains(&open[0]["id"]));
        ids.push(open[0]["id"].clone());
        let notices = notices(&c).await;
        assert_eq!(notices.iter().filter(|n| n["kind"] == "watch").count(), 1);
        let stale = call(&c, "insights.list", json!({"states":["stale"]})).await;
        assert_eq!(
            stale.as_array().unwrap().iter().filter(|i| i["kind"] == "watch_change").count(),
            ids.len() - 1
        );
        previous = name;
    }
}

#[tokio::test]
async fn a_watched_date_says_when_it_moves_and_when_it_comes() {
    let (k, c) = engine().await;
    let p = call(
        &c,
        "objects.create",
        json!({"type": "commitment", "fields": {"title": "Send the fitting photos", "due_on": "2026-01-07"}}),
    )
    .await;
    let id = p["id"].as_str().unwrap();
    let bad =
        c.call("watches.save", json!({"subject": "x", "kind": "due", "target": id, "field": "title"})).await;
    assert_eq!(bad.unwrap_err().code, Code::InvalidInput, "only a date field");
    let w = call(
        &c,
        "watches.save",
        json!({"subject": "Fitting photos", "kind": "due", "target": id, "field": "due_on"}),
    )
    .await;
    let wid = w["id"].as_str().unwrap();
    call(&c, "watches.look", json!({"id": wid})).await;

    call(&c, "objects.update", json!({"id": id, "fields": {"due_on": "2026-01-09"}})).await;
    k.clock().advance(HOUR);
    assert_eq!(call(&c, "watches.look", json!({"id": wid})).await["raised"], true, "moved");
    let i = open_watch_insights(&call(&c, "insights.list", json!({})).await);
    assert!(
        i[0]["body"].as_str().unwrap().contains("Due: 7 January → 9 January"),
        "a day as a person says it: {}",
        i[0]["body"]
    );
    assert!(!i[0]["body"].as_str().unwrap().contains("2026-"), "{}", i[0]["body"]);

    k.clock().advance(5 * DAY);
    assert_eq!(call(&c, "watches.look", json!({"id": wid})).await["raised"], true, "it came");
    let i = open_watch_insights(&call(&c, "insights.list", json!({})).await);
    assert_eq!(i.len(), 1, "the newer change replaces the older");
    assert!(i[0]["body"].as_str().unwrap().contains("Come: No → Yes"), "{}", i[0]["body"]);
}

#[tokio::test]
async fn requests_are_one_notice_each_several_are_one_and_answered_ones_go() {
    let (k, c) = engine().await;
    let agent = testkit::agent(&k, "helper");
    let ask = |n: u32| {
        let agent = agent.clone();
        async move { agent.call("test.send", json!({"note": format!("Note {n}")})).await }
    };
    assert_eq!(ask(1).await.unwrap_err().code, Code::ApprovalRequired);
    let one = notices(&c).await;
    let one: Vec<&Value> = one.iter().filter(|n| n["kind"] == "needs_you").collect();
    assert_eq!(one.len(), 1);
    assert!(one[0]["key"].as_str().unwrap().starts_with("approval:"));
    assert_eq!(one[0]["title"], "This needs you");
    let first = one[0]["things"][0].as_str().unwrap().to_string();

    for n in 2..=4 {
        let _ = ask(n).await;
    }
    let many = notices(&c).await;
    let many: Vec<&Value> = many.iter().filter(|n| n["kind"] == "needs_you").collect();
    assert_eq!(many.len(), 1, "several at once are one notice");
    assert_eq!(many[0]["title"], "4 things need you");
    assert_eq!(many[0]["things"].as_array().unwrap().len(), 4);

    // In Hindi, the same notice in Hindi.
    let hi = call(&c, "notices.list", json!({"language": "hi"})).await;
    let hi = hi["list"].as_array().unwrap().iter().find(|n| n["kind"] == "needs_you").unwrap().clone();
    assert_eq!(hi["title"], "4 चीज़ें आपकी हाँ का इंतज़ार कर रही हैं");

    // Answered: no longer listed, so the screens take its notice back.
    call(&c, "approvals.answer", json!({"id": first, "approve": false, "seen": testkit::seen(&first)})).await;
    let left = notices(&c).await;
    let left: Vec<&Value> = left.iter().filter(|n| n["kind"] == "needs_you").collect();
    assert!(!left[0]["things"].as_array().unwrap().iter().any(|t| t == &json!(first)));
}

#[tokio::test]
async fn quiet_hours_are_said_with_the_list() {
    let (k, c) = engine().await;
    let quiet = json!({"morning": true, "morning_at": "08:00", "evening": false, "evening_at": "18:00", "quiet_from": "00:00", "quiet_to": "23:59"});
    call(&c, "briefings.settings_save", quiet).await;
    assert_eq!(call(&c, "notices.list", json!({})).await["quiet"], true);
    let _ = k;
}

/// The flood notice a website writes when one sender keeps filling its form: one per site and kind,
/// in the workspace's language, opening that site's enquiries; gone after a day.
#[tokio::test]
async fn a_flood_of_enquiries_is_one_notice_and_goes_after_a_day() {
    let (k, c) = engine().await;
    let ws = testkit::first_workspace(&k);
    let say = |kind: &'static str| {
        let ws = ws.clone();
        k.db().write(move |tx| {
            tx.emit(NewEvent::new(
                &ws,
                "sites",
                kind,
                "sit_kaveri",
                json!({"site_id": "sit_kaveri", "note": "One sender"}),
            ))
            .map(|_| ())
        })
    };
    say("busy").unwrap();
    say("busy").unwrap();
    let floods: Vec<Value> = notices(&c).await.into_iter().filter(|n| n["kind"] == "enquiries").collect();
    assert_eq!(floods.len(), 1, "one notice per site and kind: {floods:?}");
    assert_eq!(floods[0]["title"], "Many enquiries came at once");
    assert_eq!(floods[0]["path"], "/?enquiries=sit_kaveri");

    let hi = call(&c, "notices.list", json!({"language": "hi"})).await;
    let hi = hi["list"].as_array().unwrap().iter().find(|n| n["kind"] == "enquiries").cloned().unwrap();
    assert_eq!(hi["title"], "एक साथ बहुत सी पूछताछ आईं");

    // An agent cannot read what the computer would tell the person.
    assert!(testkit::agent(&k, "helper").call("notices.list", json!({})).await.is_err());

    k.clock().advance(DAY + HOUR);
    assert!(!notices(&c).await.iter().any(|n| n["kind"] == "enquiries"), "a day later it is gone");
}
