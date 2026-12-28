mod agents;
mod links;
mod portraits;

use super::common::Desk;
use chausar_kernel::{Actor, Autonomy, Code, Ctx, Effect, Reach, Role, machine::describe};
use chausar_market::catalog::{community::SubmissionMachine, package};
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
    let history = ok(&buyer, "market.submissions", json!({})).await;
    assert_eq!(history["items"], json!([]));
    assert_eq!(history["review_queue"][0]["submission"]["id"], pending["id"]);
    assert_eq!(ok(&buyer, "market.search", q.clone()).await["items"], json!([]));
    assert!(buyer.call("market.get", lookup.clone()).await.is_err());
    let paired = c.clone().with_paired(true);
    let remote = c.clone().with_remote_origin(true);
    for actor in [&paired, &remote] {
        let data = ok(actor, "market.submissions", json!({})).await;
        assert_eq!(data["can_review"], false);
        assert!(data.get("review_queue").is_none());
    }
    let member = c.clone().with_actor(Actor::Person { device_id: "test".into(), role: Role::Member });
    let agent = c.clone().with_actor(Actor::Agent { agent_id: "agt_test".into(), run_id: "run_test".into() });
    for actor in [&paired, &remote, &member, &agent] {
        assert!(actor.call("market.review_files", revision(&pending)).await.is_err());
        assert!(actor.call("market.review", approve.clone()).await.is_err());
    }
    assert!(buyer.call("market.withdraw", revision(&pending)).await.is_err());
    let read = ok(&buyer, "market.review_files", revision(&pending)).await;
    assert_eq!(read["fingerprint"], pending["fingerprint"]);
    let mut wrong = approve.clone();
    wrong["revision"]["fingerprint"] = json!("stale");
    assert!(c.call("market.review", wrong).await.is_err());
    assert_eq!(ok(&buyer, "market.review", approve.clone()).await["state"], "published");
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
    assert_eq!(
        c.call("market.submit", json!({"draft":next,"fingerprint":second["fingerprint"]}))
            .await
            .unwrap_err()
            .code,
        Code::Conflict
    );
    next["changes"] = json!("Add a sample meeting summary");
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

#[tokio::test(flavor = "multi_thread")]
async fn host_reviews_only_submitted_bytes_and_sends_feedback_back_to_the_source_workspace() {
    let d = Desk::new().await;
    let source = other(&d, "Paper studio").await;
    let author = source.clone().with_paired(true);
    let reviewer = &d.c;
    let body = "Record a sample action after the meeting.";
    let name = "meeting-review";
    let save = |body| json!({"name":name,"description":"Summarise each meeting.","body":body});
    let original = ok(&source, "skills.save", save(body)).await;
    let draft = json!({"kind":"skill","item":original["id"],"version":"1.0.0","changes":"First release"});
    let first = submit(&author, &draft).await;
    let queue = ok(reviewer, "market.submissions", json!({})).await;
    assert_eq!(queue["review_queue"][0]["workspace_name"], "Paper studio");
    assert_eq!(queue["review_queue"][0]["submission"], first);
    let own = ok(&author, "market.submissions", json!({})).await;
    assert_eq!(own["items"], json!([first]));
    assert_eq!(own["can_review"], false);
    assert!(own.get("review_queue").is_none());

    let new_body = "Add the person responsible for each action.";
    ok(&source, "skills.save", save(new_body)).await;
    let detail = ok(reviewer, "market.review_files", revision(&first)).await;
    let frozen = detail["files"]["SKILL.md"].as_str().unwrap();
    assert!(frozen.contains(body));
    assert!(!frozen.contains(new_body));

    let approve = json!({"revision":revision(&first),"decision":"approve"});
    let reason = "Give a concrete example of the person responsible.";
    let reject = json!({"revision":revision(&first),"decision":"instructions","feedback":reason});
    assert!(author.call("market.review_files", revision(&first)).await.is_err());
    assert!(author.call("market.review", reject.clone()).await.is_err());
    for autonomy in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let workflow = source.clone().with_actor(Actor::Workflow {
            workflow_id: "wfl_test".into(),
            run_id: "run_test".into(),
            step: None,
            reach: Some(Reach { autonomy, agents: vec![], tools: None, author: None }),
        });
        for (operation, input) in [
            ("market.submissions", json!({})),
            ("market.review_files", revision(&first)),
            ("market.review", approve.clone()),
            ("market.review", reject.clone()),
        ] {
            assert_eq!(workflow.call(operation, input).await.unwrap_err().code, Code::Denied);
        }
    }
    let facts = reviewer.facts("market.review", &approve).await.unwrap().1;
    assert_eq!(facts.effect, Some(Effect::Publish));
    assert_eq!(facts.content.as_deref(), first["fingerprint"].as_str());
    assert_eq!(reviewer.facts("market.review", &reject).await.unwrap().1.effect, Some(Effect::Write));
    let mut invalid = reject.clone();
    invalid["feedback"] = json!("   ");
    assert_eq!(reviewer.call("market.review", invalid).await.unwrap_err().code, Code::InvalidInput);
    let rejected = ok(reviewer, "market.review", reject).await;
    assert_eq!(rejected["feedback"], reason);
    assert_eq!(rejected["state"], "declined");
    assert!(reviewer.call("market.review", approve).await.is_err());
    assert!(reviewer.call("market.review_files", revision(&first)).await.is_err());
    let history = ok(reviewer, "market.submissions", json!({})).await;
    assert_eq!(history["items"], json!([]));
    assert_eq!(history["review_queue"], json!([]));
    assert_eq!(ok(&author, "market.submissions", json!({})).await["items"], json!([rejected]));

    let second = submit(&author, &draft).await;
    assert_ne!(first["id"], second["id"]);
    assert_ne!(first["fingerprint"], second["fingerprint"]);
    let lookup = json!({"kind":"skill","id":second["package_id"],"source":second["source"]});
    assert!(reviewer.call("market.get", lookup.clone()).await.is_err());
    ok(&source, "skills.save", save("Use a checklist for tomorrow's meeting.")).await;
    let expected = ok(reviewer, "market.review_files", revision(&second)).await;
    assert!(expected["files"]["SKILL.md"].as_str().unwrap().contains(new_body));
    let published =
        ok(reviewer, "market.review", json!({"revision":revision(&second),"decision":"approve"})).await;
    assert_eq!(published["state"], "published");
    let listing = ok(reviewer, "market.get", lookup).await;
    let files = listing["files"].as_array().unwrap();
    let hash = package::sha256(expected["files"]["SKILL.md"].as_str().unwrap());
    assert!(files.iter().any(|file| file["path"] == "SKILL.md" && file["sha256"] == hash));
    assert!(!listing.to_string().contains(reason));
    assert!(!listing.to_string().contains("Paper studio"));
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn publication_rechecks_private_records_in_the_origin_and_leaves_the_version_reviewable() {
    let d = Desk::new().await;
    let reviewer = other(&d, "Moderation").await;
    let mut draft = skill(&d).await;
    let value = "Blue Turtle Workroom";
    draft["changes"] = json!(format!("Prepared for {value}"));
    let pending = submit(&d.c, &draft).await;
    d.ok(
        "objects.type_save",
        json!({"name":"account","title":"Account","plural":"Accounts","title_field":"name",
               "fields":[{"key":"name","title":"Name","kind":"text","required":true}]}),
    )
    .await;
    d.ok("objects.create", json!({"type":"account","fields":{"name":value}})).await;
    let approve = json!({"revision":revision(&pending),"decision":"approve"});
    assert_eq!(reviewer.call("market.review", approve).await.unwrap_err().code, Code::InvalidInput);
    assert_eq!(ok(&reviewer, "market.review_files", revision(&pending)).await["changes"], draft["changes"]);
    let rejection = json!({"revision":revision(&pending),"decision":"privacy"});
    assert_eq!(ok(&reviewer, "market.review", rejection).await["state"], "declined");
    d.k.shutdown().await;
}
