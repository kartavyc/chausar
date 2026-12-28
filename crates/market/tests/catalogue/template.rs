use super::common::{Desk, edit, shipped, write};
use chausar_kernel::{Actor, Code, Role};
use serde_json::{Value, json};

async fn request(d: &Desk, id: &str) -> Value {
    let page = d.get("agent", id, None).await;
    json!({"kind": "agent", "id": id, "content": page["content"]})
}

#[tokio::test]
async fn replay_reopens_the_same_agent_without_restoring_edits_or_schedules() {
    let d = Desk::new().await;
    let input = request(&d, "weekly-reporter").await;
    let first = d.ok("market.install", input.clone()).await;
    let id = &first["items"][0]["id"];
    d.ok("agents.update", json!({"id":id,"instructions":"My own weekly note.","skills":["@none"]})).await;
    let paused = d
        .ok(
            "routines.save",
            json!({
                "title":"My note","schedule":{"cron":"15 17 * * 5"},
                "do":{"agent_id":id,"prompt":"Review receipts."},"paused":true
            }),
        )
        .await;
    d.ok("agents.pause", json!({"id":id})).await;
    let again = d.ok("market.install", input.clone()).await;
    assert_eq!(again["installation"], first["installation"]);
    assert_eq!(again["items"], first["items"]);
    let agent = d.ok("agents.get", json!({"id":id})).await;
    assert_eq!(agent["instructions"], "My own weekly note.");
    assert_eq!(agent["skills"], json!(["@none"]));
    assert_eq!(agent["state"], "paused");
    assert_eq!(d.ok("skills.list", json!({})).await.as_array().unwrap().len(), 1);
    let routines = d.ok("routines.list", json!({})).await;
    assert_eq!(routines.as_array().unwrap().len(), 1);
    assert_eq!(routines[0]["id"], paused["id"]);
    assert_eq!(routines[0]["state"], "paused");
    assert_eq!(routines[0]["do"]["prompt"], "Review receipts.");
    assert!(d.brain.seen().is_empty());

    let mut stale = input.clone();
    stale["content"] = json!("stale");
    assert_eq!(d.c.call("market.install", stale).await.unwrap_err().code, Code::Conflict);
    let member = d.c.clone().with_actor(Actor::Person { device_id: "no-access".into(), role: Role::Member });
    assert!(member.call("market.install", input.clone()).await.is_err());
    let other = d.ok("workspaces.create", json!({"name":"Another desk","kind":"business"})).await;
    let c = d.k.ctx(Actor::Owner, other["id"].as_str());
    assert!(c.call("market.installation", json!({"installation":first["installation"]})).await.is_err());
    let second = c.call("market.install", input.clone()).await.unwrap();
    assert_ne!(second["items"], first["items"]);
    assert_eq!(c.call("routines.list", json!({})).await.unwrap(), json!([]));
    d.ok("agents.archive", json!({"id":id})).await;
    assert!(d.c.call("market.install", input.clone()).await.is_err());
    d.ok("market.remove", json!({"installation":first["installation"]})).await;
    let replacement = d.ok("market.install", input).await;
    assert_ne!(replacement["items"], first["items"]);
    assert_eq!(d.ok("skills.list", json!({})).await.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn a_preinstalled_skill_is_bound_by_id_and_edited_or_disabled_copies_are_never_granted() {
    let d = Desk::new().await;
    let skill = d.install("skill", "payment-reminder", None, json!({})).await;
    let id = &skill["items"][0]["id"];
    let input = request(&d, "bookkeeper").await;
    d.ok("skills.switch", json!({"id":id, "on":false})).await;
    assert_eq!(d.c.call("market.install", input.clone()).await.unwrap_err().code, Code::Conflict);
    d.ok("skills.switch", json!({"id":id, "on":true})).await;
    let first = d.ok("market.install", input.clone()).await;
    let agent = d.ok("agents.get", json!({"id":first["items"][0]["id"]})).await;
    assert_eq!(agent["skills"], json!([id]));
    let remove = json!({"installation":skill["installation"]});
    assert_eq!(d.c.call("market.remove", remove).await.unwrap_err().code, Code::Conflict);
    d.ok("market.remove", json!({"installation":first["installation"]})).await;
    let edit = d
        .ok(
            "skills.save",
            json!({"id":id,"name":"payment-reminder","expected_version":1,
        "description":"Mine","body":"My own procedure."}),
        )
        .await;
    assert_eq!(d.c.call("market.install", input).await.unwrap_err().code, Code::Conflict);
    assert_eq!(d.ok("skills.get", json!({"id":id})).await["current"], edit["current"]);
    assert_eq!(d.ok("market.installed", json!({"kind":"agent"})).await["items"], json!([]));
}

#[tokio::test]
async fn setup_collects_missing_apps_from_the_installed_template_and_skill_once() {
    let d = Desk::new().await;
    let (source, dir) = d.folder("studio").await;
    let publisher = ("studio", "Studio");
    let mut skill = shipped("skills", "enquiry-reply");
    edit(&mut skill, "package.yaml", |m| m["needs"]["connectors"] = json!(["mail", "slack"]));
    write(&dir, skill, publisher, "1.0.0", None);
    write(&dir, shipped("agents", "front-desk"), publisher, "1.0.0", None);
    let first = d.install("agent", "front-desk", Some(&source), json!({})).await;
    let second = d.install("agent", "front-desk", Some(&source), json!({})).await;
    assert_eq!(second["installation"], first["installation"]);
    let apps: Vec<_> = second["steps"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["action"] == "connect" && s["done"] == false)
        .map(|s| s["target"].as_str().unwrap())
        .collect();
    assert_eq!(apps, ["mail", "slack"]);
    assert_eq!(second["health"]["state"], "needs_you");
    let other_source = request(&d, "front-desk").await;
    assert_eq!(d.c.call("market.install", other_source).await.unwrap_err().code, Code::Conflict);
}

#[tokio::test]
async fn two_windows_can_only_claim_one_template() {
    let d = Desk::new().await;
    let input = request(&d, "sales-follow-up").await;
    let (a, b) = tokio::join!(d.c.call("market.install", input.clone()), d.c.call("market.install", input));
    assert!(a.is_ok() || b.is_ok());
    match (a, b) {
        (Ok(a), Ok(b)) => assert_eq!(a["installation"], b["installation"]),
        (Err(e), _) | (_, Err(e)) => assert_eq!(e.code, Code::Conflict),
    }
    assert_eq!(d.ok("market.installed", json!({"kind":"agent"})).await["items"].as_array().unwrap().len(), 1);
    assert_eq!(d.ok("agents.list", json!({})).await.as_array().unwrap().len(), 2);
}
