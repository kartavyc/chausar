mod support;

use chausar_content::ContentModule;
use chausar_kernel::testkit::{self, owner};
use chausar_kernel::{Code, Ctx, Module, Op, Result, Setup};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use support::*;

/// Stands in for the agents module: answers `agents.ask` with a fixed plan, including things code
/// must reject (an unknown template, a channel outside the brief, a shot index out of range).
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
        s.ops.add(Op::read("agents.ask", "Ask an agent"), |_c: Ctx, i: Ask| async move {
            assert!(i.prompt.contains("data from the owner"));
            Result::Ok(json!({"run_id": "run_x", "text": "", "data": {
                "concept": "Your morning, slowed down",
                "key_messages": ["Fresh every morning", "Two cups, one price on Fridays"],
                "hooks": ["Smell that?"],
                "storyboard": [
                    {"description": "Beans pour", "text": "Fresh at seven", "asset_index": 0, "seconds": 2},
                    {"description": "Cup on the counter", "text": "Two cups, one price", "asset_index": 1},
                    {"description": "Shop front", "text": "Kesar Coffee House", "asset_index": 2}
                ],
                "pieces": [
                    {"title": "Launch post", "kind": "image", "channel": "instagram", "template": "photo_headline", "headline": "Fresh at seven", "subline": "Every morning on Park Street", "cta": "Order ahead", "asset_index": 0, "day": 0},
                    {"title": "Friday offer", "kind": "image", "channel": "instagram", "template": "split_offer", "headline": "Two cups, one price", "cta": "Fridays only", "asset_index": 1, "day": 4},
                    {"title": "Thumbnail", "kind": "image", "channel": "youtube", "template": "thumbnail_bold", "headline": "Our first roast", "asset_index": 2, "day": 2},
                    {"title": "Morning reel", "kind": "video", "channel": "youtube", "shots": [0, 1, 2, 9], "day": 1},
                    {"title": "Flyer", "kind": "image", "channel": "print", "template": "nope"}
                ]
            }}))
        });
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn brief_to_plan_to_pieces_to_an_approved_pack() {
    let k = testkit::kernel(vec![Box::new(ContentModule), Box::new(FakeAgents)]).await;
    let c = owner(&k);
    let mut pics = Vec::new();
    for i in 0..3u8 {
        pics.push(import(&c, &format!("p{i}.jpg"), &photo(1400, 1000, i.wrapping_mul(60)), json!({})).await["asset"]["id"].as_str().unwrap().to_string());
    }
    let camp = call(&c, "content.project_save", json!({"kind": "campaign", "title": "Kesar launch", "body": {"brief": {
        "goal": "Fill the first two weeks", "audience": "Office workers nearby", "channels": ["instagram", "youtube"], "start": "2027-01-04", "asset_ids": pics
    }}}))
    .await;
    let id = camp["id"].as_str().unwrap().to_string();
    let planned = call(&c, "content.campaign_plan", json!({"id": id})).await;
    let pieces = planned["project"]["body"]["pieces"].as_array().unwrap().clone();
    assert_eq!(pieces.len(), 4, "the print flyer is outside the brief");
    assert_eq!(planned["notes"].as_array().unwrap().len(), 1);
    assert_eq!(pieces[1]["publish_on"], "2027-01-08");

    let ff = ffmpeg_ready(&k);
    let only: Vec<&str> = if ff { vec!["p1", "p2", "p3", "p4"] } else { vec!["p1", "p2", "p3"] };
    let made = call(&c, "content.campaign_produce", json!({"project_id": id, "piece_ids": only})).await;
    // Launch post and offer in two Instagram sizes, thumbnail in one, the reel when FFmpeg is here:
    // every one a job, so the call returns at once.
    assert!(made["assets"].as_array().unwrap().is_empty(), "{made}");
    assert_eq!(made["renders"].as_array().unwrap().len(), if ff { 6 } else { 5 }, "{made}");
    for r in made["renders"].as_array().unwrap() {
        let r = wait_render(&c, r["id"].as_str().unwrap(), 180).await;
        assert_eq!(r["state"], "done", "{r}");
    }
    let cal = call(&c, "content.campaign_calendar", json!({"id": id})).await;
    assert_eq!(cal[0]["date"], "2027-01-04");

    // Nothing is approved yet: no pack.
    let e = c.call("content.campaign_pack", json!({"id": id})).await.unwrap_err();
    assert_eq!(e.code, Code::NotAllowedNow);
    let body = call(&c, "content.project_get", json!({"id": id})).await["body"].clone();
    let launch: Vec<String> = body["pieces"][0]["projects"]
        .as_object()
        .unwrap()
        .values()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    let portrait = &cal[0]["proofs"]["instagram_portrait"];
    let story = &cal[0]["proofs"]["instagram_story"];
    let pid = &portrait["project_id"];
    let shown = &portrait["render"]["id"];
    assert_eq!(portrait["render"]["state"], "done");
    assert_eq!(portrait["render"]["preset"], "instagram_portrait");
    assert_eq!(portrait["render"]["project_version"], portrait["version"]);
    if ff {
        assert_eq!(cal[1]["proofs"]["youtube_shorts"]["render"]["state"], "done", "{}", cal[1]);
    }
    for (version, state, render) in
        [(0, "draft", shown), (1, "in_review", shown), (1, "draft", &story["render"]["id"])]
    {
        let err = c.call("content.review",json!({"id":pid,"action":"approve","expected_version":version,"expected_state":state,"expected_render_id":render})).await.unwrap_err();
        assert_eq!(err.code, Code::Conflict);
    }
    // An export made for another channel, or a different type, is not this proof.
    for (format, preset) in [("png", "instagram_portrait"), ("jpeg", "instagram_square")] {
        call(&c, "content.render", json!({"project_id":pid,"format":format,"preset":preset})).await;
    }
    let newer = call(&c, "content.campaign_calendar", json!({"id":id})).await;
    assert_eq!(&newer[0]["proofs"]["instagram_portrait"]["render"]["id"], shown);
    for p in &launch {
        let proof = if pid == p { portrait } else { story };
        call(&c, "content.review", json!({"id": p, "action": "approve","expected_version":proof["version"],"expected_state":"draft","expected_render_id":proof["render"]["id"]})).await;
    }
    let version = &made["project"]["version"];
    for input in [
        json!({"id":id,"expected_version":0}),
        json!({"id":id,"expected_version":version,"expected_render_ids":[shown]}),
    ] {
        assert_eq!(c.call("content.campaign_pack", input).await.unwrap_err().code, Code::Conflict);
    }
    let checked = call(
        &c,
        "content.campaign_pack",
        json!({"id": id,"expected_version":version,"expected_render_ids":[shown,story["render"]["id"]]}),
    )
    .await;
    assert_eq!(checked["included"].as_array().unwrap().len(), 2);
    let pack = call(&c, "content.campaign_pack", json!({"id": id})).await;
    assert_eq!(pack["included"].as_array().unwrap().len(), 2, "{pack}");
    assert!(!pack["skipped"].as_array().unwrap().is_empty());
    let a = call(&c, "content.asset_get", json!({"id": pack["asset"]["id"]})).await;
    let bytes =
        std::fs::read(chausar_content::store::blob_path(&k, a["asset"]["sha256"].as_str().unwrap()).unwrap())
            .unwrap();
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let names: Vec<String> =
        (0..z.len()).map(|i| z.by_index(i).unwrap().name().unwrap().to_string()).collect();
    assert!(
        names.contains(&"calendar.csv".to_string()) && names.contains(&"README.txt".to_string()),
        "{names:?}"
    );
    assert!(names.iter().any(|n| n.starts_with("instagram/launch-post-")), "{names:?}");
    let pic = call(&c, "content.asset_get", json!({"id":portrait["render"]["asset_id"]})).await;
    let expected = std::fs::read(
        chausar_content::store::blob_path(&k, pic["asset"]["sha256"].as_str().unwrap()).unwrap(),
    )
    .unwrap();
    let name = names.iter().find(|n| n.contains("instagram_portrait")).unwrap();
    let mut actual = Vec::new();
    std::io::Read::read_to_end(&mut z.by_name(name).unwrap(), &mut actual).unwrap();
    assert_eq!(actual.len(), expected.len());
    assert!(actual == expected);
    let old = call(&c, "content.project_get", json!({"id":pid})).await;
    call(
        &c,
        "content.project_save",
        json!({"id":pid,"body":old["body"],"version":old["version"],"title":"Changed post"}),
    )
    .await;
    let newer = call(&c, "content.campaign_calendar", json!({"id":id})).await;
    assert_eq!(newer[0]["proofs"]["instagram_portrait"]["state"], "draft");
    assert!(newer[0]["proofs"]["instagram_portrait"]["render"].is_null());
    assert_eq!(c.call("content.review",json!({"id":pid,"action":"approve","expected_version":1,"expected_state":"draft","expected_render_id":shown})).await.unwrap_err().code,Code::Conflict);
}

/// An equirectangular test panorama: twice as wide as tall, with a horizon line.
fn panorama() -> Vec<u8> {
    let mut img = image::RgbImage::new(2048, 1024);
    for (x, y, p) in img.enumerate_pixels_mut() {
        *p = if y < 512 { image::Rgb([150, 190, 230]) } else { image::Rgb([180, 150, 110]) };
        if x % 256 < 6 {
            *p = image::Rgb([40, 40, 40]);
        }
    }
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
    out.into_inner()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_walkthrough_becomes_a_video_and_a_self_contained_page_with_disclosure() {
    let k = kernel().await;
    let c = owner(&k);
    let web = json!({"rights": {"licence": "owned", "uses": ["web", "social"]}});
    let living = import(&c, "Living.jpg", &photo(1600, 1067, 10), web.clone()).await["asset"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let kitchen = import(&c, "Kitchen.jpg", &photo(1600, 1067, 90), web.clone()).await["asset"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let staged = import(&c, "Bedroom staged.jpg", &photo(1600, 1067, 170), json!({"rights": {"licence": "owned", "uses": ["web", "social"]}, "provenance": {"virtually_staged": true}})).await["asset"]["id"].as_str().unwrap().to_string();
    let pano =
        import(&c, "Living 360.jpg", &panorama(), web).await["asset"]["id"].as_str().unwrap().to_string();
    let w = call(&c, "content.project_save", json!({"kind": "walkthrough", "title": "Flat 4B", "body": {
        "property": "Two-bedroom flat, Koregaon Park", "area": "Koregaon Park, Pune", "price": "₹1.2 crore",
        "details": ["2 bedrooms", "Balcony"],
        "rooms": [
            {"id": "living", "name": "Living room", "photos": [living], "panorama": pano, "hotspots": [{"to": "kitchen", "yaw": 90, "pitch": 0, "label": "Kitchen"}]},
            {"id": "kitchen", "name": "Kitchen", "photos": [kitchen]},
            {"id": "bed", "name": "Bedroom", "photos": [staged]}
        ],
        "seconds_per_photo": 2
    }}))
    .await;
    let id = w["id"].as_str().unwrap().to_string();
    let e = c.call("content.walkthrough_export", json!({"id": id})).await.unwrap_err();
    assert_eq!(e.code, Code::NotAllowedNow, "needs approval first");
    call(&c, "content.review", json!({"id": id, "action": "approve"})).await;
    let page = call(&c, "content.walkthrough_export", json!({"id": id})).await;
    let a = call(&c, "content.asset_get", json!({"id": page["asset"]["id"]})).await;
    let html = String::from_utf8(
        std::fs::read(chausar_content::store::blob_path(&k, a["asset"]["sha256"].as_str().unwrap()).unwrap())
            .unwrap(),
    )
    .unwrap();
    assert!(html.contains("virtually staged"), "disclosure on the page");
    assert!(!html.contains("http://") && !html.contains("https://"), "self-contained");
    assert!(html.contains("default-src 'none'"));

    if ffmpeg_ready(&k) {
        let r = call(&c, "content.render", json!({"project_id": id, "format": "mp4"})).await;
        let r = wait_render(&c, r["id"].as_str().unwrap(), 180).await;
        assert_eq!(r["state"], "done", "{r}");
        assert!(r["info"]["disclosure"].as_str().unwrap_or("").to_lowercase().contains("staged"), "{r}");
    }
}

/// Pieces are made by jobs that are written down with the pieces: an engine that stops before
/// making them makes them after it starts again, and each only once.
#[tokio::test(flavor = "multi_thread")]
async fn pieces_left_unmade_by_a_stop_are_made_after_the_start() {
    let home = testkit::temp_home();
    let root = home.root().to_path_buf();
    // Opened but not started: no job runs before the power goes out.
    let k = testkit::open(home, chausar_kernel::Clock::System, vec![Box::new(ContentModule)]);
    let c = owner(&k);
    let pic = import(&c, "p.jpg", &photo(1400, 1000, 7), json!({})).await["asset"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let camp = call(&c, "content.project_save", json!({"kind": "campaign", "title": "Kesar launch", "body": {
        "brief": {"goal": "Fill the week", "audience": "Office workers", "channels": ["instagram"], "asset_ids": [pic]},
        "pieces": [{"id": "p1", "title": "Launch post", "kind": "image", "template": "photo_headline",
            "slots": {"headline": "Fresh at seven", "photo": pic}, "formats": ["instagram_portrait", "instagram_story"]}]
    }}))
    .await;
    // The power goes out right after the pieces are asked for: nothing has been drawn.
    let made = call(&c, "content.campaign_produce", json!({"project_id": camp["id"]})).await;
    let cut = testkit::power_cut(&k);
    let ids: Vec<String> =
        made["renders"].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap().to_string()).collect();
    assert_eq!(ids.len(), 2, "{made}");
    let home = cut.home(&k).await;
    assert_ne!(home.root(), root.as_path());
    let k = testkit::open(home, chausar_kernel::Clock::System, vec![Box::new(ContentModule)]);
    k.start().await.expect("starts");
    let c = owner(&k);
    for id in &ids {
        let r = wait_render(&c, id, 120).await;
        assert_eq!(r["state"], "done", "{r}");
    }
    // Each size has one file, not one per start.
    let assets = call(&c, "content.assets", json!({"limit": 100})).await;
    let rendered = assets["assets"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|a| a["provenance"]["origin"] == "rendered")
        .count();
    assert_eq!(rendered, 2, "{assets}");
}
