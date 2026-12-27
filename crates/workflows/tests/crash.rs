//! Pull the plug after every single event of a mixed workflow, start again, and prove that nothing
//! was done twice and nothing was left out.

mod common;
use chausar_kernel::{Kernel, testkit};
use common::*;
use futures::StreamExt;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::Ordering::SeqCst;
use std::time::{Duration, Instant};

/// Reads, a loop with messages and notes, a branch, two parallel paths with a join, a model, a
/// workflow inside, and a question.
async fn mixed(b: &Bench) -> String {
    b.allow(&["shop.send"]);
    let inner = b
        .live(json!({"inputs": [{"id": "to"}], "nodes": [start(), tool("bye", "shop.send", json!({"to": "{{ trigger.to }}", "text": "bye"})), node("end", "end", json!({"result": "{{ nodes.bye.output.id }}"}))], "edges": lines("start>bye, bye>end")}))
        .await;
    b.live(json!({
        "nodes": [start(), tool("items", "shop.items", json!({"count": 2})),
            node("each", "each", json!({"items": "{{ nodes.items.output.items }}", "concurrency": 2})),
            tool("hello", "shop.send", json!({"to": "{{ item.name }}", "text": "hello"})),
            tool("note", "shop.note", json!({"text": "{{ item.name }}"})),
            node("many", "condition", json!({"rules": [{"value": "{{ nodes.each.output.count }}", "op": "gt", "to": 1}]})),
            node("sort", "model", json!({"prompt": "Say something", "answer": [{"id": "word", "required": true}]})),
            node("sub", "workflow", json!({"workflow_id": inner, "input": {"to": "sam"}})),
            tool("keep", "shop.put", json!({"text": "{{ nodes.sort.output.data.word }} {{ nodes.sub.output }}"})),
            node("ask", "human", json!({"question": "Finish?", "choices": [{"id": "yes", "label": "Yes"}]})),
            tool("last", "shop.send", json!({"to": "owner", "text": "{{ nodes.keep.output.id }}"})),
            node("no", "end", json!({}))],
        "edges": lines("start>items, items>each, each.item>hello, hello>note, each.done>many, many.yes>sort, many.yes>sub, many.no>no, sort>keep, sub>keep, keep>ask, ask.yes>last"),
    }))
    .await
}
const DONE: [&str; 6] = [
    "note item 0",
    "note item 1",
    "send item 0 hello",
    "send item 1 hello",
    "send owner fine msg-sam",
    "send sam bye",
];

/// Do what an owner would do until the run ends: answer the question, and look at the world when
/// Chausar does not know whether something happened.
async fn finish(k: &Kernel, w: &Arc<World>, run: &str) -> Value {
    let o = testkit::owner(k);
    let start = Instant::now();
    loop {
        let v = o.call("workflows.run_get", json!({"id": run})).await.unwrap();
        if matches!(v["state"].as_str(), Some("done" | "failed" | "cancelled")) {
            return v;
        }
        for q in o.call("workflows.questions", json!({})).await.unwrap().as_array().unwrap() {
            let step = o.call("workflows.step_get", json!({"id": q["id"]})).await.unwrap();
            let choice = if step["wait"]["kind"] == "check" {
                let text = format!("note {}", step["input"]["input"]["text"].as_str().unwrap());
                if w.done().contains(&text) { "done" } else { "again" }
            } else {
                "yes"
            };
            let _ = o.call("workflows.answer", json!({"id": q["id"], "choice": choice})).await;
        }
        for r in o.call("receipts.list", json!({"state": "uncertain"})).await.unwrap().as_array().unwrap() {
            let text = format!(
                "send {} {}",
                r["request"]["to"].as_str().unwrap(),
                r["request"]["text"].as_str().unwrap()
            );
            o.call("receipts.settle", json!({"id": r["id"], "happened": w.done().contains(&text)}))
                .await
                .unwrap();
        }
        if start.elapsed() > Duration::from_secs(30) {
            let open: Vec<String> = sql(
                k,
                "SELECT node_id||' '||iter||' '||state||' '||coalesce(wait_kind,'')||' '||coalesce(error,'') FROM workflow_steps",
            );
            let jobs: Vec<String> =
                sql(k, "SELECT kind||' '||state||' '||coalesce(error,'') FROM jobs WHERE state<>'done'");
            panic!("stuck: {open:#?} {jobs:#?}");
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}
fn check(k: &Kernel, w: &World, v: &Value, at: &str) {
    assert_eq!(v["state"], "done", "{at}: {}", v["error"]);
    let done: Vec<String> = w.done().into_iter().filter(|d| !d.starts_with("put")).collect();
    assert_eq!(done, DONE, "{at}");
    assert_eq!(w.asked.lock().unwrap().len(), 1, "{at}: the model was asked once");
    assert_eq!(sql(k, "SELECT text FROM shop_notes WHERE key IS NOT NULL"), ["fine msg-sam"], "{at}");
    assert_eq!(
        sql(
            k,
            "SELECT count(*) FROM (SELECT 1 FROM workflow_steps GROUP BY run_id, node_id, iter HAVING count(*)>1)"
        ),
        ["0"],
        "{at}"
    );
    assert_eq!(sql(k, "SELECT count(*) FROM workflow_runs"), ["2"], "{at}: one run and the one inside it");
    assert_eq!(sql(k, "SELECT count(*) FROM receipts WHERE state<>'confirmed'"), ["0"], "{at}");
}
async fn go() -> (Bench, String) {
    let b = Bench::new().await;
    *b.w.answers.lock().unwrap() = vec![json!({"text": "ok", "data": {"word": "fine"}})];
    let id = mixed(&b).await;
    // Let what publishing set off settle down, so every try begins at the same place.
    let mut n = events(&b.k);
    loop {
        tokio::time::sleep(Duration::from_millis(40)).await;
        if std::mem::replace(&mut n, events(&b.k)) == events(&b.k) {
            return (b, id);
        }
    }
}

/// One life and, after the power cut, another. With `late`, what was under way outside Chausar when
/// the power went still happened, and nobody wrote it down.
async fn survive(n: usize, late: bool) {
    let at = format!("before event {n}{}", if late { ", late" } else { "" });
    let (b, id) = go().await;
    let lights = cut_before(&b.k, n);
    let key = json!({"id": id, "key": "once"});
    // The very first writes may be the ones that fail: then there is simply no run yet.
    let _ = b.owner().call("workflows.run", key.clone()).await;
    let began = Instant::now();
    while !lights.out.load(SeqCst) {
        assert!(began.elapsed() < Duration::from_secs(30), "{at}: the lights never went out");
        for q in b.op("workflows.questions", json!({})).await.as_array().unwrap() {
            let _ = b.owner().call("workflows.answer", json!({"id": q["id"], "choice": "yes"})).await;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    if late {
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    let k = crash(&b.k, &b.w).await;
    // Whoever asked for the run asks again, because they never heard back.
    let run =
        testkit::owner(&k).call("workflows.run", key).await.unwrap()["id"].as_str().unwrap().to_string();
    let v = finish(&k, &b.w, &run).await;
    check(&k, &b.w, &v, &at);
    k.shutdown().await;
}
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn no_crash_at_any_moment_repeats_or_loses_anything() {
    let (b, id) = go().await;
    let lights = cut_before(&b.k, usize::MAX);
    let run = b.run(&id, json!({})).await;
    let v = finish(&b.k, &b.w, &run).await;
    check(&b.k, &b.w, &v, "without a crash");
    // Who saves first differs from run to run, and so does the number of events by a few.
    let total = lights.events.load(SeqCst) - 4;
    assert!(total > 60, "{total} events");
    let tries = (1..total).flat_map(|n| [(n, false), (n, true)]);
    let all = futures::stream::iter(tries)
        .map(|(n, late)| tokio::spawn(survive(n, late)))
        .buffer_unordered(16)
        .collect::<Vec<_>>()
        .await;
    let bad: Vec<String> = all.into_iter().filter_map(|r| r.err()).map(|e| e.to_string()).collect();
    assert!(bad.is_empty(), "{} of {total} moments went wrong", bad.len());
}
