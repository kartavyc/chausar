//! Form answers are ephemeral and can only reach the live request that asked for them.
mod common;
#[path = "mcp_forms/rounds.rs"]
mod rounds;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response, Sse, sse::Event};
use axum::routing::post;
use axum::{Json, Router, extract::State};
use chausar_kernel::approval::{self, ApprovalState};
use chausar_kernel::{Actor, Autonomy, Code, Ctx, Kernel, Reach, Role, testkit};
use common::*;
use serde_json::{Value, json};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::oneshot;

const TOOL: &str = "mcp.research.lookup";
async fn local() -> (Kernel, Ctx, Value) {
    local_at(None).await
}
async fn local_at(version: Option<&str>) -> (Kernel, Ctx, Value) {
    let k = kernel(None).await;
    let c = testkit::owner(&k);
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/mcp_form.py");
    let args = [Some(script), version].into_iter().flatten().collect::<Vec<_>>();
    let s = c
        .call(
            "mcp.add",
            json!({"name":"research","transport":{"kind":"stdio","command":"python3","args":args}}),
        )
        .await
        .unwrap();
    let id = json!({"id":s["id"]});
    c.call("mcp.test", id.clone()).await.unwrap();
    c.call("mcp.classify", json!({"id":s["id"],"tool":"lookup","effect":"fetch"})).await.unwrap();
    (k, c, id)
}
fn start(c: Ctx) -> tokio::task::JoinHandle<chausar_kernel::Result<Value>> {
    start_with(c, json!({}))
}
fn start_with(c: Ctx, input: Value) -> tokio::task::JoinHandle<chausar_kernel::Result<Value>> {
    tokio::spawn(async move { c.call(TOOL, input).await })
}
async fn wait_for(c: &Ctx, server: Option<&str>) -> Value {
    let until = tokio::time::Instant::now() + Duration::from_secs(20);
    while tokio::time::Instant::now() < until {
        let rows = c.call("mcp.forms", json!({})).await.unwrap();
        if let Some(row) =
            rows.as_array().unwrap().iter().find(|r| server.is_none_or(|id| r["server_id"] == id))
        {
            return row.clone();
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("tool did not ask");
}
fn reply(form: &Value) -> Value {
    json!({"id":form["id"],"accept":true,"values":{"region":"North","count":2,"archive":false,"notes":"sample-note-573"}})
}

#[tokio::test(flavor = "multi_thread")]
async fn local_form_is_scoped_validated_and_single_use() {
    let (k, c, _) = local().await;
    let work = start(testkit::agent(&k, "lookup"));
    let f = wait_for(&c, None).await;
    assert_eq!(f["server"], "research");
    assert_eq!(f["fields"].as_array().unwrap().len(), 4);
    let answer = reply(&f);
    let wrong = k.ctx(Actor::Owner, Some("wrong"));
    assert_eq!(wrong.call("mcp.forms", json!({})).await.unwrap(), json!([]));
    assert!(wrong.call("mcp.answer_form", answer.clone()).await.is_err());
    let ws = c.workspace().unwrap();
    for autonomy in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let workflow = k.ctx(
            Actor::Workflow {
                workflow_id: "wf".into(),
                run_id: "run".into(),
                step: None,
                reach: Some(Reach { autonomy, agents: vec!["lookup".into()], tools: None, author: None }),
            },
            Some(ws),
        );
        let member = k.ctx(Actor::Person { device_id: "other".into(), role: Role::Member }, Some(ws));
        for caller in [workflow, member, testkit::agent(&k, "lookup")] {
            assert!(caller.call("mcp.forms", json!({})).await.is_err());
            assert!(caller.call("mcp.answer_form", answer.clone()).await.is_err());
        }
    }
    for (key, value) in [
        ("extra", json!("unexpected")),
        ("count", json!(1.5)),
        ("count", json!(7)),
        ("archive", json!("false")),
        ("region", json!("east")),
        ("notes", json!("https://example.invalid")),
    ] {
        let mut bad = answer.clone();
        bad["values"][key] = value;
        assert!(c.call("mcp.answer_form", bad).await.is_err());
    }
    let (one, two) =
        tokio::join!(c.call("mcp.answer_form", answer.clone()), c.call("mcp.answer_form", answer));
    assert_ne!(one.is_ok(), two.is_ok(), "{one:?} {two:?}");
    assert_eq!(work.await.unwrap().unwrap()["text"], "accept");
    assert_eq!(c.call("mcp.forms", json!({})).await.unwrap(), json!([]));
    assert!(!in_db(&k, "sample-note-573"), "answer leaked into history");
    assert!(in_db(&k, "mcp.answer_form"), "there should be a redacted receipt");
    let work = start(c.clone());
    let f = wait_for(&c, None).await;
    c.call("mcp.answer_form", json!({"id":f["id"],"accept":false})).await.unwrap();
    assert_eq!(work.await.unwrap().unwrap()["text"], "decline");
    for mode in ["secret", "url", "private"] {
        let r = c.call(TOOL, json!({"mode":mode})).await.unwrap();
        assert!(matches!(r["text"].as_str(), Some("decline" | "rejected")), "{r}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn titled_and_multiple_choices_use_wire_values_and_validate_bounds() {
    let (k, c, _) = local_at(Some("2025-11-25")).await;
    let work = start_with(c.clone(), json!({"mode":"rich"}));
    let f = wait_for(&c, None).await;
    let fields = f["fields"].as_array().unwrap();
    let field = |key: &str| fields.iter().find(|f| f["name"] == key).unwrap();
    assert_eq!(fields[0]["name"], "region", "the schema's field order is preserved");
    assert_eq!(
        field("region")["choice_titles"],
        json!({"north":"Northern region","south":"Southern region"})
    );
    assert_eq!(field("topics")["kind"], "multi_choice");
    assert_eq!(field("topics")["choice_titles"]["brief"], "Brief summary");
    assert_eq!(field("topics")["default_value"], json!(["brief"]));
    assert_eq!(field("topics")["min"].as_f64(), Some(1.0));
    assert_eq!(field("topics")["max"].as_f64(), Some(2.0));
    assert_eq!(field("formats")["choices"], json!(["Text", "Table"]));
    assert!(field("formats").get("default_value").is_none());
    assert_eq!(field("archive")["default_value"], false);
    assert_eq!(field("score")["default_value"].as_f64(), Some(0.0));
    assert_eq!(field("notes")["default_value"], "sample");
    assert!(field("hint").get("default_value").is_none());
    assert!(!work.is_finished());

    let values = json!({"region":"north","topics":["brief","details"],"count":2,"archive":false,
                        "notes":"sample-note-573","formats":[],"score":0});
    for (name, invalid) in [
        ("region", json!("Northern region")),
        ("topics", json!("brief")),
        ("topics", json!([])),
        ("topics", json!(["brief", "brief"])),
        ("topics", json!(["brief", "details", "related"])),
        ("topics", json!(["brief", "unknown"])),
        ("topics", json!(["brief", null])),
        ("notes", json!("x")),
        ("score", json!(-0.51)),
        ("formats", json!(["Unknown"])),
    ] {
        let mut bad = values.clone();
        bad[name] = invalid;
        assert!(c.call("mcp.answer_form", json!({"id":f["id"],"accept":true,"values":bad})).await.is_err());
    }
    assert!(!work.is_finished());
    c.call("mcp.answer_form", json!({"id":f["id"],"accept":true,"values":values})).await.unwrap();
    assert_eq!(work.await.unwrap().unwrap()["text"], "accept");
    assert!(!in_db(&k, "sample-note-573"));

    let work = start_with(c.clone(), json!({"mode":"empty"}));
    let f = wait_for(&c, None).await;
    assert!(!work.is_finished());
    c.call("mcp.answer_form", json!({"id":f["id"],"accept":true,"values":{}})).await.unwrap();
    assert_eq!(work.await.unwrap().unwrap()["text"], "accept");
    for mode in ["unsafe-title", "impossible"] {
        assert_declined(&c, json!({"mode":mode})).await;
    }
}

async fn assert_declined(c: &Ctx, input: Value) {
    let result = tokio::time::timeout(Duration::from_secs(10), c.call(TOOL, input)).await.unwrap().unwrap();
    assert_eq!(result["text"], "decline");
    assert_eq!(c.call("mcp.forms", json!({})).await.unwrap(), json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn forms_follow_the_negotiated_protocol_version() {
    let (_, c, _) = local_at(Some("2025-06-18")).await;
    let work = start(c.clone());
    let f = wait_for(&c, None).await;
    let region = &f["fields"][0];
    assert_eq!(region["name"], "region");
    assert_eq!(region["choice_titles"]["North"], "Northern region");
    assert_eq!(region["default_value"], "South");
    c.call("mcp.answer_form", reply(&f)).await.unwrap();
    assert_eq!(work.await.unwrap().unwrap()["text"], "accept");
    assert_declined(&c, json!({"mode":"rich"})).await;

    let (_, older, _) = local_at(Some("2025-03-26")).await;
    assert_declined(&older, json!({})).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_disconnect_overlap_and_reclassification_close_the_question() {
    for reason in ["stop", "disconnect", "overlap", "changed", "policy"] {
        let (k, c, id) = local().await;
        let caller = testkit::agent(&k, "lookup");
        let work = start(caller.clone());
        let f = wait_for(&c, None).await;
        match reason {
            "stop" => caller.cancel.cancel(),
            "disconnect" => {
                c.call("mcp.set_enabled", json!({"id":id["id"],"enabled":false})).await.unwrap();
            }
            "overlap" => {
                c.call("mcp.test", id.clone()).await.unwrap();
            }
            "policy" => {
                c.call(
                    "permissions.save",
                    json!({"policy":{"title":"No lookups","rule":"deny","scope":{"tools":[TOOL]}}}),
                )
                .await
                .unwrap();
            }
            _ => {
                c.call("mcp.classify", json!({"id":id["id"],"tool":"lookup","effect":"send"})).await.unwrap();
            }
        }
        assert!(c.call("mcp.answer_form", reply(&f)).await.is_err(), "{reason}");
        let result = tokio::time::timeout(Duration::from_secs(3), work).await.unwrap().unwrap();
        if let Ok(out) = result {
            assert_ne!(out["text"], "accept");
        }
        assert_eq!(c.call("mcp.forms", json!({})).await.unwrap(), json!([]));
    }
}

async fn classify(c: &Ctx, id: &Value, effect: &str) {
    c.call("mcp.classify", json!({"id":id["id"],"tool":"lookup","effect":effect})).await.unwrap();
}

fn reviewed(f: &Value) -> Value {
    let mut answer = reply(f);
    answer["reviewed_write"] = f["write"]["effect"].clone();
    answer
}

#[tokio::test(flavor = "multi_thread")]
async fn writes_require_review_of_the_live_action_and_never_repeat_it() {
    let (k, c, id) = local().await;
    for effect in ["write", "send", "publish"] {
        classify(&c, &id, effect).await;
        let input = json!({"mode":effect});
        let work = start_with(c.clone(), input.clone());
        let f = wait_for(&c, None).await;
        assert_eq!(f["write"]["effect"], effect);
        assert_eq!(f["write"]["arguments"]["mode"], input["mode"].to_string());
        let remote = c.clone().with_remote_origin(true);
        assert_eq!(remote.call("mcp.forms", json!({})).await.unwrap(), json!([]));
        assert!(remote.call("mcp.answer_form", reviewed(&f)).await.is_err());
        assert!(c.call("mcp.answer_form", reply(&f)).await.is_err());
        let mut wrong = reviewed(&f);
        wrong["reviewed_write"] = json!("read");
        assert!(c.call("mcp.answer_form", wrong).await.is_err());
        assert!(!work.is_finished());
        c.call("mcp.answer_form", reviewed(&f)).await.unwrap();
        assert!(c.call("mcp.answer_form", reviewed(&f)).await.is_err());
        assert_eq!(work.await.unwrap().unwrap()["text"], "accept");
        assert_eq!(c.call("mcp.forms", json!({})).await.unwrap(), json!([]));
        if effect != "write" {
            let replay = tokio::time::timeout(Duration::from_secs(5), c.call(TOOL, input)).await.unwrap();
            assert_eq!(replay.unwrap()["text"], "accept");
        }
    }
    assert!(!in_db(&k, "sample-note-573"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_write_result_stays_uncertain_after_answering() {
    let (_, c, id) = local().await;
    classify(&c, &id, "send").await;
    let input = json!({"mode":"lost"});
    let work = start_with(c.clone(), input.clone());
    let f = wait_for(&c, None).await;
    c.call("mcp.answer_form", reviewed(&f)).await.unwrap();
    let err = tokio::time::timeout(Duration::from_secs(5), work).await.unwrap().unwrap().unwrap_err();
    assert_eq!(err.code, Code::Uncertain);
    assert_eq!(c.call(TOOL, input).await.unwrap_err().code, Code::Uncertain);
    assert!(c.call("mcp.answer_form", reviewed(&f)).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_approved_send_still_needs_a_separate_answer_and_obeys_new_denials() {
    for (follow_up, deny) in [(false, true), (true, true), (true, false)] {
        let (k, c, id) = local().await;
        classify(&c, &id, "send").await;
        let agent = testkit::agent(&k, "lookup");
        let mode = if follow_up { "approved-rounds" } else { "approved" };
        let input = json!({"mode":mode});
        let err = agent.call(TOOL, input).await.unwrap_err();
        assert_eq!(err.code, Code::ApprovalRequired);
        let data = err.data.unwrap();
        let aid = data["approval_id"].as_str().unwrap();
        let request = || c.read(|db| approval::get(db, aid)).unwrap();
        assert_eq!(request().state, ApprovalState::Pending);
        assert_eq!(c.call("mcp.forms", json!({})).await.unwrap(), json!([]));
        c.call("approvals.answer", json!({"id":aid,"approve":true,"seen":request().facts.bound}))
            .await
            .unwrap();
        let f = wait_for(&c, None).await;
        assert_eq!(f["write"]["effect"], "send");
        assert!(agent.call("mcp.answer_form", reviewed(&f)).await.is_err());
        let answer = if follow_up {
            c.call("mcp.answer_form", reviewed(&f)).await.unwrap();
            let next = wait_for(&c, None).await;
            assert_eq!(next["round"], 2);
            assert_eq!(next["write"], f["write"]);
            assert_eq!(next["run_id"], f["run_id"]);
            assert!(c.call("mcp.answer_form", reviewed(&f)).await.is_err());
            let mut answer = reviewed(&next);
            answer["values"] = json!({"notes":"milestone-42"});
            assert!(agent.call("mcp.answer_form", answer.clone()).await.is_err());
            answer
        } else {
            reviewed(&f)
        };
        if deny {
            c.call(
                "permissions.save",
                json!({"policy":{"title":"Stop tool","rule":"deny","scope":{"tools":[TOOL]}}}),
            )
            .await
            .unwrap();
        }
        assert_eq!(c.call("mcp.answer_form", answer).await.is_err(), deny);
        testkit::eventually("tool completion", || request().result.is_some()).await;
        let out = request().result.unwrap();
        assert_eq!(out["text"], if deny { "cancel" } else { "accept" }, "{out}");
        assert!(!in_db(&k, "sample-note-573"));
        assert!(!in_db(&k, "milestone-42"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn ordinary_allowances_never_approve_extra_input_and_a_stopped_write_cannot_resume() {
    let (k, c, id) = local().await;
    let server =
        c.call("mcp.classify", json!({"id":id["id"],"tool":"lookup","effect":"send"})).await.unwrap();
    c.call("permissions.save", json!({"policy":{
        "title":"One send","rule":"allow","scope":{"tools":[TOOL],"object_ids":[server["tools"][0]["access_id"]]},
        "limits":{"count_per_day":1}
    }})).await.unwrap();
    let agent = testkit::agent(&k, "lookup");
    let out = tokio::time::timeout(Duration::from_secs(10), agent.call(TOOL, json!({"mode":"standing"})))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(out["text"], "decline");
    assert_eq!(c.call("mcp.forms", json!({})).await.unwrap(), json!([]));

    let caller = testkit::owner(&k);
    let work = start(caller.clone());
    let f = wait_for(&c, None).await;
    caller.cancel.cancel();
    assert!(c.call("mcp.answer_form", reviewed(&f)).await.is_err());
    let out = tokio::time::timeout(Duration::from_secs(5), work).await.unwrap().unwrap();
    if let Ok(answer) = out {
        assert_ne!(answer["text"], "accept");
    }
    assert_eq!(c.call("mcp.forms", json!({})).await.unwrap(), json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn unsupported_writes_and_private_questions_stay_closed() {
    let (_, c, id) = local().await;
    for effect in ["act", "admin", "delete", "spend"] {
        classify(&c, &id, effect).await;
        assert_declined(&c, json!({"mode":effect})).await;
    }
    classify(&c, &id, "send").await;
    for mode in ["private", "secret", "session", "https://example.invalid"] {
        assert_declined(&c, json!({"mode":mode})).await;
    }
    let url = c.call(TOOL, json!({"mode":"url"})).await.unwrap();
    assert!(matches!(url["text"].as_str(), Some("decline" | "rejected")));
    let work = start(c.clone());
    let f = wait_for(&c, None).await;
    c.call("mcp.answer_form", json!({"id":f["id"],"accept":false})).await.unwrap();
    assert_eq!(work.await.unwrap().unwrap()["text"], "decline");
}

type Link = Arc<Mutex<std::collections::HashMap<&'static str, oneshot::Sender<Value>>>>;
async fn remote(State(link): State<Link>, headers: HeaderMap, body: String) -> Response {
    let region = match headers.get("authorization").and_then(|v| v.to_str().ok()) {
        Some("Bearer local-demo") => "North",
        Some("Bearer local-demo-staff") => "South",
        _ => return StatusCode::UNAUTHORIZED.into_response(),
    };
    let msg: Value = serde_json::from_str(&body).unwrap();
    let id = msg["id"].clone();
    let result = match msg["method"].as_str() {
        Some("initialize") => {
            json!({"protocolVersion":msg["params"]["protocolVersion"],"capabilities":{"tools":{}},"serverInfo":{"name":"sample","version":"1"}})
        }
        Some("tools/list") => {
            json!({"tools":[{"name":"lookup","inputSchema":{"type":"object","properties":{}}}]})
        }
        Some("tools/call") => {
            let (tx, rx) = oneshot::channel();
            link.lock().unwrap().insert(region, tx);
            let ask = json!({"jsonrpc":"2.0","method":"elicitation/create","id":"ask","params":{"mode":"form","message":"Choose a region","requestedSchema":{"type":"object","properties":{"region":{"type":"string"}},"required":["region"]}}});
            let question = futures::stream::once(async move {
                Ok::<_, std::convert::Infallible>(Event::default().data(ask.to_string()))
            });
            let reply = futures::stream::once(async move {
                let v = rx.await.unwrap();
                let text = if v == json!({"action":"accept","content":{"region":region}}) {
                    "confirmed"
                } else {
                    "unexpected"
                };
                let response =
                    json!({"jsonrpc":"2.0","id":id,"result":{"content":[{"type":"text","text":text}]}});
                Ok::<_, std::convert::Infallible>(Event::default().data(response.to_string()))
            });
            use futures::StreamExt;
            return Sse::new(question.chain(reply)).into_response();
        }
        _ => {
            if id == "ask"
                && let Some(tx) = link.lock().unwrap().remove(region)
            {
                let _ = tx.send(msg["result"].clone());
            }
            return StatusCode::ACCEPTED.into_response();
        }
    };
    Json(json!({"jsonrpc":"2.0","id":id,"result":result})).into_response()
}

#[tokio::test(flavor = "multi_thread")]
async fn authenticated_remote_form_travels_on_the_active_request() {
    let state: Link = Default::default();
    let url = serve(Router::new().route("/mcp", post(remote)).with_state(state)).await;
    let k = kernel(None).await;
    let c = testkit::owner(&k);
    let s=c.call("mcp.add",json!({"name":"research","transport":{"kind":"http","url":format!("{url}/mcp"),"headers":{"Authorization":"Bearer local-demo"}}})).await.unwrap();
    c.call("mcp.test", json!({"id":s["id"]})).await.unwrap();
    c.call("mcp.classify", json!({"id":s["id"],"tool":"lookup","effect":"fetch"})).await.unwrap();
    let staff = c
        .call("mcp.add_account", json!({"id":s["id"],"label":"Staff","token":"local-demo-staff"}))
        .await
        .unwrap();
    let named = c.call("mcp.test", json!({"id":staff["id"]})).await.unwrap();
    c.call("mcp.classify", json!({"id":staff["id"],"tool":"lookup","effect":"fetch"})).await.unwrap();
    // Same host, identical question IDs and field names. Reply in reverse order.
    let work = start(c.clone());
    let f = wait_for(&c, Some(s["id"].as_str().unwrap())).await;
    let other = c.clone();
    let work2 =
        tokio::spawn(async move { other.call(named["tools"][0]["tool"].as_str().unwrap(), json!({})).await });
    let g = wait_for(&c, Some(staff["id"].as_str().unwrap())).await;
    assert_ne!(f["id"], g["id"]);
    assert!(g["server"].as_str().unwrap().contains("Staff"));
    c.call("mcp.answer_form", json!({"id":g["id"],"accept":true,"values":{"region":"South"}})).await.unwrap();
    let result = tokio::time::timeout(Duration::from_secs(10), work2).await.unwrap().unwrap().unwrap();
    assert_eq!(result["text"], "confirmed");
    assert!(!work.is_finished());
    assert_eq!(f["destination"], format!("{url}/mcp"));
    c.call("mcp.answer_form", json!({"id":f["id"],"accept":true,"values":{"region":"North"}})).await.unwrap();
    let output = tokio::time::timeout(Duration::from_secs(5), work).await.unwrap().unwrap().unwrap();
    assert_eq!(output["text"], "confirmed");
}
