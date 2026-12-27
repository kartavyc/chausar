mod common;

use chausar_kernel::Code;
use common::*;
use serde_json::{Value, json};

fn definition() -> Value {
    json!({
        "nodes": [
            start(),
            node("choose", "condition", json!({"expression": "true"})),
            node("repeat", "each", json!({"items": [1, 2]})),
            node("words", "transform", json!({"value": "Words"})),
            node("copy", "transform", json!({"value": "{{ nodes.words.output }}"})),
            node("finish", "end", json!({"result": "Finished"})),
        ],
        "edges": [
            {"from": "start", "to": "choose"},
            {"from": "choose", "port": "yes", "to": "repeat"},
            {"from": "choose", "port": "no", "to": "finish"},
            {"from": "repeat", "port": "item", "to": "words"},
            {"from": "repeat", "port": "done", "to": "finish"},
            {"from": "words", "type": "text", "to": "copy"},
            {"from": "copy", "to": "repeat"}
        ]
    })
}

#[tokio::test]
async fn data_port_types_are_checked_before_storing_any_version() {
    let b = Bench::new().await;
    let current = definition();
    let saved = b.op("workflows.save", json!({"definition": current})).await;
    let id = &saved["id"];
    let get = || b.op("workflows.get", json!({"id": id}));
    assert_eq!(get().await["definition"]["edges"], current["edges"]);
    let stored = b.sql("SELECT count(*) FROM workflow_definitions");

    let mut rejects = vec![];
    for line in [
        json!({"from": "words", "type": "image", "to": "copy"}),
        json!({"from": "words", "type": "text", "port": "yes", "to": "copy"}),
        json!({"from": "words", "type": "text", "to": "finish"}),
        json!({"from": "words", "type": "text", "to": "repeat"}),
        json!({"from": "words", "type": "text", "to": "unknown"}),
    ] {
        let mut changed = current.clone();
        changed["edges"][5] = line;
        rejects.push(changed);
    }
    let mut duplicate = current.clone();
    duplicate["edges"].as_array_mut().unwrap().push(json!({"from":"words", "to":"copy"}));
    rejects.push(duplicate);
    let mut cycle = current.clone();
    cycle["edges"].as_array_mut().unwrap().push(json!({"from":"copy", "to":"words"}));
    rejects.push(cycle);
    for changed in rejects {
        let check = b.op("workflows.validate", json!({"definition": changed})).await;
        assert_eq!(check["ok"], false, "{changed}");
        assert!(check["problems"].as_array().unwrap().iter().any(|p| p["field"] == "edges.type"));
        for input in [json!({"definition": changed}), json!({"id": id, "definition": changed})] {
            let e = b.owner().call("workflows.save", input).await.unwrap_err();
            assert_eq!(e.code, Code::InvalidInput);
            assert_eq!(e.data.unwrap()["kind"], "workflow_data_connection");
        }
        assert_eq!(b.sql("SELECT count(*) FROM workflow_definitions"), stored);
        let after = get().await;
        assert_eq!(after["revision"], saved["revision"]);
        assert_eq!(after["definition"]["edges"], current["edges"]);
    }
}

#[tokio::test]
async fn typed_and_legacy_connections_keep_their_branch_and_repeat_behavior() {
    let b = Bench::new().await;
    let mut def = definition();
    for typed in [true, false] {
        if !typed {
            def["edges"][5].as_object_mut().unwrap().remove("type");
        }
        let check = b.op("workflows.validate", json!({"definition": def})).await;
        assert_eq!(check["ok"], true, "{check}");
        let id = b.live(def.clone()).await;
        let run = b.run(&id, json!({})).await;
        let view = b.until(&run, &["done", "failed"]).await;
        assert_eq!(view["state"], "done", "{view}");
        for round in ["repeat:0", "repeat:1"] {
            let view = b.op("workflows.run_get", json!({"id": run, "iter": round})).await;
            assert_eq!(output(&view, "copy"), "Words", "{view}");
        }
        let export = b.op("workflows.export", json!({"id": id})).await;
        assert_eq!(export["definition"]["edges"], def["edges"]);
    }
}

#[tokio::test]
async fn an_image_port_requires_an_image_export_and_a_receiver_that_accepts_images() {
    let b = Bench::new().await;
    let mut def = json!({
        "nodes": [
            start(),
            node("edit", "media", json!({"tool": "content.image_edit", "input": {"export": "png"}})),
            node("prepare", "media", json!({"tool": "content.generate", "input": {"kind": "image"}})),
        ],
        "edges": [{"from": "start", "to": "edit"}, {"from": "edit", "to": "prepare", "type": "image"}]
    });
    // These tools are never called. The compatibility rule is known even in a kernel without Content.
    let saved = b.op("workflows.save", json!({"definition": def})).await;
    let id = &saved["id"];
    for (node, field, value) in [(1, "export", "pdf"), (2, "kind", "voice")] {
        let old = def["nodes"][node]["config"]["input"][field].take();
        def["nodes"][node]["config"]["input"][field] = json!(value);
        let e = b.owner().call("workflows.save", json!({"id": id, "definition": def})).await.unwrap_err();
        assert_eq!(e.code, Code::InvalidInput);
        assert_eq!(e.data.unwrap()["node"], "edit");
        def["nodes"][node]["config"]["input"][field] = old;
    }
}
