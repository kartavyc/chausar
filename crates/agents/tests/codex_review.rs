//! The test binary plays Codex. Only the real local MCP endpoint receives the requests.
//! The command is fictional and is always declined. Files live in the test workspace.
use chausar_agents::{Agents, run::RunState};
use chausar_files::FilesModule;
use chausar_kernel::{Ctx, testkit};
use chausar_providers::{
    codex::Codex,
    manage::{ProviderKind, Providers},
    process::Launch,
};
use serde_json::{Value, json};
use std::{io::BufRead, sync::Arc};

const COMMAND: &str = "fictional-report draft.txt";

async fn request(mcp: &Value, name: &str, arguments: Value) {
    let url = mcp["url"].as_str().unwrap();
    assert!(url.starts_with("http://127.0.0.1:"));
    let response: Value = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
        .post(url)
        .header("Authorization", mcp["http_headers"]["Authorization"].as_str().unwrap())
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":arguments}}))
        .send().await.unwrap().error_for_status().unwrap().json().await.unwrap();
    let text = response["result"]["content"][0]["text"].as_str().unwrap();
    assert_eq!(serde_json::from_str::<Value>(text).unwrap()["status"], "waiting_for_owner");
}

#[tokio::test]
async fn fixture() {
    if std::env::var_os("CHAUSAR_FAKE_REVIEW").is_none() {
        return;
    }
    let mut mcp = Value::Null;
    let mut asked = false;
    println!();
    for line in std::io::stdin().lock().lines() {
        let Ok(msg) = serde_json::from_str::<Value>(&line.unwrap()) else { continue };
        let p = &msg["params"];
        let ok = |result: Value| println!("{}", json!({"id":msg["id"],"result":result}));
        match msg["method"].as_str().unwrap() {
            "initialize" => ok(json!({"userAgent":"chausar/fictional"})),
            "initialized" => {}
            "config/read" => ok(json!({"config":{}})),
            "account/read" => ok(
                json!({"account":{"type":"chatgpt","email":"asha@example.test","planType":"plus"},"requiresOpenaiAuth":true}),
            ),
            "model/list" => ok(json!({"data":[{"id":"m","model":"m","isDefault":true}]})),
            "thread/unsubscribe" => ok(json!({"status":"unsubscribed"})),
            "account/rateLimits/read" | "thread/delete" | "thread/inject_items" => ok(json!({})),
            "thread/start" | "thread/resume" => {
                let config = &p["config"];
                let profile = config["default_permissions"].as_str().unwrap();
                mcp = config["mcp_servers"]["chausar"].clone();
                if !mcp.is_null() {
                    assert_eq!(profile, "chausar-read-only");
                    assert_eq!(p["approvalPolicy"], "never");
                    assert_eq!(config["features"]["shell_tool"], false);
                    assert_eq!(config["permissions"][profile]["network"]["enabled"], false);
                    assert_eq!(
                        config["permissions"][profile]["filesystem"][p["cwd"].as_str().unwrap()],
                        "read"
                    );
                    let instructions = p["developerInstructions"].as_str().unwrap();
                    assert!(instructions.contains("files.write") && instructions.contains("terminals.run"));
                }
                ok(json!({"thread":{"id":"t"},"model":"m","activePermissionProfile":{"id":profile}}));
            }
            "turn/start" => {
                ok(json!({"turn":{"id":"u","status":"inProgress"}}));
                if !mcp.is_null() && !asked {
                    asked = true;
                    request(
                        &mcp,
                        "tools_call",
                        json!({"name":"terminals.run","input":{"command":COMMAND,"cwd":"notes"}}),
                    )
                    .await;
                    for name in ["draft", "final"] {
                        request(
                            &mcp,
                            "files_write",
                            json!({"path":format!("notes/{name}.txt"),"text":"Reviewed text"}),
                        )
                        .await;
                    }
                }
                println!(
                    "{}",
                    json!({"method":"turn/completed","params":{"threadId":"t","turn":{
                    "id":"u","status":"completed","items":[{"type":"agentMessage","id":"a","text":"OK"}]}}})
                );
            }
            method => panic!("unexpected {method}"),
        }
    }
}

async fn pending(c: &Ctx) -> Vec<Value> {
    c.call("approvals.list", json!({"state":"pending"})).await.unwrap().as_array().unwrap().clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn suggest_reviews_each_target_and_changing_access_does_not_answer_pending_cards() {
    let mut launch = Launch::new(
        std::env::current_exe().unwrap(),
        &["--exact", "fixture", "--nocapture", "--test-threads=1"],
    );
    launch.env.push(("CHAUSAR_FAKE_REVIEW".into(), "yes".into()));
    let providers = Providers::only(vec![(
        "second",
        "Second",
        ProviderKind::Program,
        Arc::new(Codex::new(Some(launch))),
    )]);
    let k =
        testkit::kernel(vec![Box::new(providers), Box::new(FilesModule::default()), Box::new(Agents)]).await;
    let c = testkit::owner(&k);
    c.call("providers.connect", json!({"id":"second","agreed":true})).await.unwrap();
    c.call("providers.allow_work", json!({"id":"second","allowed":true})).await.unwrap();
    c.call("files.write", json!({"path":"notes/draft.txt","text":"First draft"})).await.unwrap();
    let agent = c
        .call(
            "agents.create",
            json!({"name":"Asha","provider_id":"second","autonomy":"suggest","network":true}),
        )
        .await
        .unwrap();
    let chat = c.call("conversations.create", json!({"agent_ids":[agent["id"]]})).await.unwrap();
    let sent = c
        .call("messages.send", json!({"conversation_id":chat["id"],"text":"Prepare the notes."}))
        .await
        .unwrap();
    testkit::eventually("three separate cards", || {
        let r = c.read(|db| chausar_agents::run::get(db, sent["run_id"].as_str().unwrap())).unwrap();
        assert!(r.error.is_none(), "{:?}", r.error);
        r.state == RunState::Waiting && r.waiting.len() == 3
    })
    .await;
    c.call("agents.update", json!({"id":agent["id"],"autonomy":"autonomous"})).await.unwrap();
    let cards = pending(&c).await;
    assert_eq!(cards.len(), 3);
    let messages = c.call("messages.list", json!({"conversation_id":chat["id"]})).await.unwrap();
    for card in &cards {
        assert!(
            messages
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|m| m["parts"].as_array().unwrap())
                .any(|p| p["kind"] == "approval" && p["id"] == card["id"])
        );
    }
    let find = |name: &str| cards.iter().find(|a| a["input"]["path"] == name || a["tool"] == name).unwrap();
    let answer = |a: &Value, yes: bool| json!({"id":a["id"],"seen":a["facts"]["bound"],"approve":yes});
    let command = find("terminals.run");
    let shown = command["facts"]["shown"].to_string();
    assert!(shown.contains(COMMAND) && shown.contains("notes"));
    c.call("approvals.answer", answer(command, false)).await.unwrap();
    let draft = find("notes/draft.txt");
    let shown = draft["facts"]["shown"].to_string();
    assert!(shown.contains("First draft") && shown.contains("Reviewed text"));
    c.call("files.write", json!({"path":"notes/draft.txt","text":"Owner edit"})).await.unwrap();
    assert!(c.call("approvals.answer", answer(draft, true)).await.is_err());
    let file = find("notes/final.txt");
    c.call("approvals.answer", answer(file, true)).await.unwrap();
    assert!(c.call("approvals.answer", answer(file, true)).await.is_err());
    testkit::eventually("only the agreed file is written", || {
        c.read(|db| Ok(chausar_kernel::approval::get(db, file["id"].as_str().unwrap())?.state)).unwrap()
            == chausar_kernel::approval::ApprovalState::Done
    })
    .await;
    for (name, expected) in [("draft", "Owner edit"), ("final", "Reviewed text")] {
        let f = c.call("files.read", json!({"path":format!("notes/{name}.txt")})).await.unwrap();
        assert_eq!(f["text"], expected);
    }
    assert!(c.call("terminals.list", json!({})).await.unwrap().as_array().unwrap().is_empty());
    let remaining = pending(&c).await;
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0]["id"], draft["id"]);
    c.call("runs.stop", json!({"id":sent["run_id"]})).await.unwrap();
    assert!(pending(&c).await.is_empty());
    assert!(c.call("approvals.answer", answer(&remaining[0], true)).await.is_err());
    k.shutdown().await;
}
