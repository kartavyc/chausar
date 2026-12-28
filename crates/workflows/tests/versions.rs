//! Version history through the same operations the editor uses.

mod common;
use chausar_kernel::{Actor, Code, HOUR, Role};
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
async fn history_slides_on_save_and_restore_without_losing_live_or_pinned_work() {
    let b = Bench::new().await;
    let id = b.live(definition(1)).await;
    let past = b.run(&id, json!({})).await;
    b.until(&past, &["waiting"]).await;
    b.k.clock().advance(HOUR + 1);
    let finished = b.until(&past, &["done"]).await;

    let active = b.run(&id, json!({})).await;
    b.until(&active, &["waiting"]).await;

    let original = b.op("workflows.get", json!({"id":id, "version":1})).await;
    let save = |n| json!({"id":id, "definition":definition(n), "note":format!("Review {n}")});
    for n in 2..=50 {
        b.op("workflows.save", save(n)).await;
    }
    let full = b.op("workflows.versions", json!({"id":id})).await;
    assert_eq!(numbers(&full), (1..=50).rev().collect::<Vec<_>>());
    assert_eq!(full[49]["live"], true);
    let saved = b.op("workflows.save", save(51)).await;
    let recent = b.op("workflows.versions", json!({"id":id})).await;
    assert_eq!(numbers(&recent), (2..=51).rev().collect::<Vec<_>>());
    assert!(recent.as_array().unwrap().iter().all(|v| v["live"] == false));
    let reviewed = json!({"id":id, "version":2, "revision":saved["revision"], "hash":recent[49]["hash"]});
    // A second autosave in the same sitting updates the draft revision without displacing another row.
    let first_edit = b.op("workflows.save", json!({"id":id,"definition":definition(52)})).await;
    let draft = b.op("workflows.save", json!({"id":id,"definition":definition(520)})).await;
    assert_eq!(first_edit["version"], 52);
    assert_eq!(draft["version"], 52);
    assert_ne!(draft["revision"], first_edit["revision"]);
    let b = Bench { k: crash(&b.k, &b.w).await, w: b.w };

    let current = b.op("workflows.versions", json!({"id":id})).await;
    assert_eq!(numbers(&current), (3..=52).rev().collect::<Vec<_>>());
    assert_eq!(current[0]["hash"], draft["hash"]);
    for before in [0, 1, 2, 3] {
        assert_eq!(b.op("workflows.versions", json!({"id":id,"before":before})).await, json!([]));
    }
    assert_eq!(numbers(&b.op("workflows.versions", json!({"id":id,"before":5})).await), [4, 3]);
    assert_eq!(b.op("workflows.versions", json!({"id":id,"before":u32::MAX})).await, current);

    let request = json!({"id":id, "version":3, "revision":draft["revision"], "hash":current[49]["hash"]});
    for input in [
        reviewed,
        json!({"id":id,"version":1}),
        json!({"id":id,"version":2,"revision":draft["revision"],"hash":recent[49]["hash"]}),
        json!({"id":id,"version":3,"revision":saved["revision"],"hash":current[49]["hash"]}),
        json!({"id":id,"version":3,"revision":draft["revision"],"hash":draft["hash"]}),
    ] {
        assert_eq!(b.owner().call("workflows.restore", input).await.unwrap_err().code, Code::Conflict);
    }
    let device = |role| b.owner().with_actor(Actor::Person { role, device_id: "dev_history".into() });
    assert_eq!(device(Role::Member).call("workflows.versions", json!({"id":id})).await.unwrap(), current);
    assert_eq!(
        device(Role::Viewer).call("workflows.restore", request.clone()).await.unwrap_err().code,
        Code::Denied
    );
    let other = b.op("workspaces.create", json!({"name":"Other desk", "kind":"business"})).await;
    let outsider = b.k.ctx(Actor::Owner, other["id"].as_str());
    for (op, input) in [
        ("workflows.versions", json!({"id":id, "before":5})),
        ("workflows.get", json!({"id":id, "version":1})),
        ("workflows.restore", json!({"id":id,"version":1})),
        ("workflows.restore", request.clone()),
    ] {
        assert_eq!(outsider.call(op, input).await.unwrap_err().code, Code::NotFound);
    }
    assert_eq!(b.op("workflows.versions", json!({"id":id})).await, current);
    let restored = b.op("workflows.restore", request).await;
    assert_eq!(restored["version"], 53);
    assert_eq!(restored["live_version"], 1);
    let after = b.op("workflows.versions", json!({"id":id})).await;
    assert_eq!(numbers(&after), (4..=53).rev().collect::<Vec<_>>());
    assert_eq!(after[0]["hash"], current[49]["hash"]);
    assert_eq!(b.sql("SELECT COUNT(*) FROM workflow_versions"), ["53"]);
    let diff = b.op("workflows.diff", json!({"id":id, "from":52, "to":53})).await;
    assert!(!diff["changes"].as_array().unwrap().is_empty());

    // The original live definition and explicit references still resolve after falling out of history.
    assert_eq!(b.op("workflows.get", json!({"id":id,"version":1})).await["hash"], original["hash"]);
    let exported = b.op("workflows.export", json!({"id":id,"version":2})).await;
    assert_eq!(exported["definition"]["nodes"][2]["config"]["result"], 2);
    let pinned = b.op("workflows.run", json!({"id":id,"version":2,"dry_run":true})).await;
    assert_eq!(pinned["version"], 2);
    assert_eq!(b.view(pinned["id"].as_str().unwrap()).await["definition"], exported["definition"]);
    let live = b.op("workflows.run", json!({"id":id,"expected_hash":original["hash"]})).await;
    assert_eq!(live["version"], 1);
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
