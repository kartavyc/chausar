//! The group queue runs reviewed recipients separately. All AI responses are fixtures.
mod common;

use axum::{
    Json, Router,
    http::StatusCode,
    response::IntoResponse,
    routing::{get, post},
};
use chausar_kernel::{Actor, Code, Role};
use chausar_providers::{
    ProviderHub,
    backend::{Found, Health},
    models::{Api, Kind},
    testkit::{Account, Scripted, Step, answer, data},
};
use common::*;
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

const REVIEW: &str = "messages.review_channel_route";
const SEND: &str = "messages.send_channel_route";

async fn team(d: &Desk) -> (String, String, String) {
    let a = id(&d.ok("agents.create", json!({"name":"Asha","role":"Design"})).await);
    let b = id(&d.ok("agents.create", json!({"name":"Ravi","role":"Research"})).await);
    let chat = id(&d.ok("conversations.create", json!({"agent_ids":[a,b]})).await);
    (chat, a, b)
}

fn draft(chat: &str, a: &str, b: &str, words: &str) -> Value {
    json!({"conversation_id":chat, "expected_agents":[a,b], "text":words})
}

fn picks(a: &str, b: &str) -> Value {
    json!([{"agent_id":a,"reason":"Designs the poster"},
           {"agent_id":b,"reason":"Checks the audience"}])
}

async fn messages(d: &Desk, chat: &str) -> Vec<Value> {
    d.ok("messages.list", json!({"conversation_id":chat})).await.as_array().unwrap().clone()
}

fn routed_runs(d: &Desk, chat: &str) -> i64 {
    d.k.db()
        .read(|db| {
            Ok(db.query_row(
                "SELECT count(*) FROM runs WHERE conversation_id=? AND channel_request_id IS NOT NULL",
                [chat],
                |r| r.get(0),
            )?)
        })
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn mentions_replies_and_the_sole_active_member_need_no_routing_turn() {
    let brain = Scripted::new([answer("Sketch")]);
    brain.then([answer("Details")]).then([answer("Revised")]).then([answer("Ready")]);
    let d = Desk::new(brain).await;
    let (chat, a, b) = team(&d).await;
    let addressed = d.ok(REVIEW, draft(&chat, &a, &b, "@Ravi offer a sketch")).await;
    assert_eq!(addressed["kind"], "addressed");
    assert!(d.brain.seen().is_empty());
    let one = d.say(&chat, "@Ravi offer a sketch").await;
    assert_eq!(d.until(&text(&one, "run_id"), "done").await["agent_id"], b);
    let first = messages(&d, &chat).await.remove(0);
    assert_eq!(first["reply_to"], one["message_id"]);
    let follow = d
        .ok(
            "messages.send",
            json!({"conversation_id":chat,"text":"Could you add details?","reply_to":first["id"]}),
        )
        .await;
    assert_eq!(d.until(&text(&follow, "run_id"), "done").await["agent_id"], b);
    d.ok("agents.pause", json!({"id":a})).await;
    let alone = d.ok(REVIEW, draft(&chat, &a, &b, "Revise the sketch")).await;
    assert_eq!(alone["kind"], "addressed");
    let second = d.say(&chat, "Revise the sketch").await;
    assert_eq!(d.until(&text(&second, "run_id"), "done").await["agent_id"], b);
    let everyone = d.say(&chat, "@everyone are you ready?").await;
    assert_eq!(d.until(&text(&everyone, "run_id"), "done").await["agent_id"], b);
    assert_eq!(d.brain.seen().len(), 4);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_review_announces_the_chosen_specialists_and_each_replies_independently() {
    let d = Desk::new(Scripted::new([answer("Private earlier chat")])).await;
    let (chat, a, b) = team(&d).await;
    let outside = d.agent("Unseated specialist").await;
    let original = d.say(&chat, "@Asha earlier canary").await;
    d.until(&text(&original, "run_id"), "done").await;

    // The prior direct mention is itself a channel request. A review cannot add any runs.
    let before = routed_runs(&d, &chat);
    assert_eq!(before, 1);
    let plan = picks(&a, &b);
    d.brain.then([data(json!({"picks":plan}))]);
    let i = draft(&chat, &a, &b, "Design a poster and check its audience");
    let routed = d.ok(REVIEW, i.clone()).await;
    assert_eq!(routed["kind"], "ready");
    assert_eq!(routed["lead"], a);
    assert_eq!(routed["picks"], plan);
    assert_eq!(messages(&d, &chat).await.len(), 2);
    assert_eq!(routed_runs(&d, &chat), before);
    assert_eq!(d.brain.seen().len(), 2);

    let seen = d.brain.last().unwrap();
    assert!(seen.history.is_empty() && seen.tools.is_empty() && seen.session.is_none());
    assert!(!seen.own_tools && !seen.network && !seen.had_mcp);
    assert!(seen.text().contains("Design") && seen.text().contains("Research"));
    assert!(!seen.text().contains("earlier canary") && !seen.text().contains(&outside));

    let confirm = json!({"id":routed["id"],"draft":i,"picks":plan});
    let mut tampered = confirm.clone();
    tampered["picks"][0]["reason"] = json!("A different reason");
    assert_eq!(d.call(SEND, tampered).await.unwrap_err().code, Code::Conflict);
    assert_eq!(routed_runs(&d, &chat), before);

    d.brain.then([answer("Unique first specialist answer")]);
    d.brain.then([answer("Unique second specialist answer")]);
    let sent = d.ok(SEND, confirm.clone()).await;
    assert_eq!(d.call(SEND, confirm).await.unwrap_err().code, Code::Conflict);
    d.turns(4).await;
    let roots: Vec<(String, String)> = d.k.db().read(|db| {
        let mut q = db.prepare(
            "SELECT id,agent_id FROM runs WHERE channel_request_id=? AND id=root_run_id AND parent_run_id IS NULL ORDER BY rowid"
        )?;
        Ok(q.query_map([text(&sent, "message_id")], |r| Ok((r.get(0)?,r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }).unwrap();
    assert_eq!(roots.iter().map(|r| r.1.as_str()).collect::<Vec<_>>(), [a.as_str(), b.as_str()]);
    for (run, _) in roots {
        d.until(&run, "done").await;
    }
    let seen = d.brain.last().unwrap();
    assert!(seen.text().contains("Design a poster"));
    assert!(!seen.text().contains("Unique first specialist answer"));
    assert!(!seen.history.iter().any(|p| p.text.contains("Unique first specialist answer")));

    let transcript = messages(&d, &chat).await;
    let at = transcript.iter().position(|m| m["sender"]["kind"] == "chausar").unwrap();
    let notice = &transcript[at];
    assert_eq!(notice["parts"][0]["text"], "Asha chose these recipients.");
    assert_eq!(notice["parts"][1]["text"], "Asha: Designs the poster");
    assert_eq!(notice["parts"][2]["text"], "Ravi: Checks the audience");
    assert_eq!(notice["reply_to"], sent["message_id"]);
    assert_eq!(transcript[..at].len(), 2);
    assert!(transcript[..at].iter().all(|m| m["reply_to"] == sent["message_id"]));
}

#[tokio::test(flavor = "multi_thread")]
async fn unavailable_or_invalid_review_never_falls_back_to_the_lead_or_broadcasts() {
    let d = Desk::new(Scripted::echo()).await;
    let (chat, a, b) = team(&d).await;
    let i = draft(&chat, &a, &b, "Could someone review this?");
    let member = d.owner().with_actor(Actor::Person { device_id: "fictional".into(), role: Role::Member });
    assert!(member.call(REVIEW, i.clone()).await.is_err());
    assert!(d.brain.seen().is_empty());

    d.brain.then([data(json!({"picks":[]}))]);
    assert_eq!(d.ok(REVIEW, i.clone()).await["kind"], "no_match");
    d.brain.then([data(json!({"picks":[{"agent_id":"not-in-the-team","reason":"No access"}]}))]);
    assert_eq!(d.call(REVIEW, i.clone()).await.unwrap_err().code, Code::InvalidInput);

    let plan = picks(&a, &b);
    d.brain.then([data(json!({"picks":plan}))]);
    let review = d.ok(REVIEW, i.clone()).await;
    d.ok("conversations.update", json!({"id":chat,"agent_ids":[a]})).await;
    assert_eq!(
        d.call(SEND, json!({"id":review["id"],"draft":i,"picks":plan})).await.unwrap_err().code,
        Code::Conflict,
    );
    assert_eq!(d.brain.seen().len(), 3);
    assert!(messages(&d, &chat).await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn review_never_resubmits_invalid_json_or_provider_errors() {
    for failure in [
        None,
        Some((StatusCode::SERVICE_UNAVAILABLE, "Busy")),
        Some((StatusCode::BAD_REQUEST, "Unknown field: stream_options")),
    ] {
        let calls = Arc::new(AtomicUsize::new(0));
        let seen = calls.clone();
        let reply = move || {
            let first = seen.fetch_add(1, Ordering::SeqCst) == 0;
            async move {
                let text = if first {
                    if let Some((status, message)) = failure {
                        return (status, Json(json!({"error":{"message":message}}))).into_response();
                    }
                    "This is not JSON."
                } else {
                    // Every second request would appear to recover the review.
                    r#"{"picks":[]}"#
                };
                let chunk = json!({"model":"fixture-model","choices":[{
                    "index":0,"delta":{"content":text},"finish_reason":"stop"
                }]});
                ([("content-type", "text/event-stream")], format!("data: {chunk}\n\ndata: [DONE]\n\n"))
                    .into_response()
            }
        };
        let tcp = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", tcp.local_addr().unwrap());
        let app = Router::new()
            .route("/models", get(|| async { Json(json!({"data":[{"id":"fixture-model"}]})) }))
            .route("/chat/completions", post(reply));
        let server = tokio::spawn(async move { axum::serve(tcp, app).await.unwrap() });

        let backup = Scripted::new([data(json!({"picks":[]}))]);
        let hub = ProviderHub::empty();
        let api = Api::new("first", "Fixture", Kind::Compatible, &url, Arc::new(|| Ok(None))).unwrap();
        hub.add("first", "Fixture", Arc::new(api));
        hub.add("backup", "Backup", backup.clone());
        let d = Desk::on(hub, backup.clone()).await;
        let (chat, a, b) = team(&d).await;
        d.ok(
            "agents.update",
            json!({"id":a,"provider_id":"first","model":"fixture-model",
            "fallbacks":[{"provider_id":"backup"}]}),
        )
        .await;

        let i = draft(&chat, &a, &b, "Who can review the poster?");
        let result = d.call(REVIEW, i).await;
        assert_eq!(calls.load(Ordering::SeqCst), 1, "{failure:?}: {result:?}");
        let expected = if failure.is_none() { Code::InvalidInput } else { Code::Uncertain };
        assert_eq!(result.unwrap_err().code, expected, "{failure:?}");
        assert!(backup.seen().is_empty());
        assert!(messages(&d, &chat).await.is_empty());
        assert_eq!(routed_runs(&d, &chat), 0);
        d.k.shutdown().await;
        server.abort();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_runtime_without_one_request_support_is_never_given_the_draft() {
    let script = Scripted::new([data(json!({"picks":[]}))]);
    let account = Account::new(script.clone(), Health::new(Found::Proven));
    let hub = ProviderHub::empty();
    hub.add("unsupported", "Fixture", account);
    let d = Desk::on(hub, script.clone()).await;
    let (chat, a, b) = team(&d).await;
    let result = d.call(REVIEW, draft(&chat, &a, &b, "Who can review the poster?")).await;
    assert_eq!(result.unwrap_err().code, Code::NotAllowedNow);
    assert!(script.seen().is_empty());
    assert!(messages(&d, &chat).await.is_empty());
    assert_eq!(routed_runs(&d, &chat), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelling_lead_review_leaves_no_request_or_specialist_run() {
    let d = Desk::new(Scripted::new([Step::Hang])).await;
    let (chat, a, b) = team(&d).await;
    let ctx = d.owner();
    let cancel = ctx.cancel.child_token();
    let call = ctx.with_cancel(cancel.clone());
    let input = draft(&chat, &a, &b, "Review my plan");
    let task = tokio::spawn(async move { call.call(REVIEW, input).await });
    d.turns(1).await;
    cancel.cancel();
    assert!(task.await.unwrap().is_err());
    assert_eq!(d.brain.seen().len(), 1);
    assert!(messages(&d, &chat).await.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_the_group_stops_queued_specialists_and_the_live_reply() {
    let d = Desk::new(Scripted::echo()).await;
    let (chat, a, b) = team(&d).await;
    let i = draft(&chat, &a, &b, "Check both design and research");
    let plan = picks(&a, &b);
    d.brain.then([data(json!({"picks":plan}))]);
    let reviewed = d.ok(REVIEW, i.clone()).await;
    d.brain.then([Step::Hang]);
    let sent = d.ok(SEND, json!({"id":reviewed["id"],"draft":i,"picks":plan})).await;
    d.turns(2).await;
    let active = d.ok("conversations.get", json!({"id":chat})).await;
    let ids: Vec<_> = active["active"].as_array().unwrap().iter().map(|r| r["id"].clone()).collect();
    assert_eq!(ids.len(), 2);
    assert_eq!(
        d.ok("runs.stop", json!({"conversation_id":chat, "expected_run_ids":ids})).await["stopped"],
        2,
    );
    for run in ids {
        assert_eq!(d.run(run.as_str().unwrap()).await["state"], "stopped");
    }
    let transcript = messages(&d, &chat).await;
    assert!(transcript.iter().all(|m| m["sender"]["kind"] != "agent"));
    assert!(transcript.iter().any(|m| m["id"] == sent["message_id"]));
    assert_eq!(d.brain.seen().len(), 2);
}
