//! Writing by description: mistakes go back with their reasons, and nothing is saved by itself.

mod common;
use chausar_kernel::testkit;
use common::*;
use serde_json::{Value, json};

fn reply(def: Value) -> Value {
    json!({"text": "", "data": {"title": "Greet", "definition": def.to_string(), "explanation": "It greets.", "questions": []}})
}
async fn written(b: &Bench, id: &Value) -> Value {
    let start = std::time::Instant::now();
    loop {
        let d = b.op("workflows.draft_get", json!({"id": id})).await;
        if d["state"] != "writing" {
            return d;
        }
        assert!(start.elapsed().as_secs() < 8, "{d}");
        tokio::time::sleep(std::time::Duration::from_millis(15)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn mistakes_are_sent_back_until_it_holds() {
    let b = Bench::new().await;
    let good = json!({"nodes": [start(), tool("send", "shop.send", json!({"to": "asha", "text": "hello"}))], "edges": lines("start>send")});
    let wrong = json!({"nodes": [start(), tool("send", "shop.send", json!({"text": "hello"}))], "edges": lines("start>send")});
    *b.w.answers.lock().unwrap() = vec![
        reply(good),
        reply(wrong),
        json!({"text": "", "data": {"title": "x", "definition": "{nodes", "explanation": "", "questions": []}}),
    ];
    let d = b.op("workflows.draft", json!({"prompt": "Send a message to Asha"})).await;
    let d = written(&b, &d["id"]).await;
    assert_eq!(d["state"], "ready", "{d}");
    assert_eq!(d["draft"]["definition"]["nodes"][1]["config"]["input"]["to"], "asha");
    assert_eq!(d["draft"]["problems"], json!([]));
    assert!(
        d["draft"]["definition"]["nodes"][1]["position"]["x"] != json!(0.0)
            || d["draft"]["definition"]["nodes"][1]["position"]["y"] != json!(0.0),
        "it is laid out"
    );
    let asked = b.w.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 3);
    let said = |n: usize| asked[n]["prompt"].as_str().unwrap().to_string();
    assert!(
        said(0).contains("shop.send(to: string") && said(0).contains("Send a message to Asha"),
        "{}",
        said(0)
    );
    assert!(said(1).contains("The definition is not right"));
    assert!(
        said(2).contains("- send, input.to: ") && said(2).contains("The tool is shop.send(to: string"),
        "{}",
        &said(2)[said(2).len() - 900..]
    );
    assert_eq!(b.op("workflows.list", json!({})).await["workflows"], json!([]), "nothing is saved by itself");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_run_is_explained_and_put_right() {
    let b = Bench::new().await;
    let def = json!({"nodes": [start(), tool("bad", "shop.broken", json!({}))], "edges": lines("start>bad")});
    let id = b.live(def.clone()).await;
    let run = b.run(&id, json!({})).await;
    b.until(&run, &["failed"]).await;
    let d = b.op("workflows.diagnose", json!({"id": run})).await;
    assert_eq!(
        d["what"],
        "\"bad\" did not work. This can never work."
            .replace("bad", d["node"]["title"].as_str().filter(|t| !t.is_empty()).unwrap_or("Use a tool"))
    );
    assert_eq!(
        d["fixes"].as_array().unwrap().iter().map(|f| f["kind"].as_str().unwrap()).collect::<Vec<_>>(),
        ["edit", "draft", "retry"]
    );
    let mut fixed = def;
    fixed["nodes"][1]["config"]["tool"] = json!("shop.items");
    *b.w.answers.lock().unwrap() = vec![reply(fixed)];
    let d = b.op("workflows.draft", json!({"run_id": run})).await;
    let d = written(&b, &d["id"]).await;
    assert_eq!(d["workflow_id"], json!(id));
    let changes = d["draft"]["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 1, "{changes:#?}");
    assert_eq!((&changes[0]["node"], &changes[0]["field"]), (&json!("bad"), &json!("config.tool")));
    let asked = b.w.asked.lock().unwrap()[0]["prompt"].as_str().unwrap().to_string();
    assert!(asked.contains("This can never work."));
    // An agent can do the same with the plain tools, but making it live is the owner's.
    let a = testkit::agent(&b.k, "a");
    assert!(
        a.call("workflows.guide", json!({})).await.unwrap()["settings"]
            .as_str()
            .unwrap()
            .contains("type triggerConfig")
    );
    let saved = a
        .call(
            "workflows.save",
            json!({"id": id, "definition": d["draft"]["definition"], "note": "Use the list instead"}),
        )
        .await
        .unwrap();
    assert_eq!(saved["version"], 2);
    assert_eq!(
        a.call("workflows.publish", json!({"id": id, "hash": saved["hash"]})).await.unwrap_err().code,
        chausar_kernel::Code::ApprovalRequired
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn it_says_what_is_in_the_way_and_goes_on_by_itself() {
    let b = Bench::new().await;
    let ws = b.owner().workspace().unwrap().to_string();
    let set = |id: &str, state: &str, v: Value| {
        b.w.runs.lock().unwrap().insert(id.into(), (state.into(), v));
        let e = chausar_kernel::NewEvent::new(&ws, "runs", "state", id, json!({"to": state}));
        b.k.db().write(|tx| tx.emit(e).map(|_| ())).unwrap();
    };
    let told = async |id: &Value, want: Option<&str>| {
        for _ in 0..400 {
            let d = b.op("workflows.draft_get", json!({"id": id})).await;
            if d["waiting"].as_str() == want
                && b.sql("SELECT agent_run IS NOT NULL FROM workflow_drafts")[0] == "1"
            {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(15)).await;
        }
        panic!("never {want:?}: {}", b.op("workflows.draft_get", json!({"id": id})).await);
    };
    let d = b.op("workflows.draft", json!({"prompt": "Greet"})).await;
    told(&d["id"], None).await;
    let run = format!("run_draft_{}_0", d["id"].as_str().unwrap());
    set(&run, "waiting", json!({"waiting": [{"kind": "provider", "title": "Codex is signed out."}]}));
    told(&d["id"], Some("Codex is signed out.")).await;
    set(&run, "working", Value::Null);
    told(&d["id"], None).await;
    set(&run, "done", reply(json!({"nodes": [start()], "edges": []})));
    assert_eq!(written(&b, &d["id"]).await["state"], "ready");
    assert_eq!(b.w.asked.lock().unwrap().len(), 1, "asked once, however often it looked again");

    // Stopping it stops the agent too.
    b.k.db().write(|tx| Ok(tx.execute("DELETE FROM workflow_drafts", [])?)).unwrap();
    let d = b.op("workflows.draft", json!({"prompt": "Greet again"})).await;
    told(&d["id"], None).await;
    b.op("workflows.draft_cancel", json!({"id": d["id"]})).await;
    let stopped = format!("stopped run_draft_{}_0", d["id"].as_str().unwrap());
    for _ in 0..400 {
        if b.w.done().contains(&stopped) {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(15)).await;
    }
    panic!("the agent went on: {:?}", b.w.done());
}
