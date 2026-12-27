mod support;

use chausar_content::assets::AssetMachine;
use chausar_content::generation::GenerationMachine;
use chausar_content::projects::ProjectMachine;
use chausar_content::renders::RenderMachine;
use chausar_kernel::machine::describe;
use chausar_kernel::testkit::{self, agent, owner};
use chausar_kernel::{Code, Ctx};
use serde_json::json;
use support::*;

#[test]
fn machines_are_sound() {
    for (name, problems) in [
        ("asset", describe::<AssetMachine>().audit()),
        ("project", describe::<ProjectMachine>().audit()),
        ("render", describe::<RenderMachine>().audit()),
        ("generation", describe::<GenerationMachine>().audit()),
    ] {
        assert!(problems.is_empty(), "{name}: {problems:?}");
    }
}

async fn brand(c: &Ctx, logo: &str) -> String {
    let b = call(
        c,
        "content.brand_save",
        json!({"kit": {
            "name": "Kesar Coffee House",
            "tagline": "Slow coffee, fast mornings",
            "handle": "@kesar.coffee",
            "logos": [{"name": "primary", "asset_id": logo}],
            "colours": [
                {"name": "Saffron", "hex": "#E8891C", "role": "primary"},
                {"name": "Espresso", "hex": "#2B1A12", "role": "text"},
                {"name": "Cream", "hex": "#FFF6E8", "role": "background"}
            ],
            "voice": "Warm, short sentences, no slang.",
            "dos": ["Show the cup"],
            "donts": ["Never say cheap"]
        }}),
    )
    .await;
    b["id"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn import_dedupe_analyse_rights_and_history() {
    let k = kernel().await;
    let c = owner(&k);
    let bytes = photo(800, 600, 1);
    let a = import(&c, "Shop front.jpg", &bytes, json!({"tags": ["shop"]})).await;
    assert_eq!(a["duplicate"], false);
    let id = a["asset"]["id"].as_str().unwrap().to_string();
    let again = import(&c, "copy.jpg", &bytes, json!({})).await;
    assert_eq!(
        (again["duplicate"].as_bool(), again["asset"]["id"].as_str()),
        (Some(true), Some(id.as_str()))
    );

    // The analyser fills size and a thumbnail in the background.
    let mut got = json!(null);
    for _ in 0..50 {
        got = call(&c, "content.asset_get", json!({"id": id})).await;
        if got["asset"]["meta"]["analysed"] == true {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert_eq!((got["asset"]["width"].as_i64(), got["asset"]["height"].as_i64()), (Some(800), Some(600)));
    assert!(got["asset"]["meta"]["thumb"].is_string(), "{got}");
    let thumb = call(&c, "content.thumbnail", json!({"id": got["asset"]["id"]})).await;
    let webp = b64d(thumb["base64"].as_str().unwrap());
    let t = image::load_from_memory(&webp).unwrap();
    assert!(t.width() <= 320 && t.height() <= 320 && t.width() > 0);

    // A person without written consent cannot appear in ads.
    let p = import(
        &c,
        "Barista.jpg",
        &photo(600, 600, 7),
        json!({"rights": {"licence": "owned", "people": [{"name": "Invented Person", "consent": "verbal"}]}}),
    )
    .await;
    let pid = p["asset"]["id"].as_str().unwrap();
    let r = call(&c, "content.rights_check", json!({"asset_ids": [pid], "use": "ads"})).await;
    assert!(r.as_array().unwrap().iter().any(|p| p["blocking"] == true), "{r}");

    // Every save is a version; restoring makes a new one.
    let logo = import(&c, "logo.png", &photo(200, 200, 3), json!({})).await["asset"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let bid = brand(&c, &logo).await;
    let d = call(&c, "content.design_from_template", json!({"template": "photo_headline", "preset": "instagram_portrait", "slots": {"photo": id, "headline": "Fresh at seven", "cta": "Order ahead"}, "brand_id": bid})).await;
    let did = d["id"].as_str().unwrap().to_string();
    call(
        &c,
        "content.project_patch",
        json!({"id": did, "patches": [{"op": "set", "path": "/slots/headline", "value": "Fresh at six"}]}),
    )
    .await;
    let stale = c
        .call("content.project_save", json!({"id": did, "version": 1, "body": d["body"]}))
        .await
        .unwrap_err();
    assert_eq!(stale.code, Code::Conflict);
    let vs = call(&c, "content.project_versions", json!({"id": did})).await;
    assert_eq!(vs.as_array().unwrap().len(), 2);
    call(&c, "content.project_restore", json!({"id": did, "version": 1})).await;
    let now = call(&c, "content.project_get", json!({"id": did})).await;
    assert_eq!(
        (now["version"].as_i64(), now["body"]["slots"]["headline"].as_str()),
        (Some(3), Some("Fresh at seven"))
    );
    let used = call(&c, "content.asset_get", json!({"id": id})).await;
    assert!(used["used_in"].as_array().unwrap().iter().any(|u| u["project_id"] == did.as_str()));
}

#[tokio::test]
async fn designs_render_in_every_format_and_preset_with_the_brand() {
    let k = kernel().await;
    let c = owner(&k);
    let pic = import(&c, "Cup.jpg", &photo(1200, 900, 2), json!({})).await["asset"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let logo = import(&c, "logo.png", &photo(300, 300, 9), json!({})).await["asset"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let bid = brand(&c, &logo).await;
    let d = call(&c, "content.design_from_template", json!({"template": "split_offer", "preset": "instagram_portrait", "slots": {"photo": pic, "headline": "दो कप, एक दाम", "subline": "Two cups, one price, every Friday", "cta": "Visit today"}, "brand_id": bid})).await;
    let did = d["id"].as_str().unwrap();
    for (format, preset, w, h) in [
        ("png", "instagram_portrait", 1080, 1350),
        ("jpeg", "instagram_story", 1080, 1920),
        ("webp", "linkedin_square", 1200, 1200),
        ("jpeg", "youtube_thumbnail", 1280, 720),
    ] {
        let r =
            call(&c, "content.render", json!({"project_id": did, "format": format, "preset": preset})).await;
        assert_eq!(r["state"], "done", "{r}");
        let a = call(&c, "content.asset_get", json!({"id": r["asset_id"]})).await;
        assert_eq!(
            (a["asset"]["width"].as_i64(), a["asset"]["height"].as_i64()),
            (Some(w), Some(h)),
            "{preset}"
        );
        assert_eq!(a["asset"]["provenance"]["origin"], "rendered");
    }
    let pdf =
        call(&c, "content.render", json!({"project_id": did, "format": "pdf", "preset": "print_a5"})).await;
    let a = call(&c, "content.asset_get", json!({"id": pdf["asset_id"]})).await;
    assert_eq!(a["asset"]["mime"], "application/pdf");

    // Variations keep everything but the slots that change.
    let v = call(
        &c,
        "content.variations",
        json!({"project_id": did, "variants": [{"headline": "Fresh at seven"}, {"cta": "Order ahead"}]}),
    )
    .await;
    assert_eq!(v.as_array().unwrap().len(), 2);
    assert_eq!(v[0]["body"]["slots"]["cta"], "Visit today");

    // A non-destructive photo edit with crop, adjustment and text.
    let e = call(&c, "content.image_edit", json!({"asset_id": pic, "export": "png", "ops": [
        {"op": "crop", "rect": {"x": 0.1, "y": 0.1, "w": 0.8, "h": 0.8}},
        {"op": "adjust", "brightness": 10, "contrast": 10, "saturation": 20},
        {"op": "text", "text": "Open late", "rect": {"x": 0.05, "y": 0.8, "w": 0.9, "h": 0.15}, "style": {"size": 60, "colour": "#FFFFFF"}}
    ]})).await;
    assert_eq!(e["asset"]["width"], 960);
}

#[tokio::test]
async fn approval_belongs_to_the_owner() {
    let k = kernel().await;
    let c = owner(&k);
    let pic = import(&c, "Cup.jpg", &photo(400, 300, 2), json!({})).await["asset"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let d = call(&c, "content.design_from_template", json!({"template": "photo_headline", "preset": "instagram_square", "slots": {"photo": pic, "headline": "Hello"}})).await;
    let did = d["id"].as_str().unwrap();
    let a = agent(&k, "agt_designer");
    a.call("content.review", json!({"id": did, "action": "submit"})).await.unwrap();
    let no = a.call("content.review", json!({"id": did, "action": "approve"})).await.unwrap_err();
    assert!(matches!(no.code, Code::Denied | Code::ApprovalRequired), "{no:?}");
    let ok = call(&c, "content.review", json!({"id": did, "action": "approve"})).await;
    assert_eq!(ok["state"], "approved");
    // Editing approved work reopens it for review.
    call(
        &c,
        "content.project_patch",
        json!({"id": did, "patches": [{"op": "set", "path": "/slots/headline", "value": "Hi"}]}),
    )
    .await;
    assert_eq!(call(&c, "content.project_get", json!({"id": did})).await["state"], "draft");
    let _ = testkit::first_workspace(&k);
}

#[tokio::test]
async fn preview_does_not_save_or_flatten_optional_layers() {
    let k = kernel().await;
    let c = owner(&k);
    let query =
        json!({"body":{"template":"announcement","preset":"instagram_portrait","slots":{"headline":"Open"}}});
    let first = call(&c, "content.design_preview", query.clone()).await;
    assert_eq!((first["width"].as_u64(), first["height"].as_u64()), (Some(640), Some(800)));
    assert_eq!(call(&c, "content.projects", json!({})).await, json!([]));
    let p = call(&c, "content.design_from_template", query["body"].clone()).await;
    let mut input = json!({"body":p["body"]});
    assert_eq!(first, call(&c, "content.design_preview", input.clone()).await);
    input["body"]["slots"]["subline"] = json!("Friday");
    assert_ne!(first["png_base64"], call(&c, "content.design_preview", input).await["png_base64"]);
    assert!(
        c.call("content.design_preview", json!({"body":{"steps":[{"op":"resize","width":100000}]}}))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn illustrated_starts_reflow_like_the_preview_and_never_discard_custom_layers() {
    let k = kernel().await;
    let c = owner(&k);
    for name in ["horizon", "orbit", "bloom"] {
        let input = json!({"template":name,"preset":"instagram_portrait","slots":{"headline":"Spring market","subline":"Bring a bag"}});
        let p = call(&c, "content.design_from_template", input.clone()).await;
        assert!(p["body"]["steps"].as_array().unwrap().len() > 5);
        let sizes = ["instagram_square", "instagram_story", "linkedin_landscape"];
        let copies =
            call(&c, "content.variations", json!({"project_id": p["id"], "variants":[{}], "presets":sizes}))
                .await;
        for (n, size) in sizes.iter().enumerate() {
            let mut direct = input.clone();
            direct["preset"] = json!(size);
            let preview = call(&c, "content.design_preview", json!({"body":direct,"max_edge":128})).await;
            assert!(preview["width"].as_u64().unwrap().max(preview["height"].as_u64().unwrap()) == 128);
            assert_eq!(copies[n]["parent_id"], p["id"]);
            let saved = call(&c, "content.project_get", json!({"id":copies[n]["id"]})).await;
            assert_eq!(saved["body"]["preset"], *size);
            assert_eq!(
                preview,
                call(&c, "content.design_preview", json!({"body":saved["body"],"max_edge":128})).await,
                "{name} {size}"
            );
        }
        let mut edit = p["body"].clone();
        edit["steps"][0]["angle"] = json!(23);
        call(&c, "content.project_save", json!({"id":p["id"],"body":edit,"version":1})).await;
        let changed = call(
            &c,
            "content.variations",
            json!({"project_id":p["id"],"variants":[{}],"presets":["linkedin_landscape"]}),
        )
        .await;
        assert_eq!(changed[0]["body"]["steps"][0]["angle"], 23.0);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn design_set_is_atomic_and_a_failed_size_can_be_retried_without_recreating_the_projects() {
    use chausar_content::{ContentModule, store};
    let k = testkit::open(testkit::temp_home(), chausar_kernel::Clock::System, vec![Box::new(ContentModule)]);
    let c = owner(&k);
    let bytes = photo(180, 130, 14);
    let image = import(&c, "coast.jpg", &bytes, json!({})).await;
    let mut req =
        json!({"template":"split_offer","slots":{"headline":"Spring","photo":image["asset"]["id"]}});
    for sizes in [
        json!([]),
        json!(["instagram_portrait", "instagram_portrait"]),
        json!(["instagram_square", "youtube"]),
        json!(["instagram_square", "missing"]),
    ] {
        req["presets"] = sizes;
        assert!(c.call("content.design_set", req.clone()).await.is_err());
        assert_eq!(call(&c, "content.projects", json!({})).await, json!([]));
    }
    req["presets"] = json!(["instagram_square", "linkedin_landscape"]);
    let jobs = call(&c, "content.design_set", req).await;
    assert_eq!(jobs.as_array().unwrap().len(), 2);
    for r in jobs.as_array().unwrap() {
        assert_eq!(r["state"], "queued");
        assert_eq!(r["project_version"], 1);
    }
    let child = call(&c, "content.project_get", json!({"id":jobs[1]["project_id"]})).await;
    assert_eq!(child["parent_id"], jobs[0]["project_id"]);

    // Make just the test source temporarily unavailable before the worker wakes up.
    let file = store::blob_path(&k, &store::sha256(&bytes)).unwrap();
    let hold = file.with_extension("held");
    std::fs::rename(&file, &hold).unwrap();
    k.start().await.unwrap();
    for r in jobs.as_array().unwrap() {
        assert_eq!(wait_render(&c, r["id"].as_str().unwrap(), 30).await["state"], "failed");
    }
    std::fs::rename(hold, file).unwrap();
    let id = jobs[1]["id"].as_str().unwrap();
    call(&c, "content.render_retry", json!({"id":id})).await;
    let done = wait_render(&c, id, 60).await;
    assert_eq!(done["state"], "done", "{done}");
    assert!(done["info"]["width"].as_u64() > done["info"]["height"].as_u64());
    assert!(c.call("content.render_retry", json!({"id":id})).await.is_err());
    assert_eq!(call(&c, "content.projects", json!({})).await.as_array().unwrap().len(), 2);
    assert_eq!(call(&c, "content.render_get", json!({"id":jobs[0]["id"]})).await["state"], "failed");
}
