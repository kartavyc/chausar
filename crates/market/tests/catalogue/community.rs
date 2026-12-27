use super::common::Desk;
use chausar_kernel::{Actor, Ctx, Role, machine::describe};
use chausar_market::catalog::community::SubmissionMachine;
use serde_json::{Value, json};

async fn ok(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

async fn other(d: &Desk, name: &str) -> Ctx {
    let w = d.ok("workspaces.create", json!({"name":name,"kind":"business"})).await;
    d.k.ctx(Actor::Owner, w["id"].as_str())
}

fn revision(x: &Value) -> Value {
    json!({"id":x["id"],"fingerprint":x["fingerprint"]})
}

async fn submit(c: &Ctx, draft: &Value) -> Value {
    let e = ok(c, "market.share_preview", draft.clone()).await;
    let x = ok(c, "market.submit", json!({"draft":draft,"fingerprint":e["fingerprint"]})).await;
    assert_eq!(x["state"], "pending");
    x
}

async fn skill(d: &Desk) -> Value {
    let s=d.ok("skills.save",json!({"name":"client-notes","description":"Summarise each meeting.","body":"Record one agreed action per meeting."})).await;
    json!({"kind":"skill","item":s["id"],"version":"1.0.0","changes":"First release"})
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_host_may_publish_the_exact_edition_and_withdrawal_preserves_local_copies() {
    assert!(describe::<SubmissionMachine>().audit().is_empty());
    let d = Desk::new().await;
    let c = &d.c;
    let buyer = other(&d, "Buyer").await;
    let later = other(&d, "Later").await;
    let draft = skill(&d).await;
    let pending = submit(c, &draft).await;
    let q = json!({"source":pending["source"]});
    let lookup = json!({"kind":"skill","id":pending["package_id"],"source":pending["source"]});
    let approve = json!({"revision":revision(&pending),"decision":"approve"});
    assert!(
        c.call("market.submit", json!({"draft":draft,"fingerprint":pending["fingerprint"]})).await.is_err()
    );
    assert_eq!(ok(&buyer, "market.submissions", json!({})).await["items"], json!([]));
    assert_eq!(ok(&buyer, "market.search", q.clone()).await["items"], json!([]));
    assert!(buyer.call("market.get", lookup.clone()).await.is_err());
    let paired = c.clone().with_paired(true);
    assert_eq!(ok(&paired, "market.submissions", json!({})).await["can_review"], false);
    let member = c.clone().with_actor(Actor::Person { device_id: "test".into(), role: Role::Member });
    let agent = c.clone().with_actor(Actor::Agent { agent_id: "agt_test".into(), run_id: "run_test".into() });
    for actor in [&buyer, &paired, &member, &agent] {
        assert!(actor.call("market.review_files", revision(&pending)).await.is_err());
        assert!(actor.call("market.review", approve.clone()).await.is_err());
    }
    assert!(buyer.call("market.withdraw", revision(&pending)).await.is_err());
    assert_eq!(ok(c, "market.review_files", revision(&pending)).await["fingerprint"], pending["fingerprint"]);
    let mut wrong = approve.clone();
    wrong["revision"]["fingerprint"] = json!("stale");
    assert!(c.call("market.review", wrong).await.is_err());
    assert_eq!(ok(c, "market.review", approve.clone()).await["state"], "published");
    let page = ok(&buyer, "market.get", lookup.clone()).await;
    assert_eq!(page["version"], "1.0.0");
    assert!(!page.to_string().contains(c.workspace().unwrap()));
    let mut install = lookup.clone();
    install["content"] = page["content"].clone();
    let added = ok(&buyer, "market.install", install.clone()).await;
    let mut next = draft.clone();
    next["version"] = json!("1.1.0");
    next["changes"] = json!("Clarify scope");
    let second = submit(c, &next).await;
    assert_eq!(ok(&buyer, "market.get", lookup.clone()).await["version"], "1.0.0");
    let no = ok(c, "market.review", json!({"revision":revision(&second),"decision":"instructions"})).await;
    assert_eq!(no["state"], "declined");
    assert_eq!(no["decision"], "instructions");
    assert_eq!(ok(&buyer, "market.get", lookup.clone()).await["version"], "1.0.0");
    let final_ = submit(c, &next).await;
    ok(c, "market.review", json!({"revision":revision(&final_),"decision":"approve"})).await;
    assert!(later.call("market.install", install.clone()).await.is_err());
    let newest = ok(&later, "market.get", lookup.clone()).await;
    assert_eq!(newest["version"], "1.1.0");
    install["content"] = newest["content"].clone();
    ok(c, "market.withdraw", revision(&final_)).await;
    assert!(later.call("market.install", install).await.is_err());
    assert!(later.call("market.get", lookup.clone()).await.is_err());
    assert_eq!(ok(&buyer, "market.search", q.clone()).await["items"], json!([]));
    assert_eq!(
        ok(&buyer, "market.installation", json!({"installation":added["installation"]})).await["version"],
        "1.0.0"
    );
    assert_eq!(ok(&buyer, "market.installed", q).await["items"][0]["version"], "1.0.0");
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn stale_or_private_previews_do_not_leave_a_submission() {
    let d = Desk::new().await;
    let draft = skill(&d).await;
    let mut changed = draft.clone();
    let first = d.ok("market.share_preview", draft).await;
    changed["changes"] = json!("This was not reviewed.");
    assert!(
        d.c.call("market.submit", json!({"draft":changed,"fingerprint":first["fingerprint"]})).await.is_err()
    );
    changed["changes"] = json!("Customer mailbox simulated_recipient@synthetic.tld");
    assert!(d.c.call("market.share_preview", changed).await.is_err());
    assert_eq!(d.ok("market.submissions", json!({})).await["items"], json!([]));
    d.k.shutdown().await;
}
