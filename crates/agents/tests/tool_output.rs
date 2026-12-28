//! Read a saved result through the ordinary agent tools. No connector or model.
mod common;
use chausar_agents::toolbox;
use chausar_kernel::Code;
use chausar_providers::testkit::{Scripted, answer, call};
use common::{Desk, id, text};
use serde_json::{Value, json};

fn cursor(value: &Value) -> Value {
    let notice = value.as_str().unwrap().rsplit_once("Read on with runs.output ").unwrap().1;
    serde_json::from_str(notice.strip_suffix(".]").unwrap()).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn only_shortened_results_charge_the_originating_attempt() {
    let mut steps = vec![call("fixture.find", json!({"what":"index"}))];
    steps.extend((0..5).map(|_| call("fixture.page", json!({}))));
    steps.push(answer("Read."));
    let d = Desk::new(Scripted::new(steps)).await;
    let chat = d.chat().await;
    let overhead = serde_json::to_string_pretty(&json!({"text":""})).unwrap().len();
    *d.world.page.lock().unwrap() = "x".repeat(1_000_000 - overhead);
    let run = text(&d.say(&chat, "Read the records").await, "run_id");
    d.until(&run, "done").await;
    let seen = d.brain.last().unwrap();
    let saved = d.ok("runs.calls", json!({"id":run})).await;
    let pages: Vec<_> = saved.as_array().unwrap().iter().filter(|c| c["name"] == "fixture.page").collect();
    assert_eq!(pages.len(), 5);
    for (result, record) in seen.results[1..5].iter().zip(&pages) {
        assert_eq!(cursor(result.as_ref().unwrap())["call_id"], record["id"]);
    }
    assert!(!seen.results[5].as_ref().unwrap().as_str().unwrap().contains("runs.output"));
    let d = d.restart().await;
    // A known call id cannot bypass the limit. The earlier references still work.
    let read = |index: usize| d.owner().read(|db| toolbox::output(db, &run, &id(pages[index]), 16_000, 100));
    assert_eq!(read(4).unwrap_err().code, Code::NotFound);
    assert_eq!(read(0).unwrap()["next_offset"], 16_100);
    assert_eq!(read(3).unwrap()["next_offset"], 16_100);
    d.brain.then([call("fixture.page", json!({})), answer("Read again.")]);
    let later = text(&d.say(&chat, "Read another record").await, "run_id");
    d.until(&later, "done").await;
    assert_eq!(cursor(d.brain.last().unwrap().results[0].as_ref().unwrap())["offset"], 16_000);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_preview_never_splits_an_escape_and_revoking_the_source_blocks_its_tail() {
    let prefix = "{\n  \"noted\": \"";
    let padding = "🧪".repeat(15_999 - prefix.len());
    let d = Desk::new(Scripted::new([
        call("fixture.note", json!({"text":format!("{padding}\"saved tail")})),
        answer("Saved."),
    ]))
    .await;
    let chat = d.chat().await;
    let run = text(&d.say(&chat, "Write the note").await, "run_id");
    d.until(&run, "done").await;
    let seen = d.brain.last().unwrap();
    let first = seen.results[0].as_ref().unwrap();
    let input = cursor(first);
    assert_eq!(input["offset"], 15_999);
    assert!(first.as_str().unwrap().contains(&format!("{padding}\n</outside>")));
    assert_eq!(d.noted(), 1);
    d.brain.then([
        call("runs.output", json!({"call_id":input["call_id"], "offset":16_000})),
        call("runs.output", input.clone()),
        answer("Read the end."),
    ]);
    let read = text(&d.say(&chat, "Read on").await, "run_id");
    d.until(&read, "done").await;
    let seen = d.brain.last().unwrap();
    assert_eq!(seen.results[0].as_ref().unwrap_err().code, Code::InvalidInput);
    let page = seen.results[1].as_ref().unwrap();
    assert_eq!(page["text"], chausar_agents::untrusted("fixture.note", "\\\"saved tail\"\n}"));
    assert!(page["next_offset"].is_null());
    assert_eq!(d.noted(), 1);
    let agent = id(&d.lead().await);
    d.ok("agents.update", json!({"id":agent,"tools":["fixture.find"]})).await;
    d.brain.then([call("runs.output", input), answer("Unavailable.")]);
    let denied = text(&d.say(&chat, "Read again").await, "run_id");
    d.until(&denied, "done").await;
    assert_eq!(d.brain.last().unwrap().results[0].as_ref().unwrap_err().code, Code::NotFound);
    assert_eq!(d.noted(), 1);
}
