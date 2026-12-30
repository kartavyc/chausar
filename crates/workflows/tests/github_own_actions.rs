//! What a workflow does on GitHub comes back as a signed event. It must not start that workflow
//! again, and everything that others do still must, from the same account too. The answers here are
//! the ones `connect/tests/github_actions.rs` holds the real connector to.
mod common;

use axum::body::{Body, to_bytes};
use axum::http::Request;
use chausar_kernel::{
    Actor, Ctx, Dispatch, Effect, Error, MINUTE, Module, Op, Receipt, Result, Setup, testkit,
};
use chausar_server::Routes;
use common::{Bench, World, lines, modules, node, start, tool, until};
use hmac::{Hmac, KeyInit, Mac};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::Sha256;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tower::ServiceExt;

/// The account Chausar works from, which its owner uses as well.
const ASHA: u64 = 4242;
const RAVI: u64 = 77;
/// The first comment or review gets the ID after this one.
const BEFORE: u64 = 554;

#[derive(Default)]
struct GitHub {
    made: AtomicU64,
    labels: Mutex<Vec<String>>,
    /// Keeps GitHub from answering what it has already done.
    slow: AtomicBool,
    /// The answer never arrives.
    lost: AtomicBool,
}
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
struct Act {
    repo: String,
    number: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    body: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    labels: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key: Option<String>,
}
impl GitHub {
    fn answer(&self, tool: &str, i: &Act) -> Value {
        let mut all = self.labels.lock().unwrap();
        match tool {
            "github.add_labels" => {
                let mut new = i.labels.clone().unwrap();
                new.retain(|l| !all.contains(l));
                all.extend(new.clone());
                json!({"labels": *all, "added": new, "account_id": ASHA.to_string()})
            }
            "github.remove_label" => {
                let label = i.label.clone().unwrap();
                if !all.contains(&label) {
                    return json!({"removed": false});
                }
                all.retain(|l| *l != label);
                json!({"labels": *all, "removed": true, "account_id": ASHA.to_string()})
            }
            _ => {
                let id = BEFORE + 1 + self.made.fetch_add(1, SeqCst);
                json!({"id": id.to_string(), "url": url(id)})
            }
        }
    }
    async fn act(&self, c: &Ctx, tool: &str, i: Act) -> Result<Receipt> {
        let key = format!("{tool}:{}", i.key.as_deref().unwrap_or("none"));
        c.external(tool, &key, "Something on GitHub", json!(i), || async {
            let answer = self.answer(tool, &i);
            while self.slow.load(SeqCst) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            if self.lost.load(SeqCst) {
                Dispatch::Unknown("GitHub did not answer in time.".into())
            } else {
                Dispatch::Confirmed(answer)
            }
        })
        .await
    }
}
struct Tools(Arc<GitHub>);
#[async_trait::async_trait]
impl Module for Tools {
    fn name(&self) -> &'static str {
        "github_stand_in"
    }
    fn register(&self, s: &mut Setup) {
        for tool in ["github.comment", "github.review", "github.add_labels", "github.remove_label"] {
            let g = self.0.clone();
            s.ops.add(Op::new(Effect::Send, tool, "Do something on GitHub"), move |c: Ctx, i: Act| {
                let g = g.clone();
                async move {
                    let receipt = g.act(&c, tool, i).await?;
                    Ok::<Value, Error>(receipt.response.unwrap_or(Value::Null))
                }
            });
        }
    }
}

struct Hook {
    app: axum::Router,
    path: String,
    secret: String,
    calls: AtomicU64,
}
impl Hook {
    /// A live workflow that answers every signed event with this one step.
    async fn live(b: &Bench, step: Value) -> Hook {
        let id = b
            .live(json!({
                "nodes": [node("in", "trigger", json!({"on": "webhook", "check": "body_signature"})), step],
                "edges": lines("in>act"),
            }))
            .await;
        let setup = b.op("workflows.hook_secret", json!({"workflow_id": id, "node_id": "in"})).await;
        Hook {
            app: chausar_workflows::Hooks.routes(&b.k),
            path: setup["path"].as_str().unwrap().into(),
            secret: setup["secret"].as_str().unwrap().into(),
            calls: AtomicU64::new(0),
        }
    }
    async fn post(&self, event: &Value) -> (u16, Value) {
        let body = event.to_string();
        let mut mac = Hmac::<Sha256>::new_from_slice(self.secret.as_bytes()).unwrap();
        mac.update(body.as_bytes());
        let tag = hex::encode(mac.finalize().into_bytes());
        let request = Request::post(&self.path)
            .header("content-type", "application/json")
            .header("x-github-delivery", format!("delivery-{}", self.calls.fetch_add(1, SeqCst)))
            .header("x-hub-signature-256", format!("sha256={tag}"))
            .body(Body::from(body))
            .unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status().as_u16();
        let bytes = to_bytes(response.into_body(), 1 << 20).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap())
    }
    /// This event starts a run, which gets to its end.
    async fn starts(&self, b: &Bench, event: &Value) -> String {
        let (status, body) = self.post(event).await;
        assert_eq!(status, 202, "{event} {body}");
        let run = body["run_id"].as_str().unwrap().to_string();
        b.until(&run, &["done"]).await;
        run
    }
    async fn own(&self, event: &Value) {
        let (status, body) = self.post(event).await;
        assert_eq!((status, &body["own_action"]), (200, &json!(true)), "{event} {body}");
    }
}

async fn bench() -> (Bench, Arc<GitHub>) {
    let (w, g) = (Arc::new(World::default()), Arc::new(GitHub::default()));
    let mut all = modules(&w, 0);
    all.push(Box::new(Tools(g.clone())));
    (Bench { k: testkit::kernel(all).await, w }, g)
}
fn allowed(b: &Bench) {
    b.allow(&["github.comment", "github.review", "github.add_labels", "github.remove_label"]);
}
fn act(tool_name: &str, more: Value) -> Value {
    let mut input = json!({"repo": "sample/shop", "number": 7});
    input.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    tool("act", tool_name, input)
}
fn url(id: u64) -> String {
    format!("https://github.com/sample/shop/issues/7#issuecomment-{id}")
}
fn event(action: &str, on: &str, number: u64, by: u64) -> Value {
    let mut e = json!({"action": action, "repository": {"id": 5, "full_name": "Sample/Shop"},
        "sender": {"id": by, "login": "somebody"}});
    e[on] = json!({"number": number, "id": 7000 + number});
    e
}
fn comment(action: &str, id: u64) -> Value {
    let mut e = event(action, "issue", 7, ASHA);
    e["comment"] = json!({"id": id, "html_url": url(id), "body": "Thanks"});
    e
}
fn label(action: &str, on: &str, number: u64, name: &str, by: u64) -> Value {
    let mut e = event(action, on, number, by);
    e["label"] = json!({"name": name});
    e
}
fn opened() -> Value {
    event("opened", "issue", 7, RAVI)
}
fn runs(b: &Bench) -> usize {
    b.sql("SELECT id FROM workflow_runs").len()
}

#[tokio::test(flavor = "multi_thread")]
async fn its_own_comment_starts_nothing_and_every_other_event_still_does() {
    let (b, g) = bench().await;
    allowed(&b);
    let hook = Hook::live(&b, act("github.comment", json!({"body": "Thanks"}))).await;
    hook.starts(&b, &opened()).await;

    hook.own(&comment("created", 555)).await;
    assert_eq!(hook.post(&comment("created", 555)).await.1["duplicate"], true, "sent again by GitHub");
    assert_eq!(runs(&b), 1);

    // The owner writes the same words from the same account, and changes what the workflow wrote.
    hook.starts(&b, &comment("created", 900)).await;
    hook.starts(&b, &comment("edited", 555)).await;
    // The number of a comment says nothing about a review.
    let mut review = event("submitted", "pull_request", 7, ASHA);
    review["review"] = json!({"id": 555});
    hook.starts(&b, &review).await;
    // Another repository on another server can have used the same number.
    let mut elsewhere = comment("created", 555);
    elsewhere["repository"]["full_name"] = json!("sample/other");
    elsewhere["comment"]["html_url"] = json!("https://git.example/sample/other/issues/7#issuecomment-555");
    hook.starts(&b, &elsewhere).await;
    // A different workflow may well be there to answer it.
    let other = Hook::live(&b, act("github.review", json!({"body": "Fine"}))).await;
    other.starts(&b, &comment("created", 555)).await;

    // The step still has the old name of the repository, and GitHub's answer the present one.
    let say = json!({"repo": "sample/old-name", "number": 7, "body": "Thanks"});
    let old = Hook::live(&b, tool("act", "github.comment", say)).await;
    old.starts(&b, &opened()).await;
    old.own(&comment("created", BEFORE + g.made.load(SeqCst))).await;
    b.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_approved_review_is_known_as_its_own() {
    let (b, _g) = bench().await;
    let hook = Hook::live(&b, act("github.review", json!({"body": "Fine"}))).await;
    let run = hook.post(&opened()).await.1["run_id"].as_str().unwrap().to_string();
    let view = until(&b.k, &run, &["waiting"]).await;
    let id = view["waits"][0]["key"].as_str().unwrap().strip_prefix("approval:").unwrap().to_string();
    b.op("approvals.answer", json!({"id": id, "seen": testkit::seen(&id), "approve": true})).await;
    b.until(&run, &["done"]).await;

    let mut review = event("submitted", "pull_request", 7, ASHA);
    review["review"] = json!({"id": 555, "state": "approved"});
    hook.own(&review).await;
    review["review"]["id"] = json!(556);
    assert_eq!(hook.post(&review).await.0, 202);
    b.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_event_that_overtakes_the_answer_waits_for_it() {
    let (b, g) = bench().await;
    allowed(&b);
    let hook = Hook::live(&b, act("github.comment", json!({"body": "Thanks"}))).await;
    g.slow.store(true, SeqCst);
    assert_eq!(hook.post(&opened()).await.0, 202);
    testkit::eventually("the comment to be on GitHub", || g.made.load(SeqCst) == 1).await;

    let (own, others) = (comment("created", 555), comment("created", 900));
    let answer = async {
        tokio::time::sleep(Duration::from_millis(600)).await;
        assert_eq!(runs(&b), 1, "nobody can tell yet");
        g.slow.store(false, SeqCst);
    };
    let ((), (status, body), ()) = tokio::join!(hook.own(&own), hook.post(&others), answer);
    assert_eq!(status, 202, "{body}");
    assert_eq!(runs(&b), 2);
    b.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_action_with_a_lost_answer_proves_nothing() {
    let (b, g) = bench().await;
    allowed(&b);
    let hook = Hook::live(&b, act("github.comment", json!({"body": "Thanks"}))).await;
    g.lost.store(true, SeqCst);
    assert_eq!(hook.post(&opened()).await.0, 202);
    testkit::eventually("the receipt to be uncertain", || {
        b.sql("SELECT state FROM receipts") == ["uncertain"]
    })
    .await;
    assert_eq!(hook.post(&comment("created", 555)).await.0, 202);
    b.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_label_it_really_added_accounts_for_one_event_soon_after() {
    let (b, g) = bench().await;
    allowed(&b);
    g.labels.lock().unwrap().push("old".into());
    let hook = Hook::live(&b, act("github.add_labels", json!({"labels": ["needs review", "old"]}))).await;
    hook.starts(&b, &opened()).await;

    let own = label("labeled", "issue", 7, "Needs review", ASHA);
    for others in [
        label("labeled", "issue", 7, "needs review", RAVI),
        label("labeled", "issue", 8, "needs review", ASHA),
        // It was there already, so this one was taken off and put back by the owner.
        label("labeled", "issue", 7, "old", ASHA),
        label("unlabeled", "issue", 7, "needs review", ASHA),
    ] {
        hook.starts(&b, &others).await;
    }
    hook.own(&own).await;
    assert_eq!(hook.post(&own).await.1["duplicate"], true, "sent again by GitHub");
    // The same label, put on once more by the owner.
    let mut later = own.clone();
    later["issue"]["updated_at"] = json!("2026-12-28T10:00:00Z");
    hook.starts(&b, &later).await;

    g.labels.lock().unwrap().clear();
    hook.starts(&b, &event("reopened", "issue", 7, RAVI)).await;
    b.k.clock().advance(11 * MINUTE);
    later["issue"]["updated_at"] = json!("2026-12-28T11:00:00Z");
    hook.starts(&b, &later).await;
    b.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_label_it_really_removed_accounts_for_one_event() {
    let (b, g) = bench().await;
    allowed(&b);
    g.labels.lock().unwrap().push("old".into());
    let hook = Hook::live(&b, act("github.remove_label", json!({"label": "old"}))).await;
    hook.starts(&b, &opened()).await;
    // This run found nothing to remove, so it has no event of its own.
    hook.starts(&b, &event("reopened", "issue", 7, RAVI)).await;

    let mut gone = label("unlabeled", "pull_request", 7, "old", ASHA);
    hook.own(&gone).await;
    gone["pull_request"]["updated_at"] = json!("2026-12-28T10:00:00Z");
    hook.starts(&b, &gone).await;
    b.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn work_it_hands_to_a_workflow_or_an_agent_is_its_own_too() {
    let (b, g) = bench().await;
    allowed(&b);
    let mut inner = act("github.comment", json!({"body": "Thanks"}));
    inner["id"] = json!("say");
    let inner = b.live(json!({"nodes": [start(), inner], "edges": lines("start>say")})).await;
    let hook = Hook::live(&b, node("act", "workflow", json!({"workflow_id": inner}))).await;
    let run = hook.starts(&b, &opened()).await;
    hook.own(&comment("created", 555)).await;

    // The part of the agents module's table that says who asked for what.
    let ws = testkit::first_workspace(&b.k);
    let by = |actor: Actor| serde_json::to_string(&actor).unwrap();
    let workflow = by(Actor::Workflow { workflow_id: "any".into(), run_id: run, step: None, reach: None });
    let owner = by(Actor::Owner);
    b.k.db()
        .write(|tx| {
            tx.execute_batch(
                "CREATE TABLE runs(id TEXT PRIMARY KEY, workspace_id TEXT, parent_run_id TEXT, actor TEXT)",
            )?;
            for (id, parent, actor) in [
                ("run_asked", None, &workflow),
                ("run_helper", Some("run_asked"), &owner),
                ("run_chat", None, &owner),
            ] {
                tx.execute(
                    "INSERT INTO runs(id,workspace_id,parent_run_id,actor) VALUES(?,?,?,?)",
                    (id, &ws, parent, actor),
                )?;
            }
            Ok(())
        })
        .unwrap();
    for run in ["run_asked", "run_helper", "run_chat"] {
        let agent = b.k.ctx(Actor::Agent { agent_id: "agent_dev".into(), run_id: run.into() }, Some(&ws));
        let said = json!({"repo": "sample/shop", "number": 7, "body": "Done", "key": run});
        g.act(&agent, "github.comment", serde_json::from_value(said).unwrap()).await.unwrap();
    }
    hook.own(&comment("created", 556)).await;
    hook.own(&comment("created", 557)).await;
    // What the agent does in a chat of its own is not this workflow's doing.
    hook.starts(&b, &comment("created", 558)).await;
    b.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_checked_approved_comment_finishes_once_and_only_its_queued_event_is_skipped() {
    let (b, g) = bench().await;
    let hook = Hook::live(&b, act("github.comment", json!({"body": "Thanks"}))).await;
    g.lost.store(true, SeqCst);
    let run = hook.post(&opened()).await.1["run_id"].as_str().unwrap().to_string();
    let view = b.until(&run, &["waiting"]).await;
    let id = view["waits"][0]["key"].as_str().unwrap().strip_prefix("approval:").unwrap().to_string();
    b.op("approvals.answer", json!({"id":id,"seen":testkit::seen(&id),"approve":true})).await;
    testkit::eventually("approval to give way to receipt review", || {
        b.sql("SELECT state FROM receipts") == ["uncertain"]
            && b.sql("SELECT state FROM approvals") == ["failed"]
    })
    .await;
    let receipt = b.sql("SELECT id FROM receipts").pop().unwrap();
    let echo = hook.post(&comment("created", 555)).await.1["run_id"].as_str().unwrap().to_string();
    let other = hook.post(&comment("created", 900)).await.1["run_id"].as_str().unwrap().to_string();
    assert_eq!(b.sql("SELECT count(*) FROM workflow_runs WHERE state='queued'"), ["2"]);
    // Model the connector's successful read-back transaction, including the provider ID.
    b.k.db()
        .write(|tx| {
            tx.execute(
                "UPDATE receipts SET response=? WHERE id=?",
                (json!({"id":"555","url":url(555)}).to_string(), &receipt),
            )?;
            chausar_kernel::external::settle(tx, &receipt, true, None)?;
            Ok(())
        })
        .unwrap();
    b.until(&run, &["done"]).await;
    b.until(&echo, &["cancelled"]).await;
    let waiting = b.until(&other, &["waiting"]).await;
    assert!(waiting["waits"][0]["key"].as_str().unwrap().starts_with("approval:"));
    assert_eq!(b.sql("SELECT count(*) FROM approvals"), ["2"], "only the unrelated event asks again");
    assert_eq!(g.made.load(SeqCst), 1);
    b.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_confirmed_id_on_another_item_or_server_does_not_hide_an_event() {
    let (b, _) = bench().await;
    allowed(&b);
    let hook = Hook::live(&b, act("github.comment", json!({"body":"Thanks"}))).await;
    hook.starts(&b, &opened()).await;
    let mut elsewhere = comment("created", 555);
    elsewhere["issue"]["number"] = json!(8);
    hook.starts(&b, &elsewhere).await;
    let mut remote = comment("created", 555);
    remote["comment"]["html_url"] = json!("https://elsewhere.invalid/sample/shop/issues/7#issuecomment-555");
    hook.starts(&b, &remote).await;
    hook.own(&comment("created", 555)).await;
    b.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_issue_waits_for_the_exact_attempt_but_a_copied_reference_is_not_proof() {
    use sha2::Digest;
    let (b, _) = bench().await;
    allowed(&b);
    let hook = Hook::live(&b, act("github.comment", json!({"body":"Thanks"}))).await;
    let run = hook.starts(&b, &opened()).await;
    let ws = testkit::first_workspace(&b.k);
    let ctx = b.k.ctx(
        Actor::Workflow {
            workflow_id: "sample".into(),
            run_id: run,
            step: Some("another".into()),
            reach: None,
        },
        Some(&ws),
    );
    let words = json!("Check stock\n\n<!-- chausar:fixture -->");
    let digest = hex::encode(Sha256::digest(words.to_string()));
    let request =
        json!({"repo":"sample/shop","title":"Stock","github":{"account":ASHA,"body_digest":digest}});
    let lost = ctx
        .external("github.create_issue", "github.create_issue:stock", "Stock", request, || async {
            Dispatch::Unknown("No answer".into())
        })
        .await
        .unwrap_err();
    let id = lost.data.unwrap()["receipt_id"].as_str().unwrap().to_string();
    let make = |number: u64| {
        let mut e = event("opened", "issue", number, ASHA);
        e["issue"]["title"] = json!("Stock");
        e["issue"]["body"] = words.clone();
        e["issue"]["html_url"] = json!(format!("https://github.com/sample/shop/issues/{number}"));
        e
    };
    let queued = hook.post(&make(9)).await.1["run_id"].as_str().unwrap().to_string();
    let copied = hook.post(&make(10)).await.1["run_id"].as_str().unwrap().to_string();
    let mut different = make(11);
    different["issue"]["body"] = json!("Check stock");
    hook.starts(&b, &different).await;
    assert_eq!(b.sql("SELECT count(*) FROM workflow_runs WHERE state='queued'"), ["2"]);
    b.k.db()
        .write(|tx| {
            let result =
                json!({"id":"7009","number":9,"url":make(9)["issue"]["html_url"],"account_id":"4242"});
            tx.execute("UPDATE receipts SET response=? WHERE id=?", (result.to_string(), &id))?;
            chausar_kernel::external::settle(tx, &id, true, None)?;
            Ok(())
        })
        .unwrap();
    b.until(&queued, &["cancelled"]).await;
    b.until(&copied, &["done"]).await;
    b.k.shutdown().await;
}
