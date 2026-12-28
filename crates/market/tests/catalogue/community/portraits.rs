use super::{Actor, Code, Ctx, Desk, Role, Value, json, ok, other, package, revision, submit};
use chausar_market::catalog::{community::links::page, content};

const FILE: &str = "portrait.rgba";
const PREVIEW: &str = "market.share_preview";

async fn draft(d: &Desk) -> Value {
    let a = d
        .ok(
            "agents.create",
            json!({
                "name":"Sketch editor", "instructions":"Review a sketch.",
                "avatar":{"icon":"file:private-local-icon", "color":"#123456"}
            }),
        )
        .await;
    json!({"kind":"agent","item":a["id"],"version":"1.0.0","changes":"First sketch"})
}

async fn save(c: &Ctx, id: &Value, previous: &Value, rgba: Option<&str>) -> Value {
    ok(c, "agents.set_portrait", json!({"id":id,"previous":previous,"rgba":rgba})).await
}

#[tokio::test]
async fn only_the_reviewed_pixels_travel_and_reopening_keeps_the_recipients_edits() {
    let d = Desk::new().await;
    let buyer = other(&d, "Drawing desk").await;
    let mut input = draft(&d).await;
    let original = input["item"].clone();
    // The repeated digits look like contact information to a text scanner.
    let pixels = "abc12345678901ff".repeat(96 * 48);
    let rev = save(&d.c, &original, &json!(""), Some(&pixels)).await;
    let plain = d.ok(PREVIEW, input.clone()).await;
    assert!(plain["files"].get(FILE).is_none());
    assert!(!plain["files"].to_string().contains("portrait"));
    assert!(!plain["files"].to_string().contains("private-local-icon"));
    input["portrait_revision"] = rev.clone();
    let preview = d.ok(PREVIEW, input.clone()).await;
    assert_eq!(preview["files"][FILE], pixels);
    assert_ne!(preview["fingerprint"], plain["fingerprint"]);
    let raw = preview["files"].to_string();
    for local in [&original, &rev] {
        assert!(!raw.contains(local.as_str().unwrap()));
    }
    assert!(!raw.contains("private-local-icon"));
    let stale = json!({"draft":input,"fingerprint":plain["fingerprint"]});
    assert_eq!(d.c.call("market.submit", stale).await.unwrap_err().code, Code::Conflict);
    let pending = submit(&d.c, &input).await;
    assert_eq!(pending["fingerprint"], preview["fingerprint"]);
    save(&d.c, &original, &rev, None).await;
    let review = ok(&buyer, "market.review_files", revision(&pending)).await;
    assert_eq!(review["files"], preview["files"]);
    ok(&buyer, "market.review", json!({"revision":revision(&pending),"decision":"approve"})).await;
    let mut req = json!({"kind":"agent","source":pending["source"],"id":pending["package_id"]});
    let detail = ok(&buyer, "market.get", req.clone()).await;
    assert_eq!(detail["about"]["files"], review["files"]);
    let files = serde_json::from_value(plain["files"].clone()).unwrap();
    req["content"] = json!(package::hash_files(&files));
    assert_eq!(buyer.call("market.install", req.clone()).await.unwrap_err().code, Code::Conflict);
    req["content"] = detail["content"].clone();
    let link = d.ok("market.preview_link_create", req.clone()).await;
    let token = link["path"].as_str().unwrap().strip_prefix("/market-preview/").unwrap();
    let html = page(&d.k, token).unwrap();
    assert!(!html.contains(FILE) && !html.contains(&pixels[..64]));
    let installed = ok(&buyer, "market.install", req.clone()).await;
    let id = &installed["items"][0]["id"];
    let copy = ok(&buyer, "agents.get", json!({"id":id})).await;
    assert_ne!(*id, original);
    assert_ne!(copy["portrait"], rev);
    assert_eq!(copy["avatar"]["color"], "#123456");
    assert!(copy["avatar"]["icon"].is_null());
    assert_eq!(ok(&buyer, "agents.portrait", json!({"id":id,"revision":copy["portrait"]})).await, pixels);
    save(&buyer, id, &copy["portrait"], None).await;
    ok(&buyer, "market.install", req).await;
    assert!(ok(&buyer, "agents.get", json!({"id":id})).await["portrait"].is_null());
    assert!(d.brain.seen().is_empty());
    d.k.shutdown().await;
}

#[tokio::test]
async fn a_missing_revoked_foreign_or_substituted_portrait_cannot_be_submitted() {
    let d = Desk::new().await;
    let mut input = draft(&d).await;
    let id = input["item"].clone();
    let no_picture = d.ok(PREVIEW, input.clone()).await;
    let pixels = "00aabbff".repeat(96 * 96);
    input["portrait_revision"] = json!("missing");
    assert!(d.c.call(PREVIEW, input.clone()).await.is_err());
    let rev = save(&d.c, &id, &json!(""), Some(&pixels)).await;
    input["portrait_revision"] = rev.clone();
    let preview = d.ok(PREVIEW, input.clone()).await;
    let other_ws = other(&d, "Outside").await;
    let member = d.c.clone().with_actor(Actor::Person { device_id: "synthetic".into(), role: Role::Member });
    for denied in [&other_ws, &member] {
        assert!(denied.call(PREVIEW, input.clone()).await.is_err());
    }
    let mut wrong = input.clone();
    let other_agent =
        d.ok("agents.create", json!({"name":"Ink artist","instructions":"Review drawings."})).await;
    save(&d.c, &other_agent["id"], &json!(""), Some(&pixels)).await;
    wrong["item"] = other_agent["id"].clone();
    assert!(d.c.call(PREVIEW, wrong.clone()).await.is_err());
    wrong["kind"] = json!("skill");
    wrong["item"] = super::skill(&d).await["item"].clone();
    assert!(d.c.call(PREVIEW, wrong).await.is_err());
    let mut injected = input.clone();
    injected["rgba"] = json!(pixels);
    assert!(d.c.call(PREVIEW, injected).await.is_err());
    let mut private = input.clone();
    private["changes"] = json!("Call 1234567890");
    assert!(d.c.call(PREVIEW, private).await.is_err());
    let changed = save(&d.c, &id, &rev, Some(&"443322ff".repeat(96 * 96))).await;
    let stale = json!({"draft":input,"fingerprint":preview["fingerprint"]});
    assert_eq!(d.c.call("market.submit", stale).await.unwrap_err().code, Code::Conflict);
    input["portrait_revision"] = changed.clone();
    let next = d.ok(PREVIEW, input.clone()).await;
    assert_ne!(next["fingerprint"], preview["fingerprint"]);
    assert!(
        d.c.call("market.submit", json!({"draft":input,"fingerprint":preview["fingerprint"]})).await.is_err()
    );
    save(&d.c, &id, &changed, None).await;
    assert!(d.c.call(PREVIEW, input.clone()).await.is_err());
    assert_eq!(d.ok("market.submissions", json!({})).await["items"], json!([]));
    input.as_object_mut().unwrap().remove("portrait_revision");
    let pending = submit(&d.c, &input).await;
    assert_eq!(pending["fingerprint"], no_picture["fingerprint"]);
    d.ok("market.review", json!({"revision":revision(&pending),"decision":"approve"})).await;
    let mut req = json!({"kind":"agent","source":pending["source"],"id":pending["package_id"]});
    req["content"] = ok(&other_ws, "market.get", req.clone()).await["content"].clone();
    let added = ok(&other_ws, "market.install", req).await;
    let a = ok(&other_ws, "agents.get", json!({"id":added["items"][0]["id"]})).await;
    assert!(a["portrait"].is_null());
    d.k.shutdown().await;
}

#[tokio::test]
async fn malformed_or_undeclared_picture_files_cannot_install() {
    let d = Desk::new().await;
    let mut input = draft(&d).await;
    let plain = d.ok(PREVIEW, input.clone()).await;
    let pixels = "0088ffff".repeat(96 * 96);
    let rev = save(&d.c, &input["item"], &json!(""), Some(&pixels)).await;
    input["portrait_revision"] = rev;
    let preview = d.ok(PREVIEW, input).await;
    let mut p = package::parse(serde_json::from_value(preview["files"].clone()).unwrap()).unwrap();
    content::check(&p).unwrap();
    p.files.remove(FILE);
    assert!(content::check(&p).is_err());
    for bad in [
        "file:local".into(),
        "https://example.invalid/image".into(),
        "<svg/>".into(),
        "00000000".repeat(96 * 96),
        "abcdefgg".repeat(96 * 96),
        pixels.to_uppercase(),
        format!("{pixels}00"),
    ] {
        p.files.insert(FILE.into(), bad);
        assert!(content::check(&p).is_err());
    }
    p.files.insert(FILE.into(), pixels);
    p.files.insert("template.json".into(), plain["files"]["template.json"].as_str().unwrap().into());
    assert!(content::check(&p).is_err());
    let recipient = other(&d, "Receiving studio").await;
    let imported = ok(&recipient, "market.import", json!({"text":package::to_file(&p.files)})).await;
    let req = json!({
        "kind":"agent","source":imported["source"],"id":imported["id"],
        "content":package::hash_files(&p.files)
    });
    assert!(recipient.call("market.install", req).await.is_err());
    assert_eq!(ok(&recipient, "market.installed", json!({})).await["items"], json!([]));
    d.k.shutdown().await;
}

#[tokio::test]
async fn failure_to_save_the_picture_rolls_back_the_new_agent() {
    let d = Desk::new().await;
    let mut input = draft(&d).await;
    let rev = save(&d.c, &input["item"], &json!(""), Some(&"33cceeff".repeat(96 * 96))).await;
    input["portrait_revision"] = rev;
    let pending = submit(&d.c, &input).await;
    let buyer = other(&d, "Sketchbook").await;
    ok(&buyer, "market.review", json!({"revision":revision(&pending),"decision":"approve"})).await;
    let mut req = json!({"kind":"agent","source":pending["source"],"id":pending["package_id"]});
    req["content"] = ok(&buyer, "market.get", req.clone()).await["content"].clone();
    let before = ok(&buyer, "agents.list", json!({"include_archived":true})).await;
    buyer
        .write(|tx| {
            tx.execute_batch(
                "CREATE TRIGGER fail_picture BEFORE INSERT ON agent_portraits
             BEGIN SELECT RAISE(ABORT, 'synthetic failure'); END",
            )?;
            Ok(())
        })
        .unwrap();
    let err = buyer.call("market.install", req).await.unwrap_err();
    assert!(err.message.contains("Nothing was left behind."));
    assert_eq!(ok(&buyer, "agents.list", json!({"include_archived":true})).await, before);
    assert_eq!(ok(&buyer, "market.installed", json!({})).await["items"], json!([]));
    d.k.shutdown().await;
}
