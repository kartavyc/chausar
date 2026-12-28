use super::{Actor, Autonomy, Desk, Reach, Role, Value, json, ok, other, revision, skill, submit};
use chausar_kernel::HOUR;
use chausar_market::catalog::community::links::page;

const CREATE: &str = "market.preview_link_create";
const REVOKE: &str = "market.preview_link_revoke";
const REVIEW: &str = "market.preview_target";

fn token(created: &Value) -> &str {
    created["path"].as_str().unwrap().strip_prefix("/market-preview/").unwrap()
}

fn handle(created: &Value) -> Value {
    json!({"id":created["link"]["id"]})
}

#[tokio::test]
async fn public_card_never_includes_the_package_and_the_handoff_cannot_follow_a_replacement() {
    let d = Desk::new().await;
    let buyer = other(&d, "Other desk").await;
    let mut draft = skill(&d).await;
    let first = submit(&d.c, &draft).await;
    let mut target = json!({"source":first["source"], "kind":"skill", "id":first["package_id"]});
    let mut pending = target.clone();
    pending["content"] = first["fingerprint"].clone();
    assert!(d.c.call(CREATE, pending).await.is_err());
    ok(&buyer, "market.review", json!({"revision":revision(&first),"decision":"approve"})).await;
    let detail = d.ok("market.get", target.clone()).await;
    target["content"] = detail["content"].clone();
    assert!(buyer.call(CREATE, target.clone()).await.is_err());
    let created = d.ok(CREATE, target.clone()).await;
    let html = page(&d.k, token(&created)).unwrap();
    assert!(html.contains("Summarise each meeting."));
    assert!(html.contains(&format!(
        "href=\"/market?panel=package:preview/{}\"",
        created["link"]["id"].as_str().unwrap()
    )));
    assert!(
        html.contains(&format!(
            "href=\"chausar://market-preview/{}\"",
            created["link"]["id"].as_str().unwrap()
        ))
    );
    for private in [
        token(&created),
        first["source"].as_str().unwrap(),
        d.c.workspace().unwrap(),
        "First release",
        "Record one agreed action",
        "SKILL.md",
        "install=",
        "package.yaml",
        "<script",
    ] {
        assert!(!html.contains(private));
    }
    let history = d.ok("market.submissions", json!({})).await;
    assert_eq!(history["preview_links"], json!([created["link"]]));
    assert!(!history.to_string().contains(token(&created)));
    let receipt: String =
        d.c.read(|db| {
            Ok(db.query_row(
                "SELECT key || request || response FROM receipts WHERE tool=?",
                [CREATE],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert!(!receipt.contains(token(&created)));
    assert_eq!(ok(&buyer, "market.submissions", json!({})).await["preview_links"], json!([]));
    assert_eq!(ok(&buyer, REVIEW, handle(&created)).await, target);
    assert_eq!(ok(&buyer, "market.installed", json!({"source":first["source"]})).await["items"], json!([]));
    draft["version"] = json!("1.1.0");
    let next = submit(&d.c, &draft).await;
    assert!(page(&d.k, token(&created)).is_some());
    d.ok("market.review", json!({"revision":revision(&next),"decision":"approve"})).await;
    assert!(page(&d.k, token(&created)).is_none());
    assert!(buyer.call(REVIEW, handle(&created)).await.is_err());
    assert!(d.c.call(CREATE, target).await.is_err());
    d.k.shutdown().await;
}

#[tokio::test]
async fn only_the_host_can_grant_and_revoke_and_the_public_token_is_not_a_review_handle() {
    let d = Desk::new().await;
    let app = d.get("mcp", "notion", Some("chausar")).await;
    let target = json!({"kind":"mcp","id":"notion","source":"chausar","content":app["content"]});
    let created = d.ok(CREATE, target.clone()).await;
    let html = page(&d.k, token(&created)).unwrap();
    assert!(html.contains("Notion") && html.contains("ऐप"));
    assert!(!html.contains("https://") && !html.contains("mcp.notion"));
    assert!(page(&d.k, created["link"]["id"].as_str().unwrap()).is_none());
    assert!(d.c.call(REVIEW, json!({"id":token(&created)})).await.is_err());
    for malformed in
        ["", "%00", "a", &"A".repeat(64), &"z".repeat(64), &format!("{}/", token(&created)), &"0".repeat(64)]
    {
        assert!(page(&d.k, malformed).is_none());
    }
    for field in ["content", "source", "id", "kind"] {
        let mut wrong = target.clone();
        wrong[field] = json!(if field == "kind" { "dashboard" } else { "imported" });
        assert!(d.c.call(CREATE, wrong).await.is_err());
    }
    let buyer = other(&d, "Separate").await;
    assert!(buyer.call(REVOKE, handle(&created)).await.is_err());
    for c in [
        d.c.clone().with_paired(true),
        d.c.clone().with_remote_origin(true),
        d.c.clone().with_actor(Actor::Person { device_id: "test".into(), role: Role::Member }),
        d.c.clone().with_actor(Actor::Agent { agent_id: "agt_test".into(), run_id: "run_test".into() }),
    ] {
        assert!(c.call(CREATE, target.clone()).await.is_err());
        assert!(c.call(REVOKE, handle(&created)).await.is_err());
    }
    for autonomy in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let workflow = d.c.clone().with_actor(Actor::Workflow {
            workflow_id: "wfl_test".into(),
            run_id: "run_test".into(),
            step: None,
            reach: Some(Reach { autonomy, agents: vec![], tools: None, author: None }),
        });
        for (op, input) in [(CREATE, target.clone()), (REVIEW, handle(&created)), (REVOKE, handle(&created))]
        {
            assert!(workflow.call(op, input).await.is_err());
        }
    }
    let replacement = d.ok(CREATE, target.clone()).await;
    assert!(page(&d.k, token(&created)).is_none());
    assert!(d.c.call(REVOKE, handle(&created)).await.is_err());
    assert!(page(&d.k, token(&replacement)).is_some());
    d.ok(REVOKE, handle(&replacement)).await;
    assert!(page(&d.k, token(&replacement)).is_none());
    assert!(buyer.call(REVIEW, handle(&replacement)).await.is_err());
    let final_link = d.ok(CREATE, target).await;
    d.k.clock().advance(HOUR);
    assert!(page(&d.k, token(&final_link)).is_none());
    assert!(buyer.call(REVIEW, handle(&final_link)).await.is_err());
    assert_eq!(d.ok("market.submissions", json!({})).await["preview_links"], json!([]));
    d.k.shutdown().await;
}

#[tokio::test]
async fn an_agent_preview_escapes_its_summary_and_ends_at_withdrawal() {
    let d = Desk::new().await;
    let agent = d
        .ok(
            "agents.create",
            json!({
                "name":"Brief editor","description":"Review <b>briefs</b> & notes.",
                "instructions":"A private instruction marker.", "tools":["objects.query"],"autonomy":"suggest"
            }),
        )
        .await;
    let submitted =
        submit(&d.c, &json!({"kind":"agent","item":agent["id"],"version":"1.0.0","changes":"Brief review"}))
            .await;
    d.ok("market.review", json!({"revision":revision(&submitted),"decision":"approve"})).await;
    let detail =
        d.get("agent", submitted["package_id"].as_str().unwrap(), submitted["source"].as_str()).await;
    let target = json!({
        "kind":"agent","source":submitted["source"],"id":detail["id"],"content":detail["content"]
    });
    let link = d.ok(CREATE, target.clone()).await;
    let html = page(&d.k, token(&link)).unwrap();
    assert!(html.contains("Review &lt;b&gt;briefs&lt;/b&gt; &amp; notes."));
    assert!(!html.contains("private instruction") && !html.contains("objects.query"));
    // Approval for local sharing predates this record. A new public grant must
    // run privacy checks again, including against records in the source workspace.
    d.ok(
        "objects.type_save",
        json!({"name":"account","title":"Account","plural":"Accounts",
        "title_field":"name","fields":[{"key":"name","title":"Name","kind":"text","required":true}]}),
    )
    .await;
    d.ok("objects.create", json!({"type":"account","fields":{"name":"Brief editor"}})).await;
    assert!(d.c.call(CREATE, target).await.is_err());
    d.ok("market.withdraw", revision(&submitted)).await;
    assert!(page(&d.k, token(&link)).is_none());
    assert!(d.c.call(REVIEW, handle(&link)).await.is_err());
    d.k.shutdown().await;
}

#[tokio::test]
async fn shipped_agent_links_are_bound_to_the_whole_plan_without_sharing_its_files() {
    let d = Desk::new().await;
    let detail = d.get("agent", "weekly-reporter", Some("chausar")).await;
    let target =
        json!({"source":"chausar","kind":"agent","id":"weekly-reporter","content":detail["content"]});
    let mut wrong = target.clone();
    wrong["content"] = d.get("skill", "weekly-summary", Some("chausar")).await["content"].clone();
    assert!(d.c.call(CREATE, wrong).await.is_err());
    let created = d.ok(CREATE, target.clone()).await;
    let html = page(&d.k, token(&created)).unwrap();
    assert!(html.contains("Weekly reporter"));
    assert!(!html.contains("weekly-summary") && !html.contains("You write the owner's weekly report"));
    assert_eq!(d.ok(REVIEW, handle(&created)).await, target);
    assert_eq!(d.ok("market.installed", json!({"source":"chausar"})).await["items"], json!([]));
}
