//! Forgetting a person: nothing about them is left in a run, and nobody else's run is touched.

mod common;
use chausar_kernel::Forget;
use common::*;
use serde_json::json;

/// Every text in the database that speaks of them, with the table it is in.
fn mentions(b: &Bench, word: &str) -> Vec<String> {
    b.k.db()
        .read(|c| {
            let tables: Vec<String> = c
                .prepare(
                    "SELECT name FROM sqlite_master WHERE type='table' AND sql NOT LIKE 'CREATE VIRTUAL%'",
                )?
                .query_map([], |r| r.get(0))?
                .collect::<chausar_kernel::rusqlite::Result<_>>()?;
            let mut out = vec![];
            for t in tables {
                let mut q = c.prepare(&format!("SELECT * FROM \"{t}\""))?;
                let cols: Vec<String> = q.column_names().map(String::from).collect();
                let mut rows = q.query([])?;
                while let Some(r) = rows.next()? {
                    for (i, col) in cols.iter().enumerate() {
                        if let Ok(Some(text)) = r.get::<_, Option<String>>(i)
                            && text.to_lowercase().contains(word)
                        {
                            out.push(format!("{t}.{col}"));
                        }
                    }
                }
            }
            out.sort();
            out.dedup();
            Ok(out)
        })
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_person_leaves_every_run() {
    let b = Bench::new().await;
    b.allow(&["shop.send"]);
    let riya = json!({"id": "obj_riya", "name": "Riya Quartermaine", "email": "riya.q@example.test", "town": "Nashik"});
    let ravi = json!({"id": "obj_ravi", "name": "Ravi Menon", "email": "ravi@example.test", "town": "Pune"});
    let ask = b
        .live(json!({
            "nodes": [start(),
                node("send", "tool", json!({"tool": "shop.send", "input": {"to": "{{ trigger.who.email }}", "text": "Hello {{ trigger.who.name }}"}})),
                node("ask", "human", json!({"question": "Call {{ trigger.who.name }}?", "details": "Lives in {{ trigger.who.town }}"}))],
            "edges": lines("start>send, send>ask"),
        }))
        .await;
    let hers = b.run(&ask, json!({"who": riya})).await;
    let his = b.run(&ask, json!({"who": ravi})).await;
    b.until(&hers, &["waiting"]).await;
    b.until(&his, &["waiting"]).await;

    // Both of them in one run that nobody in particular set off.
    let list = b
        .live(json!({
            "nodes": [start(),
                node("make", "transform", json!({"value": [riya, ravi]})),
                node("loop", "each", json!({"items": "{{ nodes.make.output }}"})),
                node("note", "transform", json!({"value": "Wrote to {{ item.name }}"})),
                node("after", "end", json!({"result": "{{ nodes.loop.output }}"}))],
            "edges": lines("start>make, make>loop, loop.item>note, loop.done>after"),
        }))
        .await;
    let both = b.run(&list, json!({})).await;
    b.until(&both, &["done"]).await;
    assert!(mentions(&b, "quartermaine").len() > 5);

    let ws = b.owner().workspace().unwrap().to_string();
    let out =
        b.k.forget(
            "owner",
            &Forget {
                workspace_id: ws.clone(),
                record_id: "obj_riya".into(),
                addresses: vec!["riya.q@example.test".into()],
                names: vec!["Riya Quartermaine".into()],
                ..Default::default()
            },
        )
        .unwrap();

    let v = b.op("workflows.run_get", json!({"id": hers})).await;
    assert_eq!((v["state"].as_str(), &v["input"]), (Some("cancelled"), &json!({"forgotten": true})));
    let asked = b.op("workflows.questions", json!({})).await;
    assert_eq!(asked.as_array().unwrap().len(), 1, "{asked}");
    assert_eq!(asked[0]["question"], "Call Ravi Menon?");
    assert_eq!(b.op("workflows.run_get", json!({"id": his})).await["state"], "waiting");

    let v = b.op("workflows.run_get", json!({"id": both})).await;
    let make = v["steps"].as_array().unwrap().iter().find(|s| s["node_id"] == "make").unwrap();
    assert_eq!(make["output"], json!([{"id": "obj_riya", "forgotten": true}, ravi]));

    // What the owner wrote into a workflow in use stays, and they are told where.
    assert_eq!(out.kept.len(), 1, "{:?}", out.kept);
    assert!(out.kept[0].what.contains("names them in its steps"));
    assert_eq!(mentions(&b, "quartermaine"), ["workflow_definitions.body"]);
    assert_eq!(mentions(&b, "nashik"), ["workflow_definitions.body"]);

    // Once the workflow no longer names them, neither does its history.
    let w = b.op("workflows.get", json!({"id": list})).await;
    let mut def = w["definition"].clone();
    def["nodes"][1]["config"]["value"] = json!([ravi]);
    b.op("workflows.save", json!({"id": list, "definition": def})).await;
    b.op("workflows.publish", json!({"id": list})).await;
    let again = Forget {
        workspace_id: ws.clone(),
        record_id: "obj_riya".into(),
        addresses: vec!["riya.q@example.test".into()],
        names: vec!["Riya Quartermaine".into()],
        ..Default::default()
    };
    assert!(b.k.forget("owner", &again).unwrap().kept.is_empty());
    assert!(mentions(&b, "quartermaine").is_empty(), "{:?}", mentions(&b, "quartermaine"));
    assert_eq!(b.op("workflows.run_get", json!({"id": both})).await["state"], "done");
}

/// A run that looks after several people asks about each. One is forgotten while it waits: that
/// question is taken back, the run goes on with the next, and nothing reaches the one who left.
#[tokio::test(flavor = "multi_thread")]
async fn a_run_goes_on_when_somebody_it_asked_about_is_forgotten() {
    let b = Bench::new().await;
    let id = b
        .live(json!({
            "nodes": [start(),
                node("make", "transform", json!({"value": ["riya.q@example.test", "ravi@example.test"]})),
                node("loop", "each", json!({"items": "{{ nodes.make.output }}"})),
                {"id": "send", "kind": "tool", "config": {"tool": "shop.send", "input": {"to": "{{ item }}", "text": "Hello"}}, "on_error": "branch"},
                node("not_sent", "transform", json!({"value": "not sent"})),
                node("after", "end", json!({"result": "{{ nodes.loop.output }}"}))],
            "edges": lines("start>make, make>loop, loop.item>send, send.error>not_sent, loop.done>after"),
        }))
        .await;
    let run = b.run(&id, json!({})).await;
    b.until(&run, &["waiting"]).await;
    let open = async || {
        let all = b.op("approvals.list", json!({})).await;
        all.as_array().unwrap().iter().find(|a| a["state"] == "pending").cloned()
    };
    let hers = open().await.unwrap();
    assert!(hers.to_string().contains("riya.q@example.test"), "{hers}");
    let riya = Forget {
        workspace_id: b.owner().workspace().unwrap().to_string(),
        record_id: "obj_riya".into(),
        addresses: vec!["riya.q@example.test".into()],
        names: vec!["Riya Quartermaine".into()],
        ..Default::default()
    };
    b.k.forget("owner", &riya).unwrap();
    let mut his = None;
    for _ in 0..250 {
        his = open().await;
        if his.is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let his = his.expect("the run asks about the next one");
    assert!(his.to_string().contains("ravi@example.test"), "{his}");
    b.op(
        "approvals.answer",
        json!({"id": his["id"], "seen": chausar_kernel::testkit::seen(&his["id"]), "approve": true}),
    )
    .await;
    let v = b.until(&run, &["done", "failed"]).await;
    assert_eq!(v["state"], "done", "{v}");
    assert_eq!(b.w.done(), ["send ravi@example.test Hello"]);
    // The first round ended by the step for a letter that was not sent, and it says why.
    let of = |node: &str, col: &str| {
        b.sql(&format!("SELECT coalesce({col},'') FROM workflow_steps WHERE run_id='{run}' AND node_id='{node}' ORDER BY rowid"))
    };
    assert_eq!(of("not_sent", "state"), ["done", "skipped"]);
    assert!(of("send", "error")[0].contains("has been forgotten"), "{:?}", of("send", "error"));
}
