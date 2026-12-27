//! A finished piece from Content becomes a post by its id: the approved picture goes to Files and the
//! post is tied to its hash, so a piece that is not approved or not yet made posts nothing, and what
//! is sent is the approved picture's bytes.
mod common;

use chausar_kernel::{Ctx, Module, Op, Result, Setup};
use common::*;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

struct FakeAgents;
#[derive(Deserialize, JsonSchema)]
#[allow(dead_code)]
struct Ask {
    prompt: String,
    title: Option<String>,
    output_schema: Option<Value>,
}
#[async_trait::async_trait]
impl Module for FakeAgents {
    fn name(&self) -> &'static str {
        "fake_agents"
    }
    fn register(&self, s: &mut Setup) {
        s.ops.add(Op::read("agents.ask", "Ask an agent"), |_c: Ctx, _i: Ask| async move {
            Result::Ok(json!({"run_id": "run_x", "text": "", "data": {
                "concept": "Fresh", "key_messages": ["Fresh"], "hooks": [],
                "storyboard": [{"description": "Shop", "asset_index": 0}],
                "pieces": [{"title": "Launch post", "kind": "image", "channel": "instagram",
                    "template": "photo_headline", "headline": "Fresh at seven", "asset_index": 0, "day": 0}]
            }}))
        });
    }
}

fn jpeg() -> Vec<u8> {
    let img = image::RgbImage::from_fn(900, 700, |x, y| image::Rgb([(x % 255) as u8, (y % 255) as u8, 120]));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
    out.into_inner()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_piece_goes_by_its_id_with_its_approved_bytes_and_nothing_else_goes() {
    use base64::Engine as _;
    let w = world_with(
        chausar_kernel::Autonomy::Prepare,
        vec![Box::new(chausar_content::ContentModule), Box::new(FakeAgents)],
    )
    .await;
    let c = &w.owner;
    let asset = c
        .call(
            "content.asset_import",
            json!({"base64": base64::engine::general_purpose::STANDARD.encode(jpeg()),
            "name": "shop.jpg", "rights": {"licence": "owned", "owner": "Test Studio"}}),
        )
        .await
        .unwrap();
    let camp = c
        .call("content.project_save", json!({"kind": "campaign", "title": "Launch", "body": {"brief": {
            "goal": "Fill the week", "audience": "Neighbours", "channels": ["instagram"], "start": "2027-01-04",
            "asset_ids": [asset["asset"]["id"]], "must_say": ["RERA P52100012345"]}}}))
        .await
        .unwrap();
    let id = camp["id"].as_str().unwrap().to_string();
    let planned = c.call("content.campaign_plan", json!({"id": id})).await.unwrap();
    let piece = planned["project"]["body"]["pieces"][0]["id"].as_str().unwrap().to_string();
    let made = c.call("content.campaign_produce", json!({"project_id": id})).await.unwrap();
    for r in made["renders"].as_array().unwrap() {
        for _ in 0..900 {
            let g = c.call("content.render_get", json!({"id": r["id"]})).await.unwrap();
            if g["state"] == "done" {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        }
    }
    let ask = |format: Option<&str>| {
        json!({"channel": "facebook_page", "connection_id": w.page, "campaign_id": id, "piece_id": piece,
            "format": format, "text": "", "alt_text": "The shop front at seven", "due_at": w.k.now() + 3_600_000})
    };
    // Not approved: nothing is handed over and no post is made.
    let e = c.call("social.schedule", ask(Some("instagram_portrait"))).await.unwrap_err();
    assert!(e.message.contains("not approved"), "{e:?}");
    let body = c.call("content.project_get", json!({"id": id})).await.unwrap()["body"].clone();
    let projects = body["pieces"][0]["projects"].as_object().unwrap().clone();
    for p in projects.values() {
        c.call("content.review", json!({"id": p, "action": "approve"})).await.unwrap();
    }
    let post = c.call("social.schedule", ask(Some("instagram_portrait"))).await.unwrap();
    // The picture is in Files, with the hash Content approved; the lines came with it.
    let file = post["file"].clone();
    assert!(file["path"].as_str().unwrap().starts_with("Posts/instagram/launch-post-"), "{post}");
    assert!(post["lines"].as_array().unwrap().iter().any(|l| l == "RERA P52100012345"), "{post}");
    assert_eq!(post["piece_id"], json!(piece));
    // The line the client needs is not in the words, so it cannot go until the words say it.
    assert!(!post["problems"].as_array().unwrap().is_empty(), "{post}");
    let words = c
        .call("social.change", json!({"id": post["id"], "text": "Fresh at seven. RERA P52100012345"}))
        .await
        .unwrap();
    assert!(words["problems"].as_array().unwrap().is_empty(), "{words}");
    let out = c
        .call(
            "social.approve",
            json!({"post_ids": [post["id"]], "seen": {words["id"].as_str().unwrap(): words["seen"]}}),
        )
        .await
        .unwrap();
    assert_eq!(out.as_array().unwrap().len(), 1);
    advance_until(&w.k, "posted", || w.meta.up().len() == 1).await;
    // What went is the bytes of the file in Files, which are the approved render's.
    let want = c.call("files.get", json!({"id": file["id"]})).await.unwrap()["sha256"].clone();
    assert_eq!(w.meta.up()[0]["sha256"], want);
    assert_eq!(file["sha256"], want);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reviewed_handoff_is_one_draft_for_the_selected_client_and_proof() {
    use base64::Engine as _;
    let w = world_with(
        chausar_kernel::Autonomy::Prepare,
        vec![Box::new(chausar_content::ContentModule), Box::new(FakeAgents)],
    )
    .await;
    let c = &w.owner;
    c.call("content.brand_save", json!({"kit":{"name":"Other studio","disclaimers":["Wrong client"]}}))
        .await
        .unwrap();
    let brand = c
        .call("content.brand_save", json!({"kit":{"name":"Lemon studio","disclaimers":["Lemon workshop"]}}))
        .await
        .unwrap();
    let photo = c
        .call(
            "content.asset_import",
            json!({"name":"launch.jpg","base64":base64::engine::general_purpose::STANDARD.encode(jpeg()),
        "rights":{"licence":"owned","owner":"Lemon"}}),
        )
        .await
        .unwrap();
    let mut boards = vec![];
    // Two clients can use the same headline, template and even identical artwork.
    for _ in 0..2 {
        let project=c.call("content.project_save",json!({
            "kind":"campaign","title":"Launch","brand_id":brand["id"],
            "body":{"brief":{"goal":"Book a seat","audience":"Visitors","channels":["instagram"],"asset_ids":[photo["asset"]["id"]],"must_say":["By appointment"]},
            "pieces":[{"id":"welcome","title":"First day","kind":"image","template":"photo_headline","post_text":"Come in.",
                "slots":{"headline":"Morning hours","photo":photo["asset"]["id"]},"formats":["instagram_portrait"],"channel":"instagram"}]}
        })).await.unwrap();
        let made = c.call("content.campaign_produce", json!({"project_id":project["id"]})).await.unwrap();
        let render = made["renders"][0]["id"].clone();
        for _ in 0..150 {
            let current = c.call("content.render_get", json!({"id":render})).await.unwrap();
            assert_ne!(current["state"], "failed", "{current}");
            if current["state"] == "done" {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        }
        let id = made["project"]["body"]["pieces"][0]["projects"]["instagram_portrait"].clone();
        c.call("content.review", json!({"id":id,"action":"approve","expected_render_id":render}))
            .await
            .unwrap();
        boards.push((project["id"].clone(), id, render));
    }
    let (id, project, render) = &boards[0];
    let source = |id: &Value| json!({"campaign_id":id,"piece_id":"welcome","format":"instagram_portrait"});
    let first = c.call("content.post_preview", source(id)).await.unwrap();
    assert_eq!(first["render_id"], *render);
    assert_eq!(first["brand_name"], "Lemon studio");
    assert_eq!(first["lines"], json!(["By appointment", "Lemon workshop"]));
    let draft = |id: &Value, p: &Value| {
        json!({
            "campaign_id":id,"piece_id":"welcome","format":"instagram_portrait","channel":"instagram","due_at":w.k.now()+3_600_000,
            "expected_piece":p["seen"],"alt_text":"Open shop"
        })
    };
    c.call("content.review", json!({"id":project,"action":"archive"})).await.unwrap();
    c.call("content.review", json!({"id":project,"action":"restore"})).await.unwrap();
    assert!(c.call("social.schedule", draft(id, &first)).await.is_err());
    c.call("content.review", json!({"id":project,"action":"approve"})).await.unwrap();
    let fresh = c.call("content.post_preview", source(id)).await.unwrap();
    assert_ne!(fresh["seen"], first["seen"]);
    assert!(c.call("social.schedule", draft(id, &first)).await.is_err());
    c.call("content.brand_save",json!({"id":brand["id"],"version":brand["version"],"kit":{"name":"Lemon studio","disclaimers":["Open weekdays"]}})).await.unwrap();
    assert!(c.call("social.schedule", draft(id, &fresh)).await.is_err());
    let next = c.call("content.post_preview", source(id)).await.unwrap();
    let mut campaign = c.call("content.project_get", json!({"id":id})).await.unwrap();
    campaign["body"]["pieces"][0]["post_text"] = json!("Check in early.");
    c.call("content.project_save", json!({"id":id,"version":campaign["version"],"body":campaign["body"]}))
        .await
        .unwrap();
    assert!(c.call("social.schedule", draft(id, &next)).await.is_err());
    let last = c.call("content.post_preview", source(id)).await.unwrap();
    let request = draft(id, &last);
    let (a, b) =
        tokio::join!(c.call("social.schedule", request.clone()), c.call("social.schedule", request.clone()));
    let post = match (a, b) {
        (Ok(p), Err(_)) | (Err(_), Ok(p)) => p,
        x => panic!("expected one draft, got {x:?}"),
    };
    assert_eq!(post["state"], "draft");
    assert_eq!(post["text"], "Check in early.");
    assert_eq!(post["lines"], json!(["By appointment", "Open weekdays"]));
    assert_eq!(post["file"]["sha256"], last["sha256"]);
    assert!(
        c.call("social.schedule", request.clone()).await.unwrap_err().message.contains("already in Posts")
    );
    let other = &boards[1].0;
    let preview = c.call("content.post_preview", source(other)).await.unwrap();
    let second = c.call("social.schedule", draft(other, &preview)).await.unwrap();
    assert_ne!(post["file"]["path"], second["file"]["path"]);
    // A later edit to the copy in Files is never overwritten on retry.
    c.call("social.cancel", json!({"id":post["id"]})).await.unwrap();
    let changed = c
        .call("files.write", json!({"path":post["file"]["path"],"text":"Keep the owner's change"}))
        .await
        .unwrap();
    assert!(c.call("social.schedule", request).await.is_err());
    let after = c.call("files.get", json!({"id":changed["id"]})).await.unwrap();
    assert_eq!(after["sha256"], changed["sha256"]);
    assert!(w.meta.up().is_empty());
}
