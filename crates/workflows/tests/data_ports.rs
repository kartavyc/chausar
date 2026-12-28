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
    for (node, field, value, reason) in
        [(1, "export", "pdf", "source_data"), (2, "kind", "voice", "target_data")]
    {
        let old = def["nodes"][node]["config"]["input"][field].take();
        def["nodes"][node]["config"]["input"][field] = json!(value);
        let e = b.owner().call("workflows.save", json!({"id": id, "definition": def})).await.unwrap_err();
        assert_eq!(e.code, Code::InvalidInput);
        assert_eq!(
            e.data.unwrap(),
            json!({
                "kind": "workflow_data_connection",
                "node": "edit",
                "from": "edit",
                "to": "prepare",
                "port": "out",
                "type": "image",
                "reason": reason
            })
        );
        def["nodes"][node]["config"]["input"][field] = old;
    }
}

fn nested() -> Value {
    json!({
        "inputs": [{"id": "route", "kind": "text", "required": true}],
        "nodes": [
            start(),
            node("choose", "condition", json!({"rules": [{"value": "{{ trigger.route }}", "op": "eq", "to": "skip"}]})),
            node("outer", "each", json!({"items": ["Batch"]})),
            node("branch", "switch", json!({
                "value": "Route {{ item }}",
                "cases": [{"id": "selected", "label": "Selected", "op": "eq", "to": "Route Batch"}],
            })),
            node("route", "transform", json!({"value": "{{ nodes.branch.output.value }}"})),
            node("inner", "each", json!({"items": ["first", "second"]})),
            node("note", "transform", json!({"value": "Item {{ item }}"})),
            node("copy", "transform", json!({"value": "{{ nodes.note.output }}"})),
            node("count", "transform", json!({"value": "{{ nodes.inner.output.count }}"})),
            node("skip", "end", json!({"result": "Skipped"})),
            node("finish", "end", json!({"result": "Finished"})),
        ],
        "edges": [
            {"from": "start", "type": "text", "to": "choose"},
            {"from": "choose", "port": "yes", "to": "skip"},
            {"from": "choose", "port": "no", "to": "outer"},
            {"from": "outer", "port": "item", "type": "text", "to": "branch"},
            {"from": "outer", "port": "done", "to": "finish"},
            {"from": "branch", "port": "selected", "type": "text", "to": "route"},
            {"from": "route", "to": "inner"},
            {"from": "inner", "port": "item", "type": "text", "to": "note"},
            {"from": "inner", "port": "done", "to": "count"},
            {"from": "note", "type": "text", "to": "copy"},
        ]
    })
}

#[tokio::test]
async fn restore_checks_both_the_reviewed_content_and_the_draft_it_will_replace() {
    let b = Bench::new().await;
    let old = b.op("workflows.save", json!({"definition": definition()})).await;
    let id = &old["id"];
    let edit = b.op("workflows.save", json!({"id":id, "definition":nested(),"note":"New draft"})).await;
    let edited = b.op("workflows.get", json!({"id":id})).await;
    let versions = b.op("workflows.versions", json!({"id":id})).await;

    let request = json!({"id":id,"version":old["version"],"hash":old["hash"],"revision":edit["revision"]});
    for (field, stale) in [("revision", &old["revision"]), ("hash", &edit["hash"])] {
        let mut input = request.clone();
        input[field] = stale.clone();
        assert_eq!(b.owner().call("workflows.restore", input).await.unwrap_err().code, Code::Conflict);
        assert_eq!(b.op("workflows.get", json!({"id":id})).await, edited);
        assert_eq!(b.op("workflows.versions", json!({"id":id})).await, versions);
    }
    let restored = b.op("workflows.restore", request.clone()).await;
    assert_eq!(restored["version"], edit["version"].as_u64().unwrap() + 1);
    assert_eq!(b.op("workflows.get", json!({"id":id})).await["hash"], old["hash"]);
    assert_eq!(b.owner().call("workflows.restore", request).await.unwrap_err().code, Code::Conflict);
}

#[tokio::test]
async fn restored_data_paths_run_on_the_negative_branch_and_keep_nested_repeat_scopes() {
    let b = Bench::new().await;
    let original = nested();
    let saved = b.op("workflows.save", json!({"definition": original})).await;
    let id = saved["id"].as_str().unwrap();
    let mut newer = original.clone();
    newer["nodes"][7]["config"]["value"] = json!("Changed");
    let edited =
        b.op("workflows.save", json!({"id": id, "definition": newer, "note": "Test another result"})).await;
    assert_ne!(edited["hash"], saved["hash"]);

    let restored = b.op("workflows.restore", json!({"id": id, "version": saved["version"]})).await;
    assert_eq!(restored["version"], edited["version"].as_u64().unwrap() + 1);
    let current = b.op("workflows.get", json!({"id": id})).await;
    assert_eq!(current["hash"], saved["hash"]);
    assert_eq!(current["definition"]["edges"], original["edges"]);
    b.op("workflows.publish", json!({"id": id, "hash": current["hash"]})).await;

    let run = b.run(id, json!({"route": "go"})).await;
    let root = b.until(&run, &["done", "failed"]).await;
    assert_eq!(root["state"], "done", "{root}");
    assert_eq!(output(&root, "choose")["result"], false);
    assert_eq!(output(&root, "finish"), "Finished");
    let outer = b.op("workflows.run_get", json!({"id": run, "iter": "outer:0"})).await;
    assert_eq!(output(&outer, "route"), "Route Batch");
    assert_eq!(output(&outer, "count"), 2);
    for (round, expected) in [("outer:0/inner:0", "Item first"), ("outer:0/inner:1", "Item second")] {
        let view = b.op("workflows.run_get", json!({"id": run, "iter": round})).await;
        assert_eq!(output(&view, "copy"), expected, "{view}");
    }
}

#[tokio::test]
async fn refused_data_lines_identify_the_negative_branch_or_nested_boundary() {
    let b = Bench::new().await;
    let def = nested();
    let saved = b.op("workflows.save", json!({"definition": def})).await;
    let mut cases = vec![];
    let mut no = def.clone();
    // This path exists, but a Condition provides a boolean, even when its answer is No.
    no["edges"][2] = json!({"from": "choose", "port": "no", "type": "text", "to": "finish"});
    cases.push((no, "choose", "no", "finish", "source_data"));
    let mut item = def.clone();
    item["nodes"][5]["config"]["items"] = json!(["first", 2]);
    cases.push((item, "inner", "item", "note", "source_data"));
    let mut escape = def;
    escape["edges"].as_array_mut().unwrap().push(json!({"from": "note", "type": "text", "to": "count"}));
    // The new line pulls Count inside Inner, leaving the existing After all path crossing its boundary.
    cases.push((escape, "inner", "done", "count", "crosses_loop"));
    for (changed, from, port, to, reason) in cases {
        let rejected = b
            .owner()
            .call("workflows.save", json!({"id": saved["id"], "definition": changed}))
            .await
            .unwrap_err();
        assert_eq!(rejected.code, Code::InvalidInput);
        let detail = rejected.data.unwrap();
        assert_eq!(detail["from"], from, "{detail}");
        assert_eq!(detail["port"], port, "{detail}");
        assert_eq!(detail["to"], to, "{detail}");
        assert_eq!(detail["reason"], reason, "{detail}");
    }
    let current = b.op("workflows.get", json!({"id": saved["id"]})).await;
    assert_eq!(current["hash"], saved["hash"]);
    assert_eq!(current["revision"], saved["revision"]);
}
