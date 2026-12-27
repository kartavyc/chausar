//! The end-to-end proof, made the way a customer would make it: Chausar's own brand, footage
//! recorded from Chausar running on a throwaway home, and a furnished flat rendered in three
//! dimensions by `examples/room.rs`. Out come three vertical reels, five ads in three layouts, a
//! thumbnail set, a captioned clip and a property walkthrough (video and page), all through the
//! same operations people and agents use.
//!
//! CHAUSAR_PROOF_INPUT=<folder with logo.png, rooms/, clips/, screens/> \
//! CHAUSAR_PROOF_DIR=<output folder> cargo test -p chausar-content --test proof -- --ignored
//!
//! `CHAUSAR_PROOF_ONLY=ads,walkthrough` (any of ads, thumbs, reels, walkthrough) makes only those
//! parts; the footage in `clips/` is then not needed unless reels are asked for.

mod support;

use chausar_kernel::Ctx;
use chausar_kernel::testkit::owner;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use support::*;

async fn add(c: &Ctx, path: &Path, extra: Value) -> String {
    let mut input =
        json!({"local_path": path.to_string_lossy(), "name": path.file_name().unwrap().to_string_lossy()});
    for (k, v) in extra.as_object().unwrap() {
        input[k] = v.clone();
    }
    let a = call(c, "content.asset_import", input).await;
    let id = a["asset"]["id"].as_str().unwrap().to_string();
    // Clips need their length before they go on a timeline.
    for _ in 0..600 {
        let a = call(c, "content.asset_get", json!({"id": id})).await;
        let video = a["asset"]["kind"] == "video";
        if (!video || a["asset"]["duration_ms"].is_i64()) && a["asset"]["meta"]["analysed"] == true {
            break;
        }
        assert!(a["asset"]["meta"]["analysis_error"].is_null(), "{a}");
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    id
}

async fn save(c: &Ctx, asset_id: &str, to: &Path, name: &str) -> PathBuf {
    let a = call(c, "content.asset_get", json!({"id": asset_id})).await;
    let src = chausar_content::store::blob_path(&c.k, a["asset"]["sha256"].as_str().unwrap()).unwrap();
    let dst = to.join(name);
    std::fs::copy(src, &dst).unwrap();
    dst
}

async fn render(c: &Ctx, project: &str, input: Value) -> Value {
    let mut i = json!({"project_id": project});
    for (k, v) in input.as_object().unwrap() {
        i[k] = v.clone();
    }
    let r = call(c, "content.render", i).await;
    if r["state"] == "done" {
        return r;
    }
    let r = wait_render(c, r["id"].as_str().unwrap(), 900).await;
    assert_eq!(r["state"], "done", "{r}");
    r
}

async fn voice(c: &Ctx, text: &str) -> Option<String> {
    chausar_content::tools::system_speech()?;
    let g = call(
        c,
        "content.generate",
        json!({"kind": "voice", "provider": "system_speech", "prompt": text, "name": "Narration"}),
    )
    .await;
    let gid = g["generation"]["id"].as_str().unwrap().to_string();
    for _ in 0..300 {
        let got = call(c, "content.generation_get", json!({"id": gid})).await;
        if got["state"] == "done" {
            return got["asset_ids"][0].as_str().map(str::to_string);
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    None
}

fn title(id: &str, text: &str, start: i64, ms: i64, y: f32) -> Value {
    json!({"edit": "add", "track_id": "titles", "kind": "text", "clip": {"id": id, "text": text, "start_ms": start, "duration_ms": ms,
        "rect": {"x": 0.07, "y": y, "w": 0.86, "h": 0.14},
        "style": {"size": 84, "weight": 800, "colour": "auto", "background": "brand.primary", "padding": 28, "radius": 24, "line_height": 1.1}}})
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "writes the proof set from recorded inputs; run on purpose"]
async fn proof_set() {
    let input = PathBuf::from(std::env::var("CHAUSAR_PROOF_INPUT").expect("set CHAUSAR_PROOF_INPUT"));
    let out = PathBuf::from(std::env::var("CHAUSAR_PROOF_DIR").expect("set CHAUSAR_PROOF_DIR"));
    std::fs::create_dir_all(&out).unwrap();
    let k = kernel().await;
    let c = owner(&k);
    let owned = json!({"rights": {"licence": "owned", "uses": ["social", "ads", "web", "print"]}});
    let mut report = Vec::new();
    let only = std::env::var("CHAUSAR_PROOF_ONLY").unwrap_or_default();
    let wants = |part: &str| only.is_empty() || only.split(',').any(|p| p.trim() == part);

    // Chausar's own brand, as docs/design/brand.md fixes it.
    let logo = add(&c, &input.join("logo.png"), owned.clone()).await;
    let brand = call(&c, "content.brand_save", json!({"kit": {
        "name": "Chausar", "tagline": "Your business, run by AI you can trust",
        "logos": [{"name": "primary", "asset_id": logo}],
        "colours": [{"name": "Jade", "hex": "#2FB67C", "role": "primary"}, {"name": "Ink", "hex": "#16181B", "role": "text"},
                    {"name": "Page", "hex": "#FBFBFA", "role": "background"}, {"name": "Deep green", "hex": "#0B7A45", "role": "accent"}]
    }}))
    .await["id"]
        .as_str()
        .unwrap()
        .to_string();

    let room = |n: &str| input.join("rooms").join(format!("{n}.jpg"));
    let mut rooms = std::collections::HashMap::new();
    for n in ["living", "living-2", "kitchen", "bedroom", "bathroom", "living-360"] {
        let extra = if n == "bedroom" {
            json!({"rights": {"licence": "owned", "uses": ["social", "ads", "web"]}, "provenance": {"virtually_staged": true}})
        } else {
            owned.clone()
        };
        rooms.insert(n, add(&c, &room(n), extra).await);
    }
    let clip = |n: &str| input.join("clips").join(format!("{n}.mp4"));
    let footage = wants("reels");
    let (mut library_clip, mut projects_clip, mut page_clip) = (String::new(), String::new(), String::new());
    if footage {
        library_clip = add(&c, &clip("library"), owned.clone()).await;
        projects_clip = add(&c, &clip("projects"), owned.clone()).await;
        page_clip = add(&c, &clip("walkthrough"), owned.clone()).await;
    }
    // Pictures of the screen, cropped to the shape of the photo slot they go in, from phone-sized
    // captures, so every word is as large in the ad as it is on a phone.
    let desk = add(&c, &input.join("screens").join("product-library.png"), owned.clone()).await;
    let desk_dark = add(&c, &input.join("screens").join("product-projects.png"), owned.clone()).await;

    // Five ads in three layouts.
    let ads = [
        (
            "split_offer",
            &desk,
            "All your content in one place",
            "Pictures, clips and brand kits, sorted for you",
            "Try Chausar",
        ),
        (
            "photo_headline",
            &rooms["living"],
            "Walkthroughs that sell the flat",
            "Photos, a 360° view and honest labels",
            "See how it works",
        ),
        ("poster", &desk_dark, "Five ads before lunch", "One brief, every size, your brand", "Start free"),
        (
            "split_offer",
            &rooms["kitchen"],
            "आपकी सारी सामग्री, एक जगह",
            "तस्वीरें, वीडियो और ब्रांड, सब व्यवस्थित",
            "Chausar आज़माएँ",
        ),
        (
            "poster",
            &rooms["bathroom"],
            "Every room, ready to share",
            "Rendered, labelled and approved by you",
            "Make a walkthrough",
        ),
    ];
    let mut ad_assets = Vec::new();
    for (n, (template, photo, head, sub, cta)) in ads.iter().enumerate().filter(|_| wants("ads") || footage) {
        let d = call(&c, "content.design_from_template", json!({"template": template, "preset": "instagram_portrait", "brand_id": brand,
            "title": format!("Ad {}", n + 1), "slots": {"photo": photo, "headline": head, "subline": sub, "cta": cta}})).await;
        let r = render(&c, d["id"].as_str().unwrap(), json!({"format": "jpeg"})).await;
        let id = r["asset_id"].as_str().unwrap().to_string();
        save(&c, &id, &out, &format!("ad-{}-{template}.jpg", n + 1)).await;
        ad_assets.push(id);
    }
    if wants("ads") {
        report.push(
            "Five ads, 1080x1350, in three layouts (split_offer, photo_headline, poster), one in Hindi"
                .into(),
        );
    }

    if wants("thumbs") {
        // Thumbnails.
        for (n, (head, pic)) in [
            ("Your first reel", &desk_dark),
            ("Make a walkthrough", &rooms["living-2"]),
            ("Brand kit in 5 minutes", &desk),
        ]
        .iter()
        .enumerate()
        {
            let t = call(&c, "content.design_from_template", json!({"template": "thumbnail_bold", "preset": "youtube_thumbnail", "brand_id": brand, "slots": {"photo": pic, "headline": head}})).await;
            let r = render(&c, t["id"].as_str().unwrap(), json!({"format": "jpeg"})).await;
            save(&c, r["asset_id"].as_str().unwrap(), &out, &format!("thumbnail-{}.jpg", n + 1)).await;
        }
        report.push("Thumbnail set: 3 x 1280x720".into());
    }
    if footage {
        // Three vertical reels.
        let narration = voice(
            &c,
            "Chausar keeps every picture, clip and logo in one place, and makes the posts for you.",
        )
        .await;
        let reels: [(&str, Vec<String>, Vec<Value>); 3] = [
            (
                "Reel 1 library",
                vec![library_clip.clone()],
                vec![title("t1", "Every picture, clip and logo in one place", 300, 2800, 0.62)],
            ),
            (
                "Reel 2 designs",
                vec![projects_clip.clone(), ad_assets[0].clone(), ad_assets[2].clone(), ad_assets[1].clone()],
                vec![title("t1", "Designs for every feed", 300, 2600, 0.7)],
            ),
            (
                "Reel 3 walkthrough",
                vec![rooms["living"].clone(), page_clip.clone(), rooms["kitchen"].clone()],
                vec![title("t1", "A walkthrough buyers can explore", 300, 2400, 0.7)],
            ),
        ];
        for (n, (name, items, titles)) in reels.iter().enumerate() {
            let v = call(
                &c,
                "content.video_create",
                json!({"title": name, "asset_ids": items, "seconds_per_picture": 2.5, "brand_id": brand,
            "voiceover_asset_id": if n == 0 { narration.clone() } else { None }, "variants": ["1:1"]}),
            )
            .await;
            let pid = v["id"].as_str().unwrap().to_string();
            call(&c, "content.timeline_edit", json!({"project_id": pid, "edits": titles})).await;
            if n == 0 {
                call(&c, "content.captions_import", json!({"project_id": pid, "burn_in": true, "style": {"look": "boxed"},
                "text": "1\n00:00:00,300 --> 00:00:03,000\nChausar keeps every picture, clip and logo\n\n2\n00:00:03,100 --> 00:00:06,500\nin one place, and makes the posts for you\n"})).await;
                let r = render(&c, &pid, json!({"format": "mp4", "variant": "1:1"})).await;
                save(&c, r["asset_id"].as_str().unwrap(), &out, "captioned-clip-1x1.mp4").await;
                let vtt =
                    call(&c, "content.captions_export", json!({"project_id": pid, "format": "vtt"})).await;
                save(&c, vtt["asset"]["id"].as_str().unwrap(), &out, "captioned-clip.vtt").await;
            }
            let r = render(&c, &pid, json!({"format": "mp4", "preset": "instagram_story"})).await;
            save(&c, r["asset_id"].as_str().unwrap(), &out, &format!("reel-{}.mp4", n + 1)).await;
            report.push(format!("{name}: 1080x1920 ({} encoder)", r["info"]["encoder"]));
        }
    }
    if wants("walkthrough") {
        // The walkthrough of the rendered flat.
        let w = call(&c, "content.project_save", json!({"kind": "walkthrough", "title": "Flat 4B walkthrough", "body": {
        "property": "Two-bedroom flat, Koregaon Park", "area": "Koregaon Park, Pune", "price": "₹1.2 crore",
        "details": ["2 bedrooms, 2 bathrooms", "Morning light in every room"],
        "rooms": [
            {"id": "living", "name": "Living room", "photos": [rooms["living"], rooms["living-2"]], "panorama": rooms["living-360"],
             "hotspots": [{"to": "kitchen", "yaw": 70, "pitch": -5, "label": "Kitchen"}]},
            {"id": "kitchen", "name": "Kitchen", "photos": [rooms["kitchen"]]},
            {"id": "bed", "name": "Bedroom", "photos": [rooms["bedroom"]]},
            {"id": "bath", "name": "Bathroom", "photos": [rooms["bathroom"]]}
        ],
        "seconds_per_photo": 3
    }}))
    .await;
        let wid = w["id"].as_str().unwrap().to_string();
        call(&c, "content.review", json!({"id": wid, "action": "approve"})).await;
        let r = render(&c, &wid, json!({"format": "mp4"})).await;
        save(&c, r["asset_id"].as_str().unwrap(), &out, "walkthrough.mp4").await;
        let page = call(&c, "content.walkthrough_export", json!({"id": wid})).await;
        save(&c, page["asset"]["id"].as_str().unwrap(), &out, "walkthrough.html").await;
        report.push(
            "Walkthrough: 1080x1920 video, staged label on the bedroom only, and a self-contained page"
                .into(),
        );
    }

    std::fs::write(out.join("made.txt"), report.join("\n") + "\n").unwrap();
}
