//! An admitted fictional participant, a signed chat delivery and a tool-free local model.
use super::*;
use axum::{
    Json, Router,
    routing::{get, post},
};
use chausar_providers::{
    runtime::Capabilities,
    testkit::{Scripted, answer},
};

const MEET: &str = "https://meet.google.com/abc-defg-hij";
const QUESTION: &str = "@चौसर, when are the paper planets due?";
const PRIVATE: &str = "@Chausar, keep the comet budget private.";
const ANSWER: &str = "I will check the paper planet deadline.";

fn event(f: &Fixture, text: &str) -> Value {
    let at = chrono::DateTime::from_timestamp_millis(f.k.now()).unwrap().to_rfc3339();
    json!({"event":"participant_events.chat_message","data":{
        "bot":{"id":f.bot,"metadata":{"chausar_visit":f.visit}},
        "recording":{"id":"recording-fixture"},"participant_events":{"id":"events-fixture"},
        "realtime_endpoint":{"id":"endpoint-fixture"},"data":{
            "participant":{"id":12,"name":"Ira","email":"ignored@example.test"},
            "timestamp":{"absolute":at,"relative":3.5},
            "data":{"text":text,"to":"everyone"}
        }
    }})
}

#[tokio::test]
async fn no_chat_without_a_separate_manual_review_and_agreement() {
    let f = Fixture::new(true).await;
    f.confirm();
    f.deliver("msg_unrequested", &event(&f, QUESTION).to_string()).await;
    assert_eq!(f.snapshot()["live"], "pending");
    let mut request = json!({"connection_id":f.account,"link":MEET,"live_captions":true});
    let original = f.owner.call("meetings.review", request.clone()).await.unwrap();
    assert_eq!(original["chat_mentions_available"], true);
    request["chat_mentions"] = json!(true);
    let review = f.owner.call("meetings.review", request.clone()).await.unwrap();
    assert_ne!(review["review"], original["review"]);
    let mut join = json!({"meeting":request,"review":review["review"],"everyone_agreed":true,
        "confirm_cost":true,"everyone_agreed_live_captions":true,"confirm_live_captions_cost":true});
    assert_eq!(f.owner.call("meetings.join", join.clone()).await.unwrap_err().code, Code::Denied);
    join["everyone_agreed_chat"] = json!(true);
    join["review"] = original["review"].clone();
    assert_eq!(f.owner.call("meetings.join", join).await.unwrap_err().code, Code::Conflict);
    request["live_captions"] = json!(false);
    assert!(f.owner.call("meetings.review", request.clone()).await.is_err());
    request["live_captions"] = json!(true);
    request["link"] = json!(INVITE);
    assert!(f.owner.call("meetings.review", request).await.is_err());
}

struct ReviewedMention {
    f: Fixture,
    brain: Arc<Scripted>,
    posts: Arc<Mutex<Vec<Value>>>,
    body: String,
    request: Value,
    message: Value,
    send: Value,
}

fn modules(brain: &Arc<Scripted>) -> Vec<Box<dyn Module>> {
    vec![
        Box::new(chausar_providers::testkit::module(brain.clone())),
        Box::new(chausar_agents::Agents),
        Box::new(FixtureModule(true)),
    ]
}

async fn reviewed_mention() -> ReviewedMention {
    let brain = Scripted::new([answer(ANSWER)]);
    brain.can(Capabilities::default());
    let k = testkit::kernel(modules(&brain)).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut f = Fixture::on(k, Some(format!("http://{}", listener.local_addr().unwrap())));
    let bot = f.bot;
    let posts = Arc::new(Mutex::new(Vec::new()));
    let joins = Arc::new(Mutex::new(Vec::new()));
    let created = joins.clone();
    let phase = Arc::new(Mutex::new("in_waiting_room"));
    let state = phase.clone();
    let router = Router::new()
        .route(
            "/api/v1/bot/",
            post(move |Json(body): Json<Value>| async move {
                created.lock().unwrap().push(body);
                Json(json!({"id":bot}))
            }),
        )
        .route(
            &format!("/api/v1/bot/{bot}/"),
            get(move || async move {
                Json(json!({"id":bot,"meeting_url":MEET,"status_changes":[{"code":*state.lock().unwrap()}]}))
            }),
        )
        .route(
            &format!("/api/v1/bot/{bot}/send_chat_message/"),
            post({
                let sent = posts.clone();
                move |Json(body): Json<Value>| async move {
                    sent.lock().unwrap().push(body);
                    Json(json!({}))
                }
            }),
        );
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let c = &f.owner;
    let request = json!({"connection_id":f.account,"link":MEET,"live_captions":true,"chat_mentions":true});
    let review = c.call("meetings.review", request.clone()).await.unwrap();
    let joined = c
        .call(
            "meetings.join",
            json!({"meeting":request,"review":review["review"],"everyone_agreed":true,
        "confirm_cost":true,"everyone_agreed_live_captions":true,"confirm_live_captions_cost":true,
        "everyone_agreed_chat":true}),
        )
        .await
        .unwrap();
    assert_eq!(joined["chat_mentions"], true);
    f.receipt = joined["id"].as_str().unwrap().into();
    let created = joins.lock().unwrap()[0].clone();
    f.visit = Uuid::parse_str(created["metadata"]["chausar_visit"].as_str().unwrap()).unwrap();
    let recording = &created["recording_config"];
    assert_eq!(recording["participant_events"], json!({}));
    assert_eq!(
        recording["realtime_endpoints"][0]["events"],
        json!(["transcript.data", "participant_events.chat_message"])
    );
    assert_eq!(
        recording["realtime_endpoints"][0]["url"],
        format!("{ORIGIN}{PATH}/{}/{}", f.receipt, f.visit)
    );
    let id = json!({"id":f.receipt});
    assert!(c.call("meetings.status", id.clone()).await.unwrap()["reply_review"].is_null());
    let read = json!({"id":f.receipt,"live_review":f.review()});
    let early = event(&f, "@Chausar, waiting?").to_string();
    assert_eq!(f.deliver("msg_waiting", &early).await, StatusCode::NO_CONTENT);
    assert_eq!(c.call("meetings.transcript", read.clone()).await.unwrap()["live"], "pending");
    f.k.clock().advance(1000);
    *phase.lock().unwrap() = "in_call_recording";
    assert_eq!(c.call("meetings.status", id.clone()).await.unwrap()["reply_review"], f.review());
    f.deliver("msg_wait_retry", &early).await;
    for (n, text) in
        ["Ira@Chausar", "Chausar, help", "@Chausarland", "@चौसरिया", "@chausar_team"].iter().enumerate()
    {
        f.deliver(&format!("msg_noise_{n}"), &event(&f, text).to_string()).await;
    }
    let mut private = event(&f, PRIVATE);
    private["data"]["data"]["data"]["to"] = json!("only_bot");
    assert_eq!(f.deliver("msg_private", &private.to_string()).await, StatusCode::NO_CONTENT);
    for (n, (pointer, replacement)) in [
        ("/data/data/participant/name", json!("Chausar (taking notes)")),
        ("/data/bot/id", json!(Uuid::new_v4())),
        ("/data/bot/metadata/chausar_visit", json!(Uuid::new_v4())),
        ("/data/data/timestamp/absolute", json!("2020-01-01T00:00:00Z")),
    ]
    .into_iter()
    .enumerate()
    {
        let mut bad = event(&f, QUESTION);
        *bad.pointer_mut(pointer).unwrap() = replacement;
        f.deliver(&format!("msg_wrong_{n}"), &bad.to_string()).await;
    }
    assert_eq!(f.snapshot()["live"], "pending");
    let body = event(&f, QUESTION).to_string();
    for message in ["msg_one", "msg_one", "msg_new_delivery"] {
        assert_eq!(f.deliver(message, &body).await, StatusCode::NO_CONTENT);
    }
    let view = c.call("meetings.transcript", read.clone()).await.unwrap();
    assert_eq!(view["lines"].as_array().unwrap().len(), 1);
    let line = &view["lines"][0];
    assert_eq!(line["chat"], true);
    assert_eq!(line["text"], QUESTION);
    assert_eq!(line["name"], "Ira");
    assert_eq!(line["seconds"], 3);
    assert!(!view.to_string().contains("ignored@example.test"));
    let request = json!({"id":f.receipt,"line":line["ask"]});
    let other = f.k.ctx(Actor::Owner, Some("other-workspace"));
    assert!(other.call("meetings.review_ai", request.clone()).await.is_err());
    assert!(c.call("meetings.transcript", id.clone()).await.is_err());
    assert_eq!(f.deliver("msg_other", &f.event(bot, WORDS)).await, StatusCode::NO_CONTENT);
    assert!(f.snapshot()["lines"].as_array().unwrap().iter().any(|l| l["text"] == WORDS));
    let ai = c.call("meetings.review_ai", request.clone()).await.unwrap();
    assert_eq!(ai["words"], format!("Ira: {QUESTION}"));
    assert!(brain.seen().is_empty());
    let draft = json!({"id":f.receipt,"line":line["ask"],"ai_review":ai["review"],"confirm_cost":true});
    let answer = c.call("meetings.draft_answer", draft.clone()).await.unwrap();
    assert!(c.call("meetings.draft_answer", draft).await.is_err());
    assert_eq!(brain.seen().len(), 1);
    let turn = brain.last().unwrap();
    assert!(turn.tools.is_empty());
    assert!(turn.text().contains(QUESTION));
    for excluded in [WORDS, PRIVATE, "ignored@example.test"] {
        assert!(!turn.text().contains(excluded));
    }
    assert_eq!(answer["message"], ANSWER);
    assert_eq!(answer["participant"], f.review());
    assert!(turn.text().contains("<outside source=\"public meeting chat\">"));
    let message = json!({"id":f.receipt,"participant":answer["participant"],"message":answer["message"]});
    let approval = c.call("meetings.review_reply", message.clone()).await.unwrap();
    let send = json!({"id":f.receipt,"message":answer["message"],"review":approval,"confirm_everyone":true});
    let mut changed = send.clone();
    changed["message"] = json!("Changed");
    assert_eq!(c.call("meetings.reply", changed).await.unwrap_err().code, Code::Conflict);
    let mut declined = send.clone();
    declined["confirm_everyone"] = json!(false);
    assert_eq!(c.call("meetings.reply", declined).await.unwrap_err().code, Code::Denied);
    assert!(posts.lock().unwrap().is_empty());
    ReviewedMention { f, brain, posts, body, request, message, send }
}

#[tokio::test]
async fn public_mentions_require_admission_and_two_reviews_and_stop_on_revocation() {
    let ReviewedMention { f, brain, posts, body, request, message, send } = reviewed_mention().await;
    let c = &f.owner;
    let id = json!({"id":f.receipt});
    let unused = c.call("meetings.review_ai", request.clone()).await.unwrap();
    c.call("meetings.revoke_live_captions", id).await.unwrap();
    f.deliver("msg_again", &body).await;
    assert_eq!(f.snapshot()["live"], "unavailable");
    let stale =
        json!({"id":f.receipt,"line":request["line"],"ai_review":unused["review"],"confirm_cost":true});
    assert!(c.call("meetings.draft_answer", stale).await.is_err());
    assert_eq!(c.call("meetings.reply", send.clone()).await.unwrap_err().code, Code::Conflict);
    assert_eq!(c.call("meetings.reply", send).await.unwrap_err().code, Code::Conflict);
    assert!(c.call("meetings.review_reply", message).await.is_err());
    assert_eq!(brain.seen().len(), 1);
    assert!(posts.lock().unwrap().is_empty());
    f.k.shutdown().await;
}

#[tokio::test]
async fn a_new_mention_does_not_renew_an_expired_question_or_its_approved_answer() {
    let ReviewedMention { f, posts, body, request, message, send, .. } = reviewed_mention().await;
    let c = &f.owner;
    // The meeting and five-minute reply review are still current. Only the
    // one-minute source has expired, even if the bridge redelivers it.
    f.k.clock().advance(60_000);
    let id = json!({"id":f.receipt});
    assert_eq!(c.call("meetings.status", id).await.unwrap()["reply_review"], message["participant"]);
    assert_eq!(f.deliver("msg_late", &body).await, StatusCode::NO_CONTENT);
    let mut next = event(&f, QUESTION);
    next["data"]["data"]["timestamp"]["relative"] = json!(63.5);
    assert_eq!(f.deliver("msg_next", &next.to_string()).await, StatusCode::NO_CONTENT);
    let live = f.snapshot();
    assert_eq!(live["lines"].as_array().unwrap().len(), 1);
    assert_eq!(live["lines"][0]["text"], QUESTION);
    assert_ne!(live["lines"][0]["ask"], request["line"]);
    assert_eq!(c.call("meetings.reply", send).await.unwrap_err().code, Code::Conflict);
    assert_eq!(c.call("meetings.review_reply", message).await.unwrap_err().code, Code::Conflict);
    assert!(posts.lock().unwrap().is_empty());
    f.k.shutdown().await;
}

#[tokio::test]
async fn one_reviewed_public_answer_survives_retries_and_restart_without_reposting() {
    let ReviewedMention { f, brain, posts, body, message, mut send, .. } = reviewed_mention().await;
    let c = &f.owner;
    assert_eq!(c.call("meetings.reply", send.clone()).await.unwrap()["submitted"], true);
    assert_eq!(f.deliver("msg_after_send", &body).await, StatusCode::NO_CONTENT);
    assert_eq!(c.call("meetings.reply", send.clone()).await.unwrap()["submitted"], false);
    let expected = json!({"to":"everyone","message":ANSWER});
    assert_eq!(posts.lock().unwrap().as_slice(), std::slice::from_ref(&expected));

    // A restart drops the live words and approval. A new review of the same
    // answer must still find the original confirmed receipt for this visit.
    let home = testkit::power_cut(&f.k).home(&f.k).await;
    let k = testkit::open(home, f.k.clock().clone(), modules(&brain));
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    let read = json!({"id":f.receipt,"live_review":message["participant"]});
    assert_eq!(c.call("meetings.transcript", read).await.unwrap()["live"], "pending");
    assert_eq!(c.call("meetings.reply", send.clone()).await.unwrap_err().code, Code::Conflict);
    send["review"] = c.call("meetings.review_reply", message).await.unwrap();
    assert_eq!(c.call("meetings.reply", send).await.unwrap()["submitted"], false);
    assert_eq!(*posts.lock().unwrap(), vec![expected]);
    assert_eq!(brain.seen().len(), 1);

    let receipts = c.call("receipts.list", json!({})).await.unwrap();
    let replies: Vec<_> =
        receipts.as_array().unwrap().iter().filter(|r| r["tool"] == "meetings.reply").collect();
    assert_eq!(replies.len(), 1);
    let receipt = replies[0];
    assert_eq!(receipt["state"], "confirmed");
    assert_eq!(receipt["attempts"], 1);
    assert_eq!(receipt["request"]["meeting"], f.receipt);
    assert_eq!(receipt["request"]["to"], "everyone");
    for excluded in [QUESTION, ANSWER, WORDS, PRIVATE, "ignored@example.test"] {
        assert!(!receipts.to_string().contains(excluded));
    }
    k.shutdown().await;
}

#[tokio::test]
async fn retries_cannot_extend_a_mention_or_cross_a_key_change() {
    let f = Fixture::new(true).await;
    f.confirm();
    f.k.db()
        .write(|tx| {
            let mut request = external::get(tx, &f.receipt)?.request;
            request["platform"] = json!("Google Meet");
            let mut body = json!({"recording_config":{"realtime_endpoints":[{}]}});
            subscribe_chat(&mut request, &mut body);
            tx.execute("UPDATE receipts SET request=? WHERE id=?", params![request.to_string(), f.receipt])?;
            Ok(())
        })
        .unwrap();
    assert_eq!(f.snapshot()["live"], "pending");
    let body = event(&f, "@CHAUSAR: delivery?").to_string();
    f.deliver("msg_original", &body).await;
    let line = f.snapshot()["lines"][0]["ask"].as_str().unwrap().to_owned();
    f.k.clock().advance(60_000);
    f.deliver("msg_retry", &body).await;
    assert_eq!(f.snapshot()["live"], "pending");
    assert!(mention(&f.owner, &f.receipt, &f.review(), &line).is_err());
    let fresh = event(&f, QUESTION).to_string();
    f.deliver("msg_fresh", &fresh).await;
    assert_eq!(f.snapshot()["live"], "ready");
    f.k.db()
        .write(|tx| {
            f.k.vault().put(
                tx,
                &connection::secret_name(&f.account, "token"),
                &Secret::new("rotated\nfixture"),
            )
        })
        .unwrap();
    f.deliver("msg_rotated", &fresh).await;
    assert_eq!(f.snapshot()["live"], "unavailable");
}
