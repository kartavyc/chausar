//! One authenticated HTTP tools/call stays open while the server asks questions.
use super::*;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::time::timeout;

const WAIT: Duration = Duration::from_secs(10);

#[derive(Clone)]
struct Fixture {
    calls: UnboundedSender<(Value, UnboundedSender<Value>)>,
    replies: UnboundedSender<Value>,
}

async fn rpc(State(fixture): State<Fixture>, headers: HeaderMap, body: String) -> Response {
    if headers.get("authorization").and_then(|h| h.to_str().ok()) != Some("Bearer local-demo") {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let msg: Value = serde_json::from_str(&body).unwrap();
    let id = msg["id"].clone();
    let result = match msg["method"].as_str() {
        Some("initialize") => json!({
            "protocolVersion":"2025-11-25", "capabilities":{"tools":{}},
            "serverInfo":{"name":"fixture","version":"1"}
        }),
        Some("tools/list") => {
            json!({"tools":[{"name":"lookup","inputSchema":{"type":"object","properties":{}}}]})
        }
        Some("tools/call") => {
            let (events, rx) = unbounded_channel();
            fixture.calls.send((id, events)).unwrap();
            return Sse::new(futures::stream::unfold(rx, |mut rx| async move {
                let event = Event::default().data(rx.recv().await?.to_string());
                Some((Ok::<_, std::convert::Infallible>(event), rx))
            }))
            .into_response();
        }
        None => {
            fixture.replies.send(msg).unwrap();
            return StatusCode::ACCEPTED.into_response();
        }
        _ => return StatusCode::ACCEPTED.into_response(),
    };
    Json(json!({"jsonrpc":"2.0","id":id,"result":result})).into_response()
}

struct LiveCall {
    kernel: Kernel,
    owner: Ctx,
    caller: Ctx,
    work: tokio::task::JoinHandle<chausar_kernel::Result<Value>>,
    id: Value,
    events: UnboundedSender<Value>,
    calls: UnboundedReceiver<(Value, UnboundedSender<Value>)>,
    replies: UnboundedReceiver<Value>,
}

impl LiveCall {
    async fn start() -> Self {
        let (calls, mut incoming) = unbounded_channel();
        let (replies, answers) = unbounded_channel();
        let url = serve(Router::new().route("/mcp", post(rpc)).with_state(Fixture { calls, replies })).await;
        let kernel = kernel(None).await;
        let owner = testkit::owner(&kernel);
        let server = owner
            .call(
                "mcp.add",
                json!({"name":"research","transport":{
                    "kind":"http","url":format!("{url}/mcp"),"headers":{"Authorization":"Bearer local-demo"}
                }}),
            )
            .await
            .unwrap();
        owner.call("mcp.test", json!({"id":server["id"]})).await.unwrap();
        classify(&owner, &server, "send").await;
        let caller = testkit::owner(&kernel);
        let work = start(caller.clone());
        let (id, events) = timeout(WAIT, incoming.recv()).await.unwrap().unwrap();
        Self { kernel, owner, caller, work, id, events, calls: incoming, replies: answers }
    }

    fn ask(&self, id: &str, message: &str) {
        self.events
            .send(json!({"jsonrpc":"2.0","id":id,"method":"elicitation/create","params":{
                "mode":"form","message":message,"requestedSchema":{"type":"object","properties":{
                    "note":{"type":"string","title":"Short note"}
                },"required":["note"]}
            }}))
            .unwrap();
    }

    async fn expect(&mut self, id: &str, result: Value) {
        let reply = timeout(WAIT, self.replies.recv()).await.unwrap().unwrap();
        assert_eq!(reply["id"], id);
        assert_eq!(reply["result"], result);
    }

    async fn accept(&mut self, id: &str, form: &Value, value: &str) {
        self.owner.call("mcp.answer_form", answer(form, value)).await.unwrap();
        self.expect(id, json!({"action":"accept","content":{"note":value}})).await;
    }

    async fn finish(mut self) {
        self.events
            .send(json!({"jsonrpc":"2.0","id":self.id,"result":{
                "content":[{"type":"text","text":"finished"}]
            }}))
            .unwrap();
        let result = timeout(WAIT, self.work).await.unwrap().unwrap().unwrap();
        assert_eq!(result["text"], "finished");
        assert_eq!(self.owner.call("mcp.forms", json!({})).await.unwrap(), json!([]));
        // Even a repeat of the original action must use its receipt.
        assert_eq!(
            timeout(WAIT, self.owner.call(TOOL, json!({}))).await.unwrap().unwrap()["text"],
            "finished"
        );
        assert!(self.calls.try_recv().is_err());
        assert!(self.replies.try_recv().is_err());
        assert!(!in_db(&self.kernel, "fixture-note-"));
    }
}

fn answer(form: &Value, value: &str) -> Value {
    json!({"id":form["id"],"accept":true,"reviewed_write":"send","values":{"note":value}})
}

#[tokio::test(flavor = "multi_thread")]
async fn four_separate_reviews_share_one_deadline_and_one_send() {
    let mut live = LiveCall::start().await;
    live.ask("first", "Name the project");
    let first = wait_for(&live.owner, None).await;
    assert_eq!(first["round"], 1);
    assert_eq!(first["message"], "Name the project");
    live.ask("parallel", "Choose another project");
    live.expect("parallel", json!({"action":"decline"})).await;
    assert_eq!(live.owner.call("mcp.forms", json!({})).await.unwrap(), json!([first]));
    live.accept("first", &first, "fixture-note-1").await;
    live.ask("first", "Repeat the answer");
    live.expect("first", json!({"action":"decline"})).await;
    live.ask("unsafe", "Enter your password");
    live.expect("unsafe", json!({"action":"decline"})).await;
    for round in 2..=4 {
        let id = format!("ask-{round}");
        let message = format!("Name milestone {round}");
        live.ask(&id, &message);
        let next = wait_for(&live.owner, None).await;
        assert_eq!(next["round"], round);
        assert_eq!(next["message"], message);
        assert_ne!(next["id"], first["id"]);
        assert_eq!(next["write"], first["write"]);
        assert!(!next.to_string().contains("fixture-note-"));
        assert_eq!(next["expires_at"], first["expires_at"]);
        assert!(live.owner.call("mcp.answer_form", answer(&first, "old")).await.is_err());
        assert!(
            live.owner
                .call(
                    "mcp.answer_form",
                    json!({
                        "id":next["id"],"accept":true,"values":{"note":"unreviewed"}
                    })
                )
                .await
                .is_err()
        );
        assert!(live.owner.call("mcp.answer_form", answer(&next, "my password")).await.is_err());
        live.accept(&id, &next, &format!("fixture-note-{round}")).await;
    }
    live.ask("fifth", "Name another milestone");
    live.expect("fifth", json!({"action":"decline"})).await;
    live.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn decline_or_stop_during_follow_up_closes_the_remaining_rounds() {
    for stop in [false, true] {
        let mut live = LiveCall::start().await;
        live.ask("first", "Name the project");
        let first = wait_for(&live.owner, None).await;
        live.accept("first", &first, "fixture-note-1").await;
        live.ask("second", "Name the milestone");
        let second = wait_for(&live.owner, None).await;
        if stop {
            live.caller.cancel.cancel();
            assert!(live.owner.call("mcp.answer_form", answer(&second, "late")).await.is_err());
            assert_eq!(timeout(WAIT, live.work).await.unwrap().unwrap().unwrap_err().code, Code::Cancelled);
            assert_eq!(live.owner.call("mcp.forms", json!({})).await.unwrap(), json!([]));
            assert_eq!(
                timeout(WAIT, live.owner.call(TOOL, json!({}))).await.unwrap().unwrap_err().code,
                Code::Uncertain
            );
            assert!(live.calls.try_recv().is_err());
        } else {
            live.owner.call("mcp.answer_form", json!({"id":second["id"],"accept":false})).await.unwrap();
            live.expect("second", json!({"action":"decline"})).await;
            live.ask("third", "Name another milestone");
            live.expect("third", json!({"action":"decline"})).await;
            live.finish().await;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_review_is_bound_to_the_connection_and_cancel_sends_no_values() {
    let mut live = LiveCall::start().await;
    live.ask("one", "Name the project");
    let form = wait_for(&live.owner, None).await;
    let mut wrong = answer(&form, "fixture-note-unsent");
    wrong["server_id"] = json!("another-server");
    assert!(live.owner.call("mcp.answer_form", wrong.clone()).await.is_err());
    wrong["server_id"] = form["server_id"].clone();
    wrong["cancel"] = json!(true);
    assert!(live.owner.call("mcp.answer_form", wrong.clone()).await.is_err());
    assert_eq!(live.owner.call("mcp.forms", json!({})).await.unwrap(), json!([form]));
    assert!(live.replies.try_recv().is_err());

    wrong["accept"] = json!(false);
    live.owner.call("mcp.answer_form", wrong).await.unwrap();
    live.expect("one", json!({"action":"cancel"})).await;
    live.ask("late", "Name the project again");
    live.expect("late", json!({"action":"decline"})).await;
    assert!(live.owner.call("mcp.answer_form", answer(&form, "fixture-note-late")).await.is_err());
    live.finish().await;
}

#[tokio::test]
async fn unanswered_follow_up_expires_on_the_original_clock() {
    let mut live = LiveCall::start().await;
    live.ask("one", "Name the project");
    let form = wait_for(&live.owner, None).await;
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(60)).await;
    tokio::time::resume();
    live.accept("one", &form, "fixture-note-one").await;
    live.ask("two", "Name the milestone");
    let next = wait_for(&live.owner, None).await;
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(26)).await;
    tokio::time::resume();
    live.expect("two", json!({"action":"cancel"})).await;
    assert!(live.owner.call("mcp.answer_form", answer(&next, "fixture-note-late")).await.is_err());
    live.ask("late", "Ask the owner again");
    live.expect("late", json!({"action":"decline"})).await;
    live.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn unreviewed_extensions_and_redirects_never_receive_a_form_answer() {
    let (_, owner, _) = local().await;
    for mode in ["hidden-action", "hidden-redirect", "schema-link", "identity"] {
        assert_declined(&owner, json!({"mode":mode})).await;
    }
    // The SDK rejects undeclared URL mode and server-initiated tools/call
    // before the form handler. The fixture also checks the error code and data.
    for mode in ["url", "extra-call"] {
        let response = timeout(WAIT, owner.call(TOOL, json!({"mode":mode}))).await.unwrap().unwrap();
        assert_eq!(response["text"], "rejected");
        assert_eq!(owner.call("mcp.forms", json!({})).await.unwrap(), json!([]));
    }
}
