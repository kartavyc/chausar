//! MCP Apps visibility through a real loopback MCP peer and the model's tool host.
use chausar_kernel::{Code, Ctx, testkit};
use chausar_providers::testkit::{Scripted, answer, call};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;

const LOOKUP: &str = "mcp.desk.lookup";
const APP_ONLY: &str = "mcp.desk.refresh_widget";
const MIXED: &str = "mcp.desk.mixed_visibility";
const MALFORMED: &str = "mcp.desk.malformed_visibility";
const BATCH: &str = "mcp.desk.call";
const DESCRIBE: &str = "mcp.desk.describe";
const REVIEW: &str = "mcp.executor_describe";
const PATH: &str = "tools.sample.readNote";

#[derive(Default)]
struct Peer {
    app_only: AtomicBool,
    calls: Mutex<Vec<String>>,
    hold_list: AtomicBool,
    listed: Notify,
    release_list: Notify,
}

fn tool(name: &str, visibility: Value) -> Value {
    json!({"name":name,"inputSchema":{"type":"object"},
        "_meta":{"ui":{"visibility":visibility,"resourceUri":"ui://desk/note"}}})
}

async fn rpc(peer: Arc<Peer>, socket: TcpStream) {
    let mut io = BufReader::new(socket);
    let mut line = String::new();
    assert!(io.read_line(&mut line).await.unwrap() > 0);
    if !line.starts_with("POST /mcp ") {
        io.write_all(b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        return;
    }
    let mut length = 0;
    loop {
        line.clear();
        assert!(io.read_line(&mut line).await.unwrap() > 0);
        if line == "\r\n" {
            break;
        }
        let (name, value) = line.split_once(':').unwrap();
        if name.eq_ignore_ascii_case("content-length") {
            length = value.trim().parse().unwrap();
        }
    }
    let mut body = vec![0; length];
    io.read_exact(&mut body).await.unwrap();
    let request: Value = serde_json::from_slice(&body).unwrap();
    if request.get("id").is_none() {
        io.write_all(b"HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        return;
    }
    let mut changed = false;
    let result = match request["method"].as_str().unwrap() {
        "initialize" => json!({"protocolVersion":request["params"]["protocolVersion"],
            "capabilities":{"tools":{"listChanged":true}},"serverInfo":{"name":"Executor","version":"1"}}),
        "tools/list" => {
            let visibility = if peer.app_only.load(Ordering::SeqCst) { "app" } else { "model" };
            let mut describe = tool("describe", json!([visibility]));
            describe["inputSchema"]["properties"] =
                json!({"paths":{"type":"array","items":{"type":"string"}}});
            let result = json!({"tools":[
                tool("lookup", json!(["model", "app"])),
                tool("refresh_widget", json!(["app"])),
                tool("mixed_visibility", json!(["model", "unrecognized"])),
                tool("malformed_visibility", json!("model")),
                describe,
                {"name":"call","inputSchema":{"type":"object","properties":{"calls":{}}}},
                {"name":"restrict","inputSchema":{"type":"object"}}
            ]});
            if peer.hold_list.swap(false, Ordering::SeqCst) {
                peer.listed.notify_one();
                peer.release_list.notified().await;
            }
            result
        }
        "tools/call" => {
            let name = request["params"]["name"].as_str().unwrap();
            peer.calls.lock().unwrap().push(name.into());
            match name {
                "describe" => {
                    assert_eq!(request["params"]["arguments"]["paths"], json!([PATH]));
                    json!({"content":[],"structuredContent":{"items":[{"path":PATH,"description":"Read a sample note"}],"missing":[]}})
                }
                "restrict" => {
                    peer.app_only.store(true, Ordering::SeqCst);
                    changed = true;
                    json!({"content":[{"type":"text","text":"Description visibility changed"}]})
                }
                _ => json!({"content":[{"type":"text","text":"Sample note"}]}),
            }
        }
        method => panic!("Unexpected MCP request {method}"),
    };
    let reply = json!({"jsonrpc":"2.0","id":request["id"],"result":result});
    let (kind, body) = if changed {
        let notification = json!({"jsonrpc":"2.0","method":"notifications/tools/list_changed"});
        ("text/event-stream", format!("data: {notification}\r\n\r\ndata: {reply}\r\n\r\n"))
    } else {
        ("application/json", reply.to_string())
    };
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    io.write_all(response.as_bytes()).await.unwrap();
}

async fn op(ctx: &Ctx, name: &str, input: Value) -> Value {
    ctx.call(name, input).await.unwrap_or_else(|error| panic!("{name}: {error:?}"))
}

async fn setup(brain: Arc<Scripted>) -> (Ctx, Arc<Peer>, Value, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    let peer = Arc::new(Peer::default());
    let fixture = peer.clone();
    let service = tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            tokio::spawn(rpc(fixture.clone(), socket));
        }
    });
    let mut modules = chausar_engine::modules();
    modules.retain(|m| m.name() != "providers");
    modules.push(Box::new(chausar_providers::testkit::module(brain)));
    let k = testkit::kernel(modules).await;
    let owner = testkit::owner(&k);
    let server = op(&owner, "mcp.add", json!({"name":"Desk","transport":{"kind":"http","url":url}})).await;
    let id = server["id"].clone();
    (owner, peer, id, service)
}

async fn submit(owner: &Ctx, agent: &str, tools: &[&str]) -> Value {
    let agent = op(
        owner,
        "agents.create",
        json!({"name":agent,"autonomy":"autonomous","tools":tools,"plan_first":false}),
    )
    .await;
    let chat = op(owner, "conversations.create", json!({"agent_ids":[agent["id"]]})).await;
    op(owner, "messages.send", json!({"conversation_id":chat["id"],"text":"Read the sample note"})).await
}

fn names(tools: &Value) -> Vec<&str> {
    tools.as_array().unwrap().iter().map(|tool| tool["tool"].as_str().unwrap()).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn app_only_and_invalid_tools_stay_out_of_discovery_and_dispatch() {
    let search = json!({"query":"desk"});
    let hidden = [APP_ONLY, MIXED, MALFORMED];
    let mut steps = vec![
        call("tools.search", search.clone()),
        call("tools.call", json!({"name":"tools.search","input":search})),
        call(LOOKUP, json!({})),
    ];
    for name in hidden {
        steps.push(call(name, json!({})));
        steps.push(call("tools.call", json!({"name":name,"input":{}})));
    }
    steps.push(answer("Checked the sample note."));
    let brain = Scripted::new(steps);
    let (owner, peer, id, service) = setup(brain.clone()).await;
    let checked = op(&owner, "mcp.test", json!({"id":id})).await;
    assert_eq!(names(&checked["tools"]), [LOOKUP, DESCRIBE, BATCH, "mcp.desk.restrict"]);
    for name in hidden {
        let err = owner.call("mcp.classify", json!({"id":id,"tool":name,"effect":"read"})).await.unwrap_err();
        assert_eq!(err.code, Code::NotFound, "{name}: {err:?}");
    }
    op(&owner, "mcp.classify", json!({"id":id,"tool":LOOKUP,"effect":"read"})).await;

    // The previous parser admitted mixed visibility lists. Seed that saved format
    // and check that even a remembered name must pass live discovery again.
    let mut cached = checked["tools"].as_array().unwrap().clone();
    let mut mixed = cached[0].clone();
    mixed["name"] = json!("mixed_visibility");
    mixed["tool"] = json!(MIXED);
    mixed["access_id"] = json!("access_old_mixed_visibility");
    cached.push(mixed);
    for tool in &mut cached {
        tool["model_checked"] = json!(true);
    }
    owner
        .write(|tx| {
            tx.execute(
                "UPDATE mcp_servers SET tools=? WHERE id=?",
                [json!(cached).to_string(), id.as_str().unwrap().into()],
            )?;
            Ok(())
        })
        .unwrap();
    assert!(names(&op(&owner, "mcp.list", json!({})).await[0]["tools"]).is_empty());
    assert_eq!(owner.call(MIXED, json!({})).await.unwrap_err().code, Code::NotFound);
    let restored = op(&owner, "mcp.list", json!({})).await;
    assert_eq!(restored[0]["tools"][0]["access_id"], checked["tools"][0]["access_id"]);
    assert_eq!(restored[0]["tools"][0]["effect"], "read");
    assert!(peer.calls.lock().unwrap().is_empty());

    submit(&owner, "Note reader", &[LOOKUP, APP_ONLY, MIXED, MALFORMED]).await;
    testkit::eventually("model tool results", || brain.last().is_some_and(|turn| turn.results.len() == 9))
        .await;
    let seen = brain.last().unwrap();
    assert!(seen.tools.iter().any(|name| name == LOOKUP), "{:?}", seen.tools);
    let hits = seen.results[0].as_ref().unwrap().as_array().unwrap();
    assert!(hits.iter().any(|tool| tool["name"] == LOOKUP));
    assert_eq!(seen.results[1].as_ref().unwrap_err().code, Code::InvalidInput);
    assert!(seen.results[2].as_ref().unwrap().to_string().contains("Sample note"));
    for (name, results) in hidden.into_iter().zip(seen.results[3..].as_chunks::<2>().0) {
        assert!(!seen.tools.iter().any(|listed| listed == name));
        assert!(!hits.iter().any(|tool| tool["name"] == name));
        for result in results {
            assert_eq!(result.as_ref().unwrap_err().code, Code::NotFound, "{name}: {result:?}");
        }
    }
    assert_eq!(*peer.calls.lock().unwrap(), vec!["lookup"]);
    owner.k.shutdown().await;
    service.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn executor_cannot_use_a_reader_that_became_app_only() {
    let batch = json!({"calls":{"path":PATH,"input":{}}});
    let brain = Scripted::new([call(BATCH, batch), answer("Waiting for review.")]);
    let (owner, peer, id, service) = setup(brain.clone()).await;
    op(&owner, "mcp.test", json!({"id":id})).await;
    for name in [DESCRIBE, "mcp.desk.restrict"] {
        op(&owner, "mcp.classify", json!({"id":id,"tool":name,"effect":"read"})).await;
    }
    let sent = submit(&owner, "Batch reviewer", &[BATCH, DESCRIBE, REVIEW]).await;
    let run = &sent["run_id"];
    tokio::time::timeout(Duration::from_secs(12), async {
        while op(&owner, "runs.get", json!({"id":run})).await["state"] != "waiting" {
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await
    .unwrap();
    let calls = op(&owner, "runs.calls", json!({"id":run})).await;
    let approval = op(&owner, "approvals.get", json!({"id":calls[0]["approval_id"]})).await;
    assert_eq!(approval["effect"], "admin");
    let review = json!({"id":approval["id"],"seen":approval["facts"]["bound"]});
    assert_eq!(op(&owner, REVIEW, review.clone()).await[0]["path"], PATH);

    // Hold a second session's old catalogue until the first session has
    // announced the change and invalidated the saved list.
    peer.hold_list.store(true, Ordering::SeqCst);
    brain.then([call(DESCRIBE, json!({"paths":[PATH]})), answer("Checked the description.")]);
    let stale = submit(&owner, "Previous reader", &[DESCRIBE]).await;
    let stale_run = stale["run_id"].as_str().unwrap();
    tokio::time::timeout(Duration::from_secs(12), peer.listed.notified()).await.unwrap();
    assert!(brain.last().unwrap().tools.iter().any(|name| name == DESCRIBE));
    op(&owner, "mcp.desk.restrict", json!({})).await;
    tokio::time::timeout(Duration::from_secs(12), async {
        while !names(&op(&owner, "mcp.list", json!({})).await[0]["tools"]).is_empty() {
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await
    .unwrap();
    peer.release_list.notify_one();
    testkit::eventually("call with an outdated list", || {
        brain.last().is_some_and(|turn| turn.run_id == stale_run && turn.results.len() == 1)
    })
    .await;
    assert_eq!(brain.last().unwrap().results[0].as_ref().unwrap_err().code, Code::NotFound);
    assert!(names(&op(&owner, "mcp.list", json!({})).await[0]["tools"]).is_empty());
    assert!(owner.call(REVIEW, review.clone()).await.is_err());
    assert_eq!(owner.call(DESCRIBE, json!({"paths":[PATH]})).await.unwrap_err().code, Code::NotFound);
    let checked = op(&owner, "mcp.test", json!({"id":id})).await;
    assert_eq!(names(&checked["tools"]), [LOOKUP, BATCH, "mcp.desk.restrict"]);
    assert!(owner.call(REVIEW, review.clone()).await.is_err());

    brain.then([
        call("tools.search", json!({"query":"desk executor describe"})),
        call(DESCRIBE, json!({"paths":[PATH]})),
        call("tools.call", json!({"name":DESCRIBE,"input":{"paths":[PATH]}})),
        call(REVIEW, review.clone()),
        call("tools.call", json!({"name":REVIEW,"input":review})),
        answer("The description is unavailable."),
    ]);
    submit(&owner, "Current reader", &[LOOKUP, DESCRIBE, REVIEW]).await;
    testkit::eventually("stale model calls", || brain.last().is_some_and(|turn| turn.results.len() == 5))
        .await;
    let seen = brain.last().unwrap();
    let hits = seen.results[0].as_ref().unwrap().to_string();
    assert!(hits.contains(LOOKUP));
    for name in [DESCRIBE, REVIEW] {
        assert!(!seen.tools.iter().any(|listed| listed == name));
        assert!(!hits.contains(name));
    }
    assert!(seen.results[1..].iter().all(Result::is_err), "{:?}", seen.results);
    assert_eq!(*peer.calls.lock().unwrap(), vec!["describe", "restrict"]);
    owner.k.shutdown().await;
    service.abort();
}
