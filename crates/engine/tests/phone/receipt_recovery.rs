use super::*;
use chausar_server::{App, Config, OwnerToken};

async fn lose_ack(f: &Fixture) -> (Value, reqwest::Url) {
    f.record(true).await;
    f.sim.lock().unwrap().drop_outbound_ack = true;
    let quote = f.quote().await;
    let err = f.owner.call("phone.speak", quote.clone()).await.unwrap_err();
    assert_eq!(err.code, Code::Uncertain);
    assert!(f.owner.call("phone.speak", quote).await.is_err());
    let sim = f.sim.lock().unwrap();
    assert_eq!(sim.posts.len(), 1);
    let url = reqwest::Url::parse(&sim.posts[0].1["StatusCallback"]).unwrap();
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
    f.sim.lock().unwrap().wrong_recovery_read = false;
    let recovered = owner.call("phone.recent", input).await.unwrap();
    assert_eq!(recovered["calls"][0]["parties"], parties(&f, OUT));
    assert_eq!(recovered["unresolved"], false);
    assert_eq!(recovered["recovery"], json!([]));
    let saved = owner.call("receipts.get", json!({"id":receipt})).await.unwrap();
    assert_eq!(saved["state"], "confirmed");
    assert_eq!(saved["attempts"], 1);
    assert_eq!(saved["response"]["parties"]["sid"], OUT);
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
