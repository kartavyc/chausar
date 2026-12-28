//! Version history through the same operations the editor uses.

mod common;
use chausar_kernel::{Actor, Code, HOUR};
use common::*;
use serde_json::{Value, json};

fn definition(result: u32) -> Value {
    json!({
        "nodes": [start(), node("hold", "wait", json!({"for":"1h"})),
            node("finish", "end", json!({"result":result}))],
        "edges": lines("start>hold, hold>finish"),
    })
}

fn numbers(page: &Value) -> Vec<u64> {
    page.as_array().unwrap().iter().map(|v| v["version"].as_u64().unwrap()).collect()
}

#[tokio::test]
async fn version_pages_bound_the_read_and_keep_old_versions_and_runs_available() {
    let b = Bench::new().await;
    let id = b.live(definition(1)).await;
    let past = b.run(&id, json!({})).await;
    b.until(&past, &["waiting"]).await;
    b.k.clock().advance(HOUR + 1);
    let finished = b.until(&past, &["done"]).await;

    let active = b.run(&id, json!({})).await;
    b.until(&active, &["waiting"]).await;

    for n in 2..=51 {
        b.op("workflows.save", json!({"id":id, "definition":definition(n), "note":format!("Review {n}")}))
            .await;
    }
    let recent = b.op("workflows.versions", json!({"id":id})).await;
    assert_eq!(numbers(&recent), (2..=51).rev().collect::<Vec<_>>());
    assert!(recent.as_array().unwrap().iter().all(|v| v["live"] == false));

    // An append after the first page cannot shift the older page.
    let draft =
        b.op("workflows.save", json!({"id":id, "definition":definition(52), "note":"Review 52"})).await;
    let older = b.op("workflows.versions", json!({"id":id, "before":recent[49]["version"]})).await;
    assert_eq!(numbers(&older), [1]);
    assert_eq!(older[0]["live"], true);
    assert_eq!(b.op("workflows.versions", json!({"id":id, "before":1})).await, json!([]));

    let original = b.op("workflows.get", json!({"id":id, "version":1})).await;
    let request = json!({"id":id, "version":1, "revision":draft["revision"], "hash":older[0]["hash"]});
    let other = b.op("workspaces.create", json!({"name":"Other desk", "kind":"business"})).await;
    let outsider = b.k.ctx(Actor::Owner, other["id"].as_str());
    for (op, input) in [
        ("workflows.versions", json!({"id":id, "before":2})),
        ("workflows.get", json!({"id":id, "version":1})),
        ("workflows.restore", request.clone()),
    ] {
        assert_eq!(outsider.call(op, input).await.unwrap_err().code, Code::NotFound);
    }
    let restored = b.op("workflows.restore", request).await;
    assert_eq!(restored["version"], 53);
    assert_eq!(restored["live_version"], 1);
    let draft = b.op("workflows.get", json!({"id":id})).await;
    assert_eq!(draft["hash"], original["hash"]);
    let diff = b.op("workflows.diff", json!({"id":id, "from":52, "to":53})).await;
    assert!(!diff["changes"].as_array().unwrap().is_empty());

    let active_view = b.view(&active).await;
    assert_eq!(active_view["state"], "waiting");
    assert_eq!(active_view["definition"], finished["definition"]);
    b.k.clock().advance(HOUR + 1);
    assert_eq!(b.until(&active, &["done"]).await["output"], 1);
    assert_eq!(b.view(&past).await, finished);
}

#[tokio::test]
async fn restoring_matching_content_still_records_a_new_version() {
    let b = Bench::new().await;
    let id = b.live(definition(1)).await;
    b.op("workflows.save", json!({"id":id, "definition":definition(2), "note":"Second"})).await;
    let current = b.op("workflows.save", json!({"id":id, "definition":definition(1), "note":"Third"})).await;
    let restored = b
        .op(
            "workflows.restore",
            json!({"id":id, "version":1, "revision":current["revision"], "hash":current["hash"]}),
        )
        .await;
    assert_eq!(restored["version"], 4);
    assert_eq!(restored["live_version"], 1);
    let list = b.op("workflows.versions", json!({"id":id})).await;
    assert_eq!(numbers(&list), [4, 3, 2, 1]);
    assert_eq!(list[0]["note"], "Back to version 1");
    assert_eq!(list[0]["hands"], list[3]["hands"]);
    assert_eq!(list[1]["note"], "Third");
}
