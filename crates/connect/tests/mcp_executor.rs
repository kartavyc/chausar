//! Only a loopback MCP peer and the in-memory scripted chat provider.
mod common;

use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::post,
};
use chausar_kernel::{Code, Ctx, testkit};
use chausar_providers::testkit::{Scripted, answer, call};
use common::{kernel, serve};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio::sync::Notify;

const TOOL: &str = "mcp.desk.call";
const LOOKUP: &str = "mcp.executor_describe";
const PATH: &str = "tools.demo.renameNote";

#[derive(Default)]
struct Peer {
    name: Mutex<Option<String>>,
    calls: Mutex<Vec<Value>>,
    reply: Mutex<Option<Value>>,
    pause: Mutex<bool>,
    release: Notify,
}

async fn rpc(State(peer): State<Arc<Peer>>, Json(msg): Json<Value>) -> Response {
    let result = match msg["method"].as_str() {
        Some("initialize") => json!({"protocolVersion":"2025-11-25","capabilities":{"tools":{}},
            "serverInfo":{"name":peer.name.lock().unwrap().as_deref().unwrap_or("Executor"),"version":"1"}}),
        Some("notifications/initialized") => return StatusCode::ACCEPTED.into_response(),
        Some("tools/list") => json!({"tools":[
            {"name":"call","inputSchema":{"type":"object","properties":{"calls":{}}}},
            {"name":"describe","annotations":{"readOnlyHint":true},"inputSchema":{"type":"object","properties":{"paths":{"type":"array","items":{"type":"string"}}}}},
        ]}),
        Some("tools/call") => {
            let params = &msg["params"];
            peer.calls.lock().unwrap().push(json!([params["name"], params["arguments"]]));
            if params["name"] == "describe" {
                let pause = *peer.pause.lock().unwrap();
                if pause {
                    peer.release.notified().await;
                }
                let items: Vec<_> = params["arguments"]["paths"].as_array().unwrap().iter().rev().map(|path|
                    json!({"path":path,"description":format!("About {}",path.as_str().unwrap()),"internal":"hidden"})
                ).collect();
                peer.reply
                    .lock()
                    .unwrap()
                    .clone()
                    .unwrap_or_else(|| json!({"content":[],"structuredContent":{"items":items,"missing":[]}}))
            } else {
                assert_eq!(params["name"], "call");
                json!({"content":[{"type":"text","text":"recorded once"}]})
            }
        }
        _ => return StatusCode::BAD_REQUEST.into_response(),
    };
    Json(json!({"jsonrpc":"2.0","id":msg["id"],"result":result})).into_response()
}

async fn install(owner: &Ctx, classify: bool) -> (Arc<Peer>, Value) {
    let peer = Arc::new(Peer::default());
    let base = serve(Router::new().route("/mcp", post(rpc)).with_state(peer.clone())).await;
    let added = owner
        .call("mcp.add", json!({"name":"Desk","transport":{"kind":"http","url":format!("{base}/mcp")}}))
        .await
        .unwrap();
    let id = added["id"].clone();
    owner.call("mcp.test", json!({"id":id})).await.unwrap();
    if classify {
        owner.call("mcp.classify", json!({"id":id,"tool":"describe","effect":"fetch"})).await.unwrap();
    }
    (peer, id)
}

fn input() -> Value {
    json!({"calls":{"path":PATH,"input":{"text":"Keep this private until approval"}}})
}

async fn ask(agent: &Ctx, input: Value) -> Value {
    let e = agent.call(TOOL, input).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
    let id = e.data.unwrap()["approval_id"].clone();
    json!({"id":id,"seen":testkit::seen(&id)})
}

async fn wait_for(owner: &Ctx, run: &Value, state: &str) {
    testkit::eventually(state, || {
        let current = futures::executor::block_on(owner.call("runs.get", json!({"id":run}))).unwrap();
        current["state"] == state
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn lookup_leaves_the_chat_paused_and_one_real_answer_resumes_the_original_request_once() {
    let brain = Scripted::new([call(TOOL, input()), answer("Waiting for review.")]);
    let k = testkit::kernel(vec![
        Box::new(chausar_providers::testkit::module(brain.clone())),
        Box::new(chausar_agents::Agents),
        Box::new(chausar_connect::Connect::default()),
    ])
    .await;
    let owner = testkit::owner(&k);
    let (peer, _) = install(&owner, true).await;
    let chat = owner.call("conversations.create", json!({})).await.unwrap();
    owner
        .call(
            "agents.update",
            json!({"id":chat["agent_ids"][0],"autonomy":"autonomous","tools":[TOOL],"plan_first":false}),
        )
        .await
        .unwrap();
    let sent = owner
        .call("messages.send", json!({"conversation_id":chat["id"],"text":"Rename the sample note."}))
        .await
        .unwrap();
    let run = &sent["run_id"];
    wait_for(&owner, run, "waiting").await;
    let calls = owner.call("runs.calls", json!({"id":run})).await.unwrap();
    let id = &calls[0]["approval_id"];
    let req = owner.call("approvals.get", json!({"id":id})).await.unwrap();
    assert_eq!(req["input"], input());
    assert_eq!(req["effect"], "admin");
    assert!(peer.calls.lock().unwrap().is_empty());
    let seen = &req["facts"]["bound"];
    let lookup = json!({"id":id,"seen":seen});
    let details = owner.call(LOOKUP, lookup.clone()).await.unwrap();
    assert_eq!(details, json!([{"path":PATH,"description":format!("About {PATH}")}]));
    assert_eq!(owner.call("runs.get", json!({"id":run})).await.unwrap()["state"], "waiting");
    assert_eq!(*peer.calls.lock().unwrap(), vec![json!(["describe",{"paths":[PATH]}])]);
    brain.then([answer("The original step finished.")]);
    let yes = json!({"id":id,"seen":seen,"approve":true,"remember":"no"});
    owner.call("approvals.answer", yes.clone()).await.unwrap();
    wait_for(&owner, run, "done").await;
    assert!(owner.call("approvals.answer", yes).await.is_err());
    assert!(owner.call(LOOKUP, lookup).await.is_err());
    assert_eq!(owner.call("approvals.get", json!({"id":id})).await.unwrap()["state"], "done");
    assert_eq!(
        *peer.calls.lock().unwrap(),
        vec![json!(["describe",{"paths":[PATH]}]), json!(["call", input()])]
    );
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn unknown_methods_stale_decisions_and_unclassified_tools_cannot_send_paths() {
    let k = kernel(None).await;
    let (owner, agent) = (testkit::owner(&k), testkit::agent(&k, "desk"));
    let (peer, id) = install(&owner, false).await;
    let review = ask(&agent, input()).await;
    assert!(owner.call(LOOKUP, review.clone()).await.is_err());
    owner.call("mcp.classify", json!({"id":id,"tool":"describe","effect":"fetch"})).await.unwrap();
    assert!(owner.call(LOOKUP, review.clone()).await.is_err());
    let yes = json!({"id":review["id"],"seen":review["seen"],"approve":true});
    assert_eq!(owner.call("approvals.answer", yes).await.unwrap_err().code, Code::Conflict);
    let seen = testkit::seen(&review["id"]);
    let live = json!({"id":review["id"],"seen":seen});
    for key in ["method", "paths", "tool", "server_id", "arguments"] {
        let mut bad = live.clone();
        bad[key] = json!("call");
        assert!(owner.call(LOOKUP, bad).await.is_err());
    }
    assert!(owner.clone().with_remote_origin(true).call(LOOKUP, live.clone()).await.is_err());
    assert!(agent.call(LOOKUP, live.clone()).await.is_err());
    for bad in [
        json!({"calls":[]}),
        json!({"calls":{"path":"tools.demo.\u{202e}rename","input":{}}}),
        json!({"calls":{"path":"tools.demo.rename()","input":{}}}),
        json!({"calls":input()["calls"],"code":"unexpected"}),
    ] {
        assert!(agent.call(TOOL, bad).await.is_err());
    }
    owner.call("mcp.remove", json!({"id":id})).await.unwrap();
    let (other, _) = install(&owner, true).await;
    assert!(owner.call(LOOKUP, live).await.is_err());
    assert!(peer.calls.lock().unwrap().is_empty());
    assert!(other.calls.lock().unwrap().is_empty());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn paths_are_deduplicated_in_groups_of_twenty_and_reexpanded_in_request_order() {
    let k = kernel(None).await;
    let owner = testkit::owner(&k);
    let (peer, _) = install(&owner, true).await;
    let calls: Vec<_> =
        (0..21).chain([0]).map(|i| json!({"path":format!("tools.demo.note{i}"),"input":{"id":i}})).collect();
    let review = ask(&testkit::agent(&k, "desk"), json!({"calls":calls})).await;
    let result = owner.call(LOOKUP, review).await.unwrap();
    let descriptions = result.as_array().unwrap();
    assert_eq!(descriptions.len(), calls.len());
    for (item, call) in descriptions.iter().zip(&calls) {
        assert_eq!(item["path"], call["path"]);
        assert!(item.get("internal").is_none());
    }
    {
        let wire = peer.calls.lock().unwrap();
        assert_eq!(wire.len(), 2);
        assert_eq!(wire[0][1]["paths"].as_array().unwrap().len(), 20);
        assert_eq!(wire[1], json!(["describe",{"paths":["tools.demo.note20"]}]));
    }
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_exact_description_sets_are_displayed_and_declining_discards_an_inflight_read() {
    let k = kernel(None).await;
    let owner = testkit::owner(&k);
    let (peer, _) = install(&owner, true).await;
    let review = ask(&testkit::agent(&k, "desk"), input()).await;
    let data = json!({"items":[{"path":PATH}],"missing":[]});
    let block = json!({"type":"text","text":data.to_string()});
    *peer.reply.lock().unwrap() = Some(json!({"content":[block]}));
    assert_eq!(owner.call(LOOKUP, review.clone()).await.unwrap()[0]["path"], PATH);
    for bad in [
        json!({"content":[block,block]}),
        json!({"content":[block],"isError":true}),
        json!({"content":[block],"structuredContent":{"items":[],"missing":[PATH]}}),
        json!({"content":[],"structuredContent":{"items":[{"path":"tools.demo.other"}],"missing":[]}}),
        json!({"content":[],"structuredContent":{"items":[{"path":PATH},{"path":PATH}],"missing":[]}}),
        json!({"content":[],"structuredContent":{"items":[{"path":PATH,"description":"\u{202e}hidden"}],"missing":[]}}),
    ] {
        *peer.reply.lock().unwrap() = Some(bad);
        assert!(owner.call(LOOKUP, review.clone()).await.is_err());
    }
    *peer.reply.lock().unwrap() = None;
    *peer.pause.lock().unwrap() = true;
    let (c, i) = (owner.clone(), review.clone());
    let read = tokio::spawn(async move { c.call(LOOKUP, i).await });
    testkit::eventually("metadata lookup", || peer.calls.lock().unwrap().len() == 8).await;
    owner.call("approvals.answer", json!({"id":review["id"],"approve":false})).await.unwrap();
    peer.release.notify_one();
    assert!(read.await.unwrap().is_err());
    assert!(peer.calls.lock().unwrap().iter().all(|request| request[0] == "describe"));
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_replacement_peer_with_the_same_tool_definitions_cannot_receive_a_read_or_an_approved_call() {
    let k = kernel(None).await;
    let owner = testkit::owner(&k);
    let (peer, id) = install(&owner, true).await;
    let review = ask(&testkit::agent(&k, "desk"), input()).await;
    owner.call(LOOKUP, review.clone()).await.unwrap();
    *peer.name.lock().unwrap() = Some("Other service".into());
    common::hub(&k).mcp.stop(id.as_str().unwrap()).await;
    assert!(owner.call(LOOKUP, review.clone()).await.is_err());
    let yes = json!({"id":review["id"],"approve":true,"seen":review["seen"]});
    owner.call("approvals.answer", yes).await.unwrap();
    let id = review["id"].as_str().unwrap();
    testkit::eventually("refusal to dispatch to changed peer", || {
        owner.read(|db| chausar_kernel::approval::get(db, id)).unwrap().state
            == chausar_kernel::approval::ApprovalState::Failed
    })
    .await;
    assert_eq!(*peer.calls.lock().unwrap(), vec![json!(["describe",{"paths":[PATH]}])]);
    k.shutdown().await;
}
