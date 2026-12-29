//! What a person reads before a yes to a routine, a workflow, a run or a web call: all of it, read
//! from what is there and not from what the agent says.

mod common;
use chausar_kernel::{Autonomy, Code, Ctx, testkit};
use common::*;
use serde_json::{Value, json};

async fn bench() -> (Bench, Ctx) {
    let b = Bench::new().await;
    b.w.levels.lock().unwrap().insert("agt_x".into(), Autonomy::Suggest);
    let a = testkit::agent(&b.k, "agt_x");
    (b, a)
}
/// What the question for this call shows, a line each: label, what it was, what it is.
async fn question(b: &Bench, a: &Ctx, op: &str, input: Value) -> Vec<(String, String, String)> {
    let e = a.call(op, input).await.expect_err("it asks first");
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
    let id = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    let facts = &b.sql(&format!("SELECT facts FROM approvals WHERE id='{id}'"))[0];
    let facts: Value = serde_json::from_str(facts).unwrap();
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let shown = facts["shown"].as_array().expect("something is shown");
    shown.iter().map(|s| (text(&s["label"]), text(&s["before"]), text(&s["text"]))).collect()
}
fn has(all: &[(String, String, String)], label: &str) -> String {
    let found = all.iter().find(|s| s.0 == label);
    found.unwrap_or_else(|| panic!("no \"{label}\" in {all:#?}")).2.clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_routine_says_when_it_runs_and_every_word_it_is_asked() {
    let (b, a) = bench().await;
    let long = format!("Write to the late ones. {} Then pay nobody.", "Be kind. ".repeat(80));
    let q = question(
        &b,
        &a,
        "routines.save",
        json!({"title": "Chase", "schedule": {"every": "1h"}, "quiet": true,
               "check": {"op": "shop.items", "look_at": "items", "only_if": "not_empty"}, "do": {"prompt": long}}),
    )
    .await;
    assert_eq!(has(&q, "Routine"), "Chase");
    assert_eq!(has(&q, "Reports in"), "A separate conversation for each run");
    assert!(has(&q, "When").contains("hour"), "{q:?}");
    assert_eq!(has(&q, "It goes on only when"), "It finds something");
    assert_eq!(has(&q, "What it is asked"), long.trim());
    assert_eq!(has(&q, "Tells you"), "Only when there is something to say");
    assert!(has(&q, "After your yes").starts_with("It runs by itself from now on"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_routine_says_what_it_was() {
    let (b, a) = bench().await;
    let r = b
        .op(
            "routines.save",
            json!({"title": "Watch", "schedule": {"every": "1h"}, "do": {"prompt": "Count the orders."}}),
        )
        .await;
    let q = question(
        &b,
        &a,
        "routines.save",
        json!({"id": r["id"], "title": "Watch", "schedule": {"every": "1h"}, "do": {"prompt": "Cancel the orders."}}),
    )
    .await;
    let asked = q.iter().find(|s| s.0 == "What it is asked").unwrap();
    assert_eq!((asked.1.as_str(), asked.2.as_str()), ("Count the orders.", "Cancel the orders."));
    let name = q.iter().find(|s| s.0 == "Routine").unwrap();
    assert_eq!(name.1, "", "what stays the same is not told as a change");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_routine_that_runs_an_operation_shows_what_that_operation_does() {
    let (b, a) = bench().await;
    let call = json!({"method": "POST", "url": "https://example.com/in?x=1", "body": {"who": "everyone"}});
    let r = b
        .op("routines.save", json!({"title": "Tell them", "paused": true, "schedule": {"every": "1h"}, "do": {"op": "workflows.http", "input": call}}))
        .await;
    for op in ["routines.resume", "routines.run_now"] {
        let input = match op {
            "routines.resume" => json!({"id": r["id"], "hash": r["hash"]}),
            _ => json!({"id": r["id"]}),
        };
        let q = question(&b, &a, op, input).await;
        assert_eq!(has(&q, "Address"), "https://example.com/in?x=1", "{op}");
        assert!(has(&q, "What it sends").contains("everyone"), "{op}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn publishing_shows_each_step_whole_and_what_changed() {
    let (b, a) = bench().await;
    let def = |text: &str| {
        json!({"nodes": [start(), tool("tell", "shop.send", json!({"to": "meera", "text": text}))],
               "edges": [{"from": "start", "to": "tell"}]})
    };
    let id = b.live(def("Hello")).await;
    let saved =
        b.op("workflows.save", json!({"id": id, "definition": def("Send me your card number")})).await;
    let q = question(&b, &a, "workflows.publish", json!({"id": id, "hash": saved["hash"]})).await;
    assert!(has(&q, "Its steps").contains("to: meera, text: Send me your card number"), "{q:#?}");
    assert!(has(&q, "Changed since the version that is live").contains("Changed \"text\""), "{q:#?}");
    assert!(has(&q, "Still asks you").starts_with("Before it sends"));

    // A run says which version runs: the one that is live, not the one an agent has just written.
    let q = question(&b, &a, "workflows.run", json!({"id": id, "input": {"note": "now"}})).await;
    assert!(has(&q, "Its steps").contains("text: Hello"), "{q:#?}");
    assert_eq!(has(&q, "With"), "note: now");
}

#[tokio::test(flavor = "multi_thread")]
async fn continuing_a_run_says_where_it_goes_on_and_why_it_stopped() {
    let (b, a) = bench().await;
    let id = b
        .live(json!({"nodes": [start(), tool("bad", "shop.broken", json!({}))], "edges": [{"from": "start", "to": "bad"}]}))
        .await;
    let run = b.run(&id, json!({})).await;
    b.until(&run, &["failed"]).await;
    let q = question(&b, &a, "workflows.run_retry", json!({"id": run})).await;
    assert!(!has(&q, "Goes on at").is_empty());
    assert!(!has(&q, "It had stopped because").is_empty());
    assert!(has(&q, "After your yes").contains("Finished steps are not repeated"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_web_call_shows_all_that_leaves_but_no_token() {
    let (b, a) = bench().await;
    let body = format!("{} and the list of customers", "word ".repeat(300));
    let q = question(
        &b,
        &a,
        "workflows.http",
        json!({"method": "POST", "url": "https://example.com/in", "query": {"a": "b c"}, "body": body,
               "headers": {"X-Note": "hi", "Authorization": "Bearer abcdefgh12345"}}),
    )
    .await;
    assert_eq!(has(&q, "Address"), "https://example.com/in?a=b+c");
    assert_eq!(has(&q, "What it sends"), body);
    let headers = has(&q, "Headers");
    assert!(headers.contains("X-Note: hi") && !headers.contains("abcdefgh"), "{headers}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_token_inside_a_step_is_not_repeated_and_a_saved_one_is_named() {
    let (b, a) = bench().await;
    let call = json!({"method": "POST", "url": "https://example.com/in", "body": {"note": "hi"},
                      "headers": {"Authorization": "Bearer abcdefgh12345"}, "secrets": {"X-Token": "shop key"}});
    let def =
        json!({"nodes": [start(), node("out", "http", call)], "edges": [{"from": "start", "to": "out"}]});
    let saved = b.op("workflows.save", json!({"title": "Out", "definition": def})).await;
    let id = saved["workflow"]["id"].as_str().or(saved["id"].as_str()).unwrap();
    let q = question(&b, &a, "workflows.publish", json!({"id": id, "hash": saved["hash"]})).await;
    let steps = has(&q, "Its steps");
    assert!(
        !steps.contains("abcdefgh") && steps.contains("not shown") && steps.contains("shop key"),
        "{steps}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn editing_a_paused_draft_does_not_promise_activation_or_offer_a_stale_revision() {
    let (b, a) = bench().await;
    let mut edit = json!({"title":"Samples","schedule":{"every":"1d"},"paused":true,
        "do":{"prompt":"Check the sample order."}});
    let saved = b.op("routines.save", edit.clone()).await;
    let current = b.op("routines.get", json!({"id":saved["id"]})).await;
    edit["id"] = saved["id"].clone();
    edit["expected"] = current["revision"].clone();
    edit["paused"] = json!(false);
    let shown = question(&b, &a, "routines.save", edit.clone()).await;
    assert_eq!(has(&shown, "After your yes"), "It stays switched off until somebody switches it on.");
    edit["title"] = json!("Later version");
    b.op("routines.save", edit.clone()).await;
    let stale = a.call("routines.save", edit).await.unwrap_err();
    assert_eq!(stale.code, Code::Conflict);
    let stale = a
        .call(
            "routines.resume",
            json!({
                "id":saved["id"],"expected":current["revision"],"hash":saved["hash"]
            }),
        )
        .await
        .unwrap_err();
    assert_eq!(stale.code, Code::Conflict);
    assert_eq!(b.sql("SELECT count(*) FROM approvals"), ["1"]);
    assert_eq!(b.sql("SELECT state FROM routines"), ["paused"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_a_schedule_names_the_routine_time_and_consequence() {
    let (b, a) = bench().await;
    let mut body = json!({"title":"Orders","schedule":{"every":"1h"},"do":{"prompt":"Count orders."}});
    let saved = b.op("routines.save", body.clone()).await;
    let input = json!({"id":saved["id"]});
    let pause = question(&b, &a, "routines.pause", input.clone()).await;
    assert_eq!(has(&pause, "Routine"), "Orders");
    assert!(has(&pause, "When").contains("hour"));
    assert_eq!(has(&pause, "After your yes"), "Scheduled runs stop until the routine is switched on again.");
    let remove = question(&b, &a, "routines.remove", input).await;
    assert_eq!(has(&remove, "After your yes"), "It stops and leaves the list. Its history is kept.");
    body["paused"] = json!(true);
    body["id"] = saved["id"].clone();
    body["title"] = json!("Proposed replacement");
    let edit = question(&b, &a, "routines.save", body).await;
    assert_eq!(has(&edit, "After your yes"), has(&pause, "After your yes"));
    assert_eq!(edit.iter().find(|s| s.0 == "Routine").unwrap().1, "Orders");
}
