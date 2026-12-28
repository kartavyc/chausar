mod common;

use chausar_kernel::{Code, HOUR};
use common::*;
use serde_json::json;

#[tokio::test]
async fn a_pause_closes_its_path_before_other_paths_join() {
    let b = Bench::new().await;
    b.allow(&["shop.put"]);
    let grants = b.op("permissions.list", json!({})).await;
    let put = |id: &str, text: &str| tool(id, "shop.put", json!({"text":text}));
    for join in ["all", "any"] {
        let mut paused = put("paused", "paused action");
        paused["paused"] = json!(true);
        let mut joined = put("joined", join);
        joined["join"] = json!(join);
        let def = json!({
            "nodes": [start(), node("hold", "wait", json!({"for":"1h"})), paused,
                put("blocked", "blocked action"), put("sibling", "sibling"), joined],
            "edges": lines("start>hold, hold>paused, paused>blocked, start>sibling, blocked>joined, sibling>joined"),
        });
        let id = b.live(def).await;
        let started = b.op("workflows.run", json!({"id":id, "pins":{"paused":"unused"}})).await;
        let run = started["id"].as_str().unwrap();
        let waiting = b.until(run, &["waiting"]).await;
        assert_eq!(step(&waiting, "hold")["state"], "waiting");
        for name in ["paused", "blocked"] {
            let row = step(&waiting, name);
            assert_eq!(row["state"], "skipped");
            assert_eq!(row["attempt"], 0);
            assert_eq!(row["ports"], json!([]));
            assert_eq!(row["pinned"], false);
            assert!(row["output"].is_null());
        }
        assert_eq!(step(&waiting, "sibling")["state"], "done");
        assert_eq!(step(&waiting, "joined")["attempt"], 1);
        b.k.clock().advance(HOUR + 1);
        let finished = b.until(run, &["done"]).await;
        assert_eq!(step(&finished, "joined")["attempt"], 1);
    }
    assert_eq!(b.sql("SELECT text FROM shop_notes ORDER BY id"), ["sibling", "all", "sibling", "any"]);
    assert_eq!(b.sql("SELECT count(*) FROM approvals"), ["0"]);
    assert_eq!(b.op("permissions.list", json!({})).await, grants);
}

#[tokio::test]
async fn pauses_are_versioned_and_unpausing_recovers_the_original_digest() {
    let b = Bench::new().await;
    let mut def = json!({
        "nodes": [start(), node("hold", "wait", json!({"for":"1h"})),
            node("gate", "transform", json!({"value":"fixture"}))],
        "edges": lines("start>hold, hold>gate"),
    });
    let id = b.live(def.clone()).await;
    let original = b.op("workflows.get", json!({"id":id})).await;
    // Digest of the definition serialized before nodes had a pause setting.
    assert_eq!(original["hash"], "d636e3acb02cecc9c3f145b5731481e1b375db166e5368b8620110d40593bad6");
    let active = b.run(&id, json!({})).await;
    b.until(&active, &["waiting"]).await;

    def["nodes"][2]["paused"] = json!(true);
    let edited = b.op("workflows.save", json!({"id":id, "definition":def})).await;
    assert_ne!(edited["hash"], original["hash"]);
    assert_eq!(edited["live_version"], original["version"]);
    let changes = b.op("workflows.diff", json!({"id":id})).await;
    assert_eq!(changes["changes"][0]["field"], "paused");
    let read = b.op("workflows.get", json!({"id":id})).await;
    assert!(
        read["reads"]
            .as_array()
            .unwrap()
            .iter()
            .any(|line| { line.as_str().is_some_and(|text| text.starts_with("Paused the branch at ")) })
    );
    b.op("workflows.publish", json!({"id":id, "hash":edited["hash"]})).await;
    let paused = b.run(&id, json!({})).await;
    let waiting = b.until(&paused, &["waiting"]).await;
    assert_eq!(waiting["definition"]["nodes"][2]["paused"], true);
    assert_eq!(step(&waiting, "gate")["state"], "skipped");

    b.k.clock().advance(HOUR + 1);
    assert_eq!(b.until(&active, &["done"]).await["output"], "fixture");
    assert!(b.until(&paused, &["done"]).await["output"].is_null());
    def["nodes"][2]["paused"] = json!(false);
    let restored = b.op("workflows.save", json!({"id":id, "definition":def})).await;
    assert_eq!(restored["hash"], original["hash"]);
    b.op("workflows.publish", json!({"id":id, "hash":restored["hash"]})).await;
    let next = b.run(&id, json!({})).await;
    b.until(&next, &["waiting"]).await;
    b.k.clock().advance(HOUR + 1);
    assert_eq!(b.until(&next, &["done"]).await["output"], "fixture");
    assert_eq!(step(&b.view(&paused).await, "gate")["state"], "skipped");
}

#[tokio::test]
async fn starting_partway_cannot_jump_past_a_paused_start_or_step() {
    let b = Bench::new().await;
    b.allow(&["shop.put"]);
    let mut def = json!({
        "nodes": [start(), node("gate", "transform", json!({"value":1})),
            tool("write", "shop.put", json!({"text":"never"}))],
        "edges": lines("start>gate, gate>write"),
    });
    for target in [0, 1] {
        def["nodes"][target]["paused"] = json!(true);
        let id = b.live(def.clone()).await;
        let run = b.op("workflows.run", json!({"id":id, "from_node":"write", "pins":{"gate":1}})).await;
        let done = b.until(run["id"].as_str().unwrap(), &["done"]).await;
        assert_eq!(step(&done, "gate")["state"], "skipped");
        assert_eq!(step(&done, "write")["state"], "skipped");
        def["nodes"][target]["paused"] = json!(false);
    }
    assert!(b.sql("SELECT text FROM shop_notes").is_empty());
}

#[tokio::test]
async fn pausing_a_repeat_starts_no_passes_and_closes_its_done_path() {
    let b = Bench::new().await;
    let mut each = node("repeat", "each", json!({"items":[1,2]}));
    each["paused"] = json!(true);
    let def = json!({
        "nodes": [start(), each, node("inside", "transform", json!({"value":"{{ item }}"})),
            node("after", "transform", json!({"value":"after"})),
            node("sibling", "end", json!({"result":"separate"}))],
        "edges": lines("start>repeat, repeat.item>inside, repeat.done>after, start>sibling"),
    });
    let id = b.live(def).await;
    let run = b.run(&id, json!({})).await;
    let done = b.until(&run, &["done"]).await;
    assert_eq!(step(&done, "repeat")["state"], "skipped");
    assert_eq!(step(&done, "after")["state"], "skipped");
    assert_eq!(b.sql("SELECT count(*) FROM workflow_rounds"), ["0"]);
    assert_eq!(done["output"], "separate");
}

#[tokio::test]
async fn a_retry_cannot_replay_old_checkpoints_with_changed_pause_settings() {
    let b = Bench::new().await;
    let mut def = json!({
        "nodes": [start(), node("gate", "transform", json!({"value":1})), tool("failed", "shop.broken", json!({}))],
        "edges": lines("start>gate, gate>failed"),
    });
    let id = b.live(def.clone()).await;
    let old = b.run(&id, json!({})).await;
    b.until(&old, &["failed"]).await;
    def["nodes"][2]["paused"] = json!(true);
    let saved = b.op("workflows.save", json!({"id":id, "definition":def})).await;
    b.op("workflows.publish", json!({"id":id, "hash":saved["hash"]})).await;
    let refusal = b.owner().call("workflows.run_retry_review", json!({"id":old})).await.unwrap_err();
    assert_eq!(refusal.code, Code::Conflict);
    assert_eq!(b.sql("SELECT count(*) FROM workflow_runs"), ["1"]);
}
