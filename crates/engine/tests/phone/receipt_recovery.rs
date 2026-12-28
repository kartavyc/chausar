use super::*;
use chausar_server::{App, Config, OwnerToken};

async fn lose_ack(f: &Fixture) -> (Value, reqwest::Url) {
    f.record(true).await;
    let previous_posts = f.sim.lock().unwrap().posts.len();
    f.sim.lock().unwrap().drop_outbound_ack = true;
    let quote = f.quote().await;
    let err = f.owner.call("phone.speak", quote.clone()).await.unwrap_err();
    assert_eq!(err.code, Code::Uncertain);
    assert!(f.owner.call("phone.speak", quote).await.is_err());
    let sim = f.sim.lock().unwrap();
    assert_eq!(sim.posts.len(), previous_posts + 1);
    let url = reqwest::Url::parse(&sim.posts[previous_posts].1["StatusCallback"]).unwrap();
    assert_eq!(url.host_str(), Some("fixture.invalid"));
    (err.data.unwrap()["receipt_id"].clone(), url)
}

pub(super) async fn callback_server(
    c: &Ctx,
    proof: &reqwest::Url,
) -> (reqwest::Url, tokio::task::JoinHandle<()>) {
    let app = App { k: c.k.clone(), gate: Arc::new(OwnerToken("fictional-local-only".into())) };
    let (ready, listening) = tokio::sync::oneshot::channel();
    let task = tokio::spawn(async move {
        chausar_server::serve(
            app,
            vec![Box::new(chausar_connect::wire::Hooks)],
            Config::local("127.0.0.1:0".parse().unwrap()),
            |addr| ready.send(addr).unwrap(),
        )
        .await
        .unwrap();
    });
    let bound = listening.await.unwrap();
    let url =
        reqwest::Url::parse(&format!("http://{bound}{}?{}", proof.path(), proof.query().unwrap())).unwrap();
    (url, task)
}

async fn report(url: reqwest::Url, call: &str) -> u16 {
    reqwest::Client::builder()
        .no_proxy()
        .build()
        .unwrap()
        .post(url)
        .form(&[("AccountSid", ACCOUNT), ("CallSid", call), ("From", LINE), ("To", PEER)])
        .send()
        .await
        .unwrap()
        .status()
        .as_u16()
}

fn parties(f: &Fixture, sid: &str) -> Value {
    json!({"line_id":f.line["id"], "from":LINE, "to":PEER, "sid":sid})
}

#[tokio::test]
async fn a_lost_ack_recovers_after_restart_and_stop_targets_only_the_proved_call() {
    let f = Fixture::with_recovery(Default::default(), true).await;
    let (receipt, proof) = lose_ack(&f).await;
    let input = json!({"id":f.line["id"], "recover_receipt":receipt});
    let history = f.recent().await;
    assert_eq!(history["recovery"][0]["proof"], "waiting");
    assert!(history["calls"].as_array().unwrap().iter().all(|row| row["incoming"] == true));
    let reads = f.sim.lock().unwrap().requests;
    assert_eq!(f.owner.call("phone.recent", input.clone()).await.unwrap_err().code, Code::Uncertain);
    assert_eq!(f.sim.lock().unwrap().requests, reads);
    assert!(f.owner.call("phone.end", parties(&f, OUT)).await.is_err());
    assert!(f.owner.call("phone.end", parties(&f, OTHER_OUT)).await.is_err());
    assert!(f.owner.call("receipts.settle", json!({"id":receipt,"happened":false})).await.is_err());

    let (url, callback) = callback_server(&f.owner, &proof).await;
    let mut fake = url.clone();
    fake.set_query(Some("proof=0000000000000000000000000000000000000000000000000000000000000000"));
    assert_eq!(report(fake, OTHER_OUT).await, 403);
    assert_eq!(report(url.clone(), OUT).await, 204);
    assert_eq!(report(url, OUT).await, 204);
    assert_eq!(f.recent().await["recovery"][0]["proof"], "ready");
    assert!(f.owner.call("phone.end", parties(&f, OUT)).await.is_err());

    let home = f.owner.k.home().clone();
    let clock = f.owner.k.clock().clone();
    f.owner.k.shutdown().await;
    callback.await.unwrap();
    let k = testkit::open(home, clock, Fixture::modules(&f.url, Default::default(), true));
    k.start().await.unwrap();
    let owner = testkit::owner(&k);
    let other = owner
        .call("workspaces.create", json!({"name":"Another fictional workspace","kind":"business"}))
        .await
        .unwrap();
    let other = k.ctx(Actor::Owner, other["id"].as_str());
    assert!(other.call("phone.recent", input.clone()).await.is_err());
    assert!(testkit::agent(&k, "fiction").call("phone.recent", input.clone()).await.is_err());
    f.sim.lock().unwrap().wrong_recovery_read = true;
    assert_eq!(owner.call("phone.recent", input.clone()).await.unwrap_err().code, Code::Uncertain);
    owner.k.clock().advance(2 * MINUTE);
    let review = review_abandon(&owner, &receipt).await;
    f.sim.lock().unwrap().wrong_recovery_read = false;
    let recovered = owner.call("phone.recent", input).await.unwrap();
    assert_eq!(recovered["calls"][0]["parties"], parties(&f, OUT));
    assert_eq!(recovered["unresolved"], false);
    assert_eq!(recovered["recovery"], json!([]));
    let saved = owner.call("receipts.get", json!({"id":receipt})).await.unwrap();
    assert_eq!(saved["state"], "confirmed");
    assert_eq!(saved["attempts"], 1);
    assert_eq!(saved["response"]["parties"]["sid"], OUT);
    assert!(owner.call("phone.abandon", abandon_input(&review)).await.is_err());
    assert!(!saved.to_string().contains(proof.query().unwrap()));
    assert!(owner.call("phone.review", f.message()).await.is_err());
    assert!(owner.call("phone.end", parties(&f, OTHER_OUT)).await.is_err());
    assert_eq!(owner.call("phone.end", parties(&f, OUT)).await.unwrap()["status"], "completed");
    let sim = f.sim.lock().unwrap();
    assert_eq!(sim.posts.len(), 2);
    assert_eq!(sim.posts[0].0, "Calls.json");
    assert_eq!(sim.posts[1].0, format!("Calls/{OUT}.json"));
    assert_eq!(sim.posts[1].1["Status"], "completed");
}

#[tokio::test]
async fn conflicting_callback_references_keep_the_receipt_open() {
    let f = Fixture::with_recovery(Default::default(), true).await;
    let (receipt, proof) = lose_ack(&f).await;
    let (url, callback) = callback_server(&f.owner, &proof).await;
    assert_eq!(report(url.clone(), OUT).await, 204);
    assert_eq!(report(url.clone(), OTHER_OUT).await, 204);
    assert_eq!(report(url, OUT).await, 204);
    assert_eq!(f.recent().await["recovery"][0]["proof"], "ambiguous");
    let input = json!({"id":f.line["id"], "recover_receipt":receipt});
    assert_eq!(f.owner.call("phone.recent", input).await.unwrap_err().code, Code::Uncertain);
    assert!(f.owner.call("phone.end", parties(&f, OUT)).await.is_err());
    assert!(f.owner.call("phone.end", parties(&f, OTHER_OUT)).await.is_err());
    assert_eq!(f.sim.lock().unwrap().posts.len(), 1);
    f.owner.k.shutdown().await;
    callback.await.unwrap();
}

async fn review_abandon(c: &Ctx, receipt: &Value) -> Value {
    c.call("phone.abandon_review", json!({"id":receipt})).await.unwrap()
}

fn abandon_input(review: &Value) -> Value {
    json!({"id":review["id"],"version":review["version"]})
}

#[tokio::test]
async fn failed_verification_allows_abandonment_after_the_original_call_window() {
    for failure in ["not_found", "malformed", "mismatch", "claimed"] {
        let f = Fixture::with_recovery(Default::default(), true).await;
        let c = &f.owner;
        let previous_posts = if failure == "claimed" {
            f.record(true).await;
            let first = c.call("phone.speak", f.quote().await).await.unwrap();
            assert_eq!(first["parties"]["sid"], OUT);
            c.k.clock().advance(1);
            1
        } else {
            0
        };
        let (receipt, proof) = lose_ack(&f).await;
        let id = json!({"id":receipt});
        let original = c.call("receipts.get", id.clone()).await.unwrap();
        let (url, callback) = callback_server(c, &proof).await;
        assert_eq!(report(url, OUT).await, 204);
        let input = json!({"id":f.line["id"],"recover_receipt":receipt});
        let before = c.call("phone.recovery", json!({})).await.unwrap()[0].clone();
        assert_eq!(before["proof"], "ready");
        assert_eq!(before["verification_failed"], false);

        if failure == "not_found" {
            f.sim.lock().unwrap().recovery_status = Some("503 Service Unavailable");
            assert_eq!(c.call("phone.recent", input.clone()).await.unwrap_err().code, Code::Unavailable);
            assert_eq!(c.call("phone.recovery", json!({})).await.unwrap()[0]["verification_failed"], false);
            f.sim.lock().unwrap().recovery_status = Some("404 Not Found");
        }
        f.sim.lock().unwrap().malformed_lookup = failure == "malformed";
        f.sim.lock().unwrap().wrong_recovery_read = failure == "mismatch";
        let review_after = before["review_after"].as_i64().unwrap();
        c.k.clock().advance(review_after - c.k.now() - 1);
        assert_eq!(c.call("phone.recent", input.clone()).await.unwrap_err().code, Code::Uncertain);
        let failed = c.call("phone.recovery", json!({})).await.unwrap()[0].clone();
        assert_eq!(failed["verification_failed"], true);
        assert_eq!(failed["review_after"], review_after);
        assert_eq!(failed["can_review"], false);
        assert!(c.call("phone.abandon_review", id.clone()).await.is_err());
        assert_eq!(f.recent().await["unresolved"], true);

        c.k.clock().advance(1);
        let review = review_abandon(c, &receipt).await;
        assert_eq!(review["proof"], "ready");
        assert_eq!(c.call("phone.recent", input.clone()).await.unwrap_err().code, Code::Uncertain);
        assert!(c.call("phone.abandon", json!({"id":receipt,"version":"stale"})).await.is_err());
        let requests = f.sim.lock().unwrap().requests;
        c.call("phone.abandon", abandon_input(&review)).await.unwrap();
        assert!(c.call("phone.recent", input).await.is_err());
        assert_eq!(f.sim.lock().unwrap().requests, requests);
        assert_eq!(f.recent().await["unresolved"], false);
        assert_eq!(c.call("phone.review", f.message()).await.unwrap_err().code, Code::Conflict);
        let saved = c.call("receipts.get", id).await.unwrap();
        assert_eq!(saved["state"], "uncertain");
        assert_eq!(saved["attempts"], 1);
        assert_eq!(saved["key"], original["key"]);
        assert_eq!(saved["error"], original["error"]);
        assert_eq!(saved["response"]["callback_sid"], OUT);
        assert_eq!(saved["response"]["verification_failure"], failure);
        assert!(saved["response"]["abandoned_at"].is_i64());
        c.k.clock().advance(1);
        f.record(true).await;
        assert!(c.call("phone.review", f.message()).await.is_ok());
        assert_eq!(f.sim.lock().unwrap().posts.len(), previous_posts + 1);
        c.k.shutdown().await;
        callback.await.unwrap();
    }
}

#[tokio::test]
async fn lost_ack_and_callback_can_be_abandoned_without_reusing_consent() {
    let f = Fixture::with_recovery(Default::default(), true).await;
    let (receipt, proof) = lose_ack(&f).await;
    let c = &f.owner;
    let id = json!({"id":receipt});
    let original = c.call("receipts.get", id.clone()).await.unwrap();
    assert_eq!(c.call("phone.review", f.message()).await.unwrap_err().code, Code::Uncertain);
    let reads = f.sim.lock().unwrap().requests;
    let offer = c.call("phone.recovery", json!({})).await.unwrap()[0].clone();
    let review_time = offer["review_after"].as_i64().unwrap();
    assert_eq!(review_time - original["updated_at"].as_i64().unwrap(), 100_000);
    assert_eq!(offer["can_review"], false);
    c.k.clock().advance(review_time - c.k.now() - 1);
    assert!(c.call("phone.abandon_review", id.clone()).await.is_err());
    c.k.clock().advance(1);

    let review = review_abandon(c, &receipt).await;
    assert_eq!(review["from"], LINE);
    assert_eq!(review["to"], PEER);
    assert_eq!(review["proof"], "waiting");
    let action = abandon_input(&review);
    assert!(c.call("phone.abandon", json!({"id":receipt,"version":"stale"})).await.is_err());
    for remote in
        [c.clone().with_remote_origin(true), c.clone().with_paired(true), testkit::agent(&c.k, "fiction")]
    {
        assert!(remote.call("phone.recovery", json!({})).await.is_err());
        assert!(remote.call("phone.abandon_review", id.clone()).await.is_err());
        assert!(remote.call("phone.abandon", action.clone()).await.is_err());
    }
    let another = c
        .call("workspaces.create", json!({"name":"Another fictional workspace","kind":"business"}))
        .await
        .unwrap();
    let other = c.k.ctx(Actor::Owner, another["id"].as_str());
    assert_eq!(other.call("phone.recovery", json!({})).await.unwrap(), json!([]));
    assert!(other.call("phone.abandon", action.clone()).await.is_err());
    let (a, b) = tokio::join!(c.call("phone.abandon", action.clone()), c.call("phone.abandon", action));
    assert_ne!(a.is_ok(), b.is_ok());
    assert_eq!(f.sim.lock().unwrap().requests, reads);
    assert_eq!(f.recent().await["unresolved"], false);
    assert_eq!(f.recent().await["recovery"], json!([]));
    assert_eq!(c.call("phone.review", f.message()).await.unwrap_err().code, Code::Conflict);
    for happened in [false, true] {
        assert!(c.call("receipts.settle", json!({"id":receipt,"happened":happened})).await.is_err());
    }

    let (url, callback) = callback_server(c, &proof).await;
    assert_eq!(report(url.clone(), OUT).await, 204);
    let history = c.call("phone.recovery", json!({})).await.unwrap();
    assert_eq!(history[0]["proof"], "ready");
    assert_eq!(history[0]["abandoned_at"], c.k.now());
    assert_eq!(history[0]["can_review"], false);
    assert_eq!(report(url.clone(), OTHER_OUT).await, 204);
    assert_eq!(report(url, OUT).await, 204);
    let saved = c.call("receipts.get", id).await.unwrap();
    assert_eq!(saved["state"], "uncertain");
    assert_eq!(saved["attempts"], 1);
    assert_eq!(saved["key"], original["key"]);
    assert_eq!(saved["request"], original["request"]);
    assert_eq!(saved["error"], original["error"]);
    assert_eq!(saved["updated_at"], original["updated_at"]);
    assert_eq!(saved["response"]["abandoned_at"], c.k.now());
    assert_eq!(saved["response"]["callback_sid"], OUT);
    assert_eq!(saved["response"]["callback_conflict"], true);
    assert_eq!(saved["response"]["conflicting_callback_sid"], OTHER_OUT);
    assert!(!saved.to_string().contains(proof.query().unwrap()));
    assert!(c.call("phone.recent", json!({"id":f.line["id"],"recover_receipt":receipt})).await.is_err());
    assert!(c.call("phone.end", parties(&f, OUT)).await.is_err());

    c.call("consent.record", json!({"address":PEER,"channel":"phone","purpose":"service","granted":true,
        "evidence":{"given_by":"person","source":"new fictional form","text":"Call once about the replacement part"}}))
        .await.unwrap();
    let mut incoming = f.message();
    incoming["incoming_sid"] = json!(IN);
    assert!(c.call("phone.review", incoming).await.is_ok());
    assert!(c.call("phone.review", f.message()).await.is_ok());
    assert_eq!(f.sim.lock().unwrap().posts.len(), 1);
    c.k.shutdown().await;
    callback.await.unwrap();
}

#[tokio::test]
async fn proof_arriving_after_review_requires_a_fresh_owner_decision() {
    let f = Fixture::with_recovery(Default::default(), true).await;
    let (receipt, proof) = lose_ack(&f).await;
    f.owner.k.clock().advance(2 * MINUTE);
    let review = review_abandon(&f.owner, &receipt).await;
    let (url, callback) = callback_server(&f.owner, &proof).await;
    assert_eq!(report(url.clone(), OUT).await, 204);
    assert!(f.owner.call("phone.abandon", abandon_input(&review)).await.is_err());
    assert!(f.owner.call("phone.abandon_review", json!({"id":receipt})).await.is_err());
    assert_eq!(f.recent().await["unresolved"], true);

    f.sim.lock().unwrap().recovery_status = Some("404 Not Found");
    let input = json!({"id":f.line["id"],"recover_receipt":receipt});
    assert_eq!(f.owner.call("phone.recent", input).await.unwrap_err().code, Code::Uncertain);
    let failed = review_abandon(&f.owner, &receipt).await;
    assert_ne!(failed["version"], review["version"]);
    assert!(f.owner.call("phone.abandon", abandon_input(&review)).await.is_err());

    assert_eq!(report(url, OTHER_OUT).await, 204);
    assert!(f.owner.call("phone.abandon", abandon_input(&failed)).await.is_err());
    let review = review_abandon(&f.owner, &receipt).await;
    assert_eq!(review["proof"], "ambiguous");
    f.owner.call("phone.abandon", abandon_input(&review)).await.unwrap();
    assert_eq!(f.recent().await["unresolved"], false);
    let saved = f.owner.call("receipts.get", json!({"id":receipt})).await.unwrap();
    assert_eq!(saved["response"]["callback_sid"], OUT);
    assert_eq!(saved["response"]["conflicting_callback_sid"], OTHER_OUT);
    assert_eq!(saved["state"], "uncertain");
    assert_eq!(f.sim.lock().unwrap().posts.len(), 1);
    f.owner.k.shutdown().await;
    callback.await.unwrap();
}

#[tokio::test]
async fn disconnected_line_recovery_works_offline_and_survives_a_different_line_id() {
    let f = Fixture::with_recovery(Default::default(), true).await;
    let (receipt, proof) = lose_ack(&f).await;
    let c = &f.owner;
    let (url, callback) = callback_server(c, &proof).await;
    assert_eq!(report(url.clone(), OUT).await, 204);
    c.call("phone.disconnect", json!({"id":f.line["id"]})).await.unwrap();
    assert_eq!(c.call("phone.line", json!({})).await.unwrap(), Value::Null);
    assert_eq!(report(url.clone(), OTHER_OUT).await, 403);
    c.k.clock().advance(2 * MINUTE);
    let disconnected = review_abandon(c, &receipt).await;
    assert_eq!(disconnected["original_line_connected"], false);
    assert_eq!(disconnected["proof"], "ready");
    let replacement = c.call("phone.connect", setup()).await.unwrap();
    assert_ne!(replacement["id"], f.line["id"]);
    assert!(c.call("phone.abandon", abandon_input(&disconnected)).await.is_err());
    assert_eq!(report(url, OTHER_OUT).await, 403);
    let mut message = f.message();
    message["line_id"] = replacement["id"].clone();
    assert_eq!(c.call("phone.review", message.clone()).await.unwrap_err().code, Code::Uncertain);
    c.call("phone.disconnect", json!({"id":replacement["id"]})).await.unwrap();
    let review = review_abandon(c, &receipt).await;
    c.call("phone.abandon", abandon_input(&review)).await.unwrap();

    let home = c.k.home().clone();
    let clock = c.k.clock().clone();
    c.k.shutdown().await;
    callback.await.unwrap();
    let k = testkit::open(home, clock, Fixture::modules(&f.url, Default::default(), false));
    k.start().await.unwrap();
    let owner = testkit::owner(&k);
    let fresh = owner.call("phone.connect", setup()).await.unwrap();
    message["line_id"] = fresh["id"].clone();
    assert_eq!(owner.call("phone.review", message).await.unwrap_err().code, Code::Conflict);
    let history = owner.call("phone.recent", json!({"id":fresh["id"]})).await.unwrap();
    assert_eq!(history["unresolved"], false);
    assert!(history["calls"].as_array().unwrap().iter().all(|row| row["incoming"] == true));
    let saved = owner.call("receipts.get", json!({"id":receipt})).await.unwrap();
    assert_eq!(saved["response"]["callback_sid"], OUT);
    assert!(saved["response"]["abandoned_at"].is_i64());
    assert_eq!(saved["state"], "uncertain");
    assert_eq!(f.sim.lock().unwrap().posts.len(), 1);
}
