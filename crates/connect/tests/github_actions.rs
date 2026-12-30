//! GitHub reviews and labels against a stand-in: once per key, on the reviewed commit, and settled
//! by the owner when the answer is lost.
mod common;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post};
use chausar_kernel::{Code, Ctx, Kernel, testkit};
use common::*;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const OLD: &str = "1111111111111111111111111111111111111111";
const NEW: &str = "2222222222222222222222222222222222222222";

type R = (StatusCode, axum::Json<Value>);
type G = State<Arc<Gh>>;
#[derive(Default)]
struct Gh {
    head: Mutex<String>,
    /// Whether looking at a pull request, or sending a review, ends in a server error.
    blind: Mutex<bool>,
    lost: Mutex<bool>,
    labels: Mutex<Vec<String>>,
    seen: Mutex<Vec<(String, Value)>>,
}
impl Gh {
    fn seen(&self, what: &str) -> Vec<Value> {
        self.seen.lock().unwrap().iter().filter(|(w, _)| w == what).map(|(_, v)| v.clone()).collect()
    }
    fn labelled(&self) -> R {
        let all: Vec<Value> = self.labels.lock().unwrap().iter().map(|l| json!({"name": l})).collect();
        (StatusCode::OK, axum::Json(json!(all)))
    }
}
fn broken() -> R {
    (StatusCode::BAD_GATEWAY, axum::Json(json!({"message": "Server Error"})))
}

async fn user() -> axum::Json<Value> {
    axum::Json(json!({"id": 4242, "login": "asha-weaves", "name": "Asha Kumar"}))
}
async fn pull(State(g): G) -> R {
    if *g.blind.lock().unwrap() {
        return broken();
    }
    (StatusCode::OK, axum::Json(json!({"number": 7, "head": {"sha": *g.head.lock().unwrap()}})))
}
async fn review(State(g): G, b: axum::Json<Value>) -> R {
    g.seen.lock().unwrap().push(("review".into(), b.0));
    if *g.lost.lock().unwrap() {
        return broken();
    }
    let url = "https://github.com/asha-weaves/shop/pull/7#pullrequestreview-80";
    (StatusCode::OK, axum::Json(json!({"id": 80, "state": "APPROVED", "html_url": url})))
}
async fn labels_now(State(g): G) -> R {
    if *g.blind.lock().unwrap() { broken() } else { g.labelled() }
}
async fn add(State(g): G, b: axum::Json<Value>) -> R {
    g.seen.lock().unwrap().push(("add".into(), b.0.clone()));
    for l in b["labels"].as_array().unwrap() {
        let l = l.as_str().unwrap().to_string();
        let mut all = g.labels.lock().unwrap();
        if !all.iter().any(|had| had.eq_ignore_ascii_case(&l)) {
            all.push(l);
        }
    }
    if *g.lost.lock().unwrap() {
        return (StatusCode::SERVICE_UNAVAILABLE, axum::Json(json!({})));
    }
    g.labelled()
}
async fn remove(State(g): G, Path((n, label)): Path<(u64, String)>) -> R {
    g.seen.lock().unwrap().push(("remove".into(), json!(label)));
    let missing = |m: &str| (StatusCode::NOT_FOUND, axum::Json(json!({"message": m})));
    if n != 7 {
        return missing("Not Found");
    }
    let had = {
        let mut all = g.labels.lock().unwrap();
        let before = all.len();
        all.retain(|l| *l != label);
        all.len() < before
    };
    if *g.lost.lock().unwrap() {
        return (StatusCode::OK, axum::Json(Value::Null));
    }
    if had { g.labelled() } else { missing("Label does not exist") }
}
/// What GitHub does when no label is named. Nothing here may ever reach it.
async fn remove_all(State(g): G) -> R {
    g.seen.lock().unwrap().push(("remove all".into(), Value::Null));
    g.labels.lock().unwrap().clear();
    g.labelled()
}

async fn setup() -> (Kernel, Ctx, Arc<Gh>) {
    let g = Arc::new(Gh::default());
    *g.head.lock().unwrap() = OLD.into();
    let repo = "/repos/asha-weaves/shop";
    let url = serve(
        axum::Router::new()
            .route("/user", get(user))
            .route(&format!("{repo}/pulls/7"), get(pull))
            .route(&format!("{repo}/pulls/7/reviews"), post(review))
            .route(&format!("{repo}/issues/{{n}}/labels"), get(labels_now).post(add).delete(remove_all))
            .route(&format!("{repo}/issues/{{n}}/labels/{{label}}"), delete(remove))
            .with_state(g.clone()),
    )
    .await;
    let k = kernel(None).await;
    let owner = testkit::owner(&k);
    let step = owner
        .call("connections.start", json!({"connector":"github","method":"api_key","config":{"base_url":url}}))
        .await
        .unwrap();
    let done = owner
        .call(
            "connections.finish",
            json!({"connection_id":step["connection_id"],"values":{"token":"github_pat_test"}}),
        )
        .await
        .unwrap();
    assert_eq!(done["connection"]["state"], "ready", "{done}");
    (k, owner, g)
}
fn approve(key: &str) -> Value {
    json!({"repo": "asha-weaves/shop", "number": 7, "decision": "approve", "commit": OLD, "key": key})
}
fn labels(key: &str) -> Value {
    json!({"repo": "asha-weaves/shop", "number": 7, "labels": ["needs review"], "key": key})
}
/// An agent asks, the owner agrees after `meanwhile`, and the call runs to its end.
async fn agreed(k: &Kernel, input: Value, meanwhile: impl FnOnce()) -> Value {
    let agent = testkit::agent(k, "agent_dev");
    let e = agent.call("github.review", input).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
    let id = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    let asked = agent.call("approvals.get", json!({"id": id})).await.unwrap();
    assert!(asked["facts"]["shown"].to_string().contains(OLD), "the question names the commit: {asked}");
    meanwhile();
    testkit::owner(k)
        .call("approvals.answer", json!({"id": id, "approve": true, "seen": testkit::seen(&id)}))
        .await
        .unwrap();
    testkit::eventually("the agreed review to end", || {
        k.db()
            .read(|c| {
                Ok(c.query_row("SELECT state FROM approvals WHERE id=?", [&id], |r| r.get::<_, String>(0))?)
            })
            .is_ok_and(|s| s == "done" || s == "failed")
    })
    .await;
    agent.call("approvals.get", json!({"id": id})).await.unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_approved_review_is_sent_once_and_only_for_the_commit_that_was_reviewed() {
    let (k, owner, g) = setup().await;
    let done = agreed(&k, approve("one"), || ()).await;
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(done["result"]["id"], "80", "{done}");
    // The same key answers from its receipt, and never for another action.
    let repeat = owner.call("github.review", approve("one")).await.unwrap();
    assert_eq!(repeat["receipt_id"], done["result"]["receipt_id"]);
    let mut other = approve("one");
    other["number"] = json!(8);
    assert_eq!(owner.call("github.review", other).await.unwrap_err().code, Code::Conflict);
    assert_eq!(g.seen("review"), [json!({"commit_id": OLD, "event": "APPROVE"})]);

    // Something was pushed while the question was open.
    let moved = agreed(&k, approve("two"), || *g.head.lock().unwrap() = NEW.into()).await;
    assert_eq!(moved["state"], "failed", "{moved}");
    assert_eq!(g.seen("review").len(), 1);

    for (field, value) in [("decision", json!("request_changes")), ("commit", json!("1111111"))] {
        let mut wrong = approve("three");
        wrong[field] = value;
        assert_eq!(owner.call("github.review", wrong).await.unwrap_err().code, Code::InvalidInput, "{field}");
    }
    assert_eq!(g.seen("review").len(), 1);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_review_with_a_lost_answer_waits_for_the_owner_and_a_failed_look_does_not() {
    let (k, owner, g) = setup().await;
    // Only looking failed, so nothing is in doubt and the same key goes on afterwards.
    *g.blind.lock().unwrap() = true;
    let e = owner.call("github.review", approve("one")).await.unwrap_err();
    assert_eq!(e.code, Code::Unavailable, "{e:?}");
    *g.blind.lock().unwrap() = false;
    assert!(g.seen("review").is_empty());

    *g.lost.lock().unwrap() = true;
    let e = owner.call("github.review", approve("one")).await.unwrap_err();
    assert_eq!(e.code, Code::Uncertain, "{e:?}");
    *g.lost.lock().unwrap() = false;
    let again = owner.call("github.review", approve("one")).await.unwrap_err();
    assert_eq!(again.code, Code::Uncertain, "{again:?}");
    assert_eq!(g.seen("review").len(), 1, "never repeated while nobody knows");
    let settled = json!({"id": e.data.unwrap()["receipt_id"], "happened": false, "note": "Not on GitHub."});
    owner.call("receipts.settle", settled).await.unwrap();
    owner.call("github.review", approve("one")).await.unwrap();
    assert_eq!(g.seen("review").len(), 2);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn labels_change_once_per_key_and_one_removal_never_takes_them_all() {
    let (k, owner, g) = setup().await;
    let mut keyless = labels("x");
    keyless.as_object_mut().unwrap().remove("key");
    let agent = testkit::agent(&k, "agent_dev");
    let e = agent.call("github.add_labels", keyless).await.unwrap_err();
    assert_eq!(e.code, Code::InvalidInput, "refused before anyone is asked: {e:?}");

    // Only looking failed, so nothing is in doubt and the same key goes on afterwards.
    *g.blind.lock().unwrap() = true;
    let e = owner.call("github.add_labels", labels("a")).await.unwrap_err();
    assert_eq!(e.code, Code::Unavailable, "{e:?}");
    *g.blind.lock().unwrap() = false;
    assert!(g.seen("add").is_empty());

    let first = owner.call("github.add_labels", labels("a")).await.unwrap();
    assert_eq!(first["labels"], json!(["needs review"]));
    owner.call("github.add_labels", labels("a")).await.unwrap();
    assert_eq!(g.seen("add").len(), 1);

    let take = |label: &str, number: u64, key: &str| json!({"repo": "asha-weaves/shop", "number": number, "label": label, "key": key});
    for bad in ["", " ", ".", ".."] {
        let e = owner.call("github.remove_label", take(bad, 7, "bad")).await.unwrap_err();
        assert_eq!(e.code, Code::InvalidInput, "{bad:?} {e:?}");
    }
    let gone = owner.call("github.remove_label", take("needs review", 7, "b")).await.unwrap();
    assert_eq!(gone["removed"], true, "{gone}");
    let already = owner.call("github.remove_label", take("needs review", 7, "c")).await.unwrap();
    assert_eq!(already["removed"], false, "{already}");
    // An issue that is not there is a failure, not a label that was already gone.
    let e = owner.call("github.remove_label", take("needs review", 9, "d")).await.unwrap_err();
    assert_eq!(e.code, Code::NotFound, "{e:?}");
    owner.call("github.remove_label", take("area/../ui %2F", 7, "e")).await.unwrap();
    assert_eq!(g.seen("remove").last().unwrap(), "area/../ui %2F", "the name stays one part of the address");
    assert!(g.seen("remove all").is_empty());

    // A new decision has a new key, so the label really comes back.
    owner.call("github.add_labels", labels("f")).await.unwrap();
    assert_eq!(*g.labels.lock().unwrap(), ["needs review"]);
    let mut elsewhere = labels("g");
    elsewhere["repo"] = json!("asha-weaves/shop/../../user");
    assert_eq!(owner.call("github.add_labels", elsewhere).await.unwrap_err().code, Code::InvalidInput);
    k.shutdown().await;
}

/// What `workflows/src/hooks/own.rs` reads to know an event that a workflow caused itself.
#[tokio::test(flavor = "multi_thread")]
async fn a_receipt_says_which_labels_really_changed_and_from_which_account() {
    let (k, owner, g) = setup().await;
    *g.labels.lock().unwrap() = vec!["Stock".into(), "old".into()];
    let mut both = labels("a");
    both["labels"] = json!(["stock", "needs review"]);
    let done = owner.call("github.add_labels", both).await.unwrap();
    assert_eq!(done["added"], json!(["needs review"]), "one was there in other capitals: {done}");
    assert_eq!(done["account_id"], "4242", "{done}");
    let again = owner.call("github.add_labels", labels("b")).await.unwrap();
    assert_eq!(again["added"], json!([]), "{again}");
    let gone = json!({"repo": "asha-weaves/shop", "number": 7, "label": "old", "key": "c"});
    let gone = owner.call("github.remove_label", gone).await.unwrap();
    assert_eq!((&gone["removed"], &gone["account_id"]), (&json!(true), &json!("4242")), "{gone}");

    let sent = owner.call("receipts.list", json!({})).await.unwrap();
    assert!(sent.to_string().contains("4242"), "kept with the receipt: {sent}");
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn current_labels_cannot_prove_which_request_changed_them() {
    let (k, owner, g) = setup().await;
    *g.lost.lock().unwrap() = true;
    let remove = json!({"repo":"asha-weaves/shop","number":7,"label":"needs review","key":"take"});
    for (tool, input, verb) in
        [("github.add_labels", labels("put"), "add"), ("github.remove_label", remove, "remove")]
    {
        let lost = owner.call(tool, input.clone()).await.unwrap_err();
        assert_eq!(lost.code, Code::Uncertain);
        let id = &lost.data.unwrap()["receipt_id"];
        owner.call("connections.check_github_action", json!({"id":id,"attempt":1})).await.unwrap_err();
        assert_eq!(owner.call(tool, input.clone()).await.unwrap_err().code, Code::Uncertain);
        let receipt =
            owner.call("receipts.settle", json!({"id":id,"attempt":1,"happened":true})).await.unwrap();
        assert!(receipt["response"].is_null());
        let result = owner.call(tool, input).await.unwrap();
        assert_eq!(result["receipt_id"], *id);
        assert!(result["account_id"].is_null());
        assert_eq!(g.seen(verb).len(), 1);
    }
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_replacement_account_with_the_same_name_needs_new_approval() {
    let (k, owner, g) = setup().await;
    let pending =
        testkit::agent(&k, "agent_dev").call("github.review", approve("account")).await.unwrap_err();
    let id = pending.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    let seen = testkit::seen(&id);
    owner
        .write(|tx| {
            tx.execute(
                "UPDATE connections SET account=json_set(account,'$.id','9001') WHERE connector='github'",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    let err = owner.call("approvals.answer", json!({"id":id,"seen":seen,"approve":true})).await.unwrap_err();
    assert_eq!(err.code, Code::Conflict);
    assert!(g.seen("review").is_empty());
    k.shutdown().await;
}
