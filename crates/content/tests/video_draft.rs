mod support;

use chausar_kernel::testkit::owner;
use serde_json::json;
use support::*;

// Raw PCM noise with deterministic amplitude, no external voice or service.
fn noise() -> Vec<u8> {
    let rate = 24_000u32;
    let len = rate * 2;
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + len).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend([1, 0, 1, 0]);
    wav.extend(rate.to_le_bytes());
    wav.extend(len.to_le_bytes());
    wav.extend([2, 0, 16, 0]);
    wav.extend(b"data");
    wav.extend(len.to_le_bytes());
    let mut seed = 1u32;
    for _ in 0..rate {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        wav.extend(((seed >> 21) as i16 - 1024).to_le_bytes());
    }
    wav
}

#[tokio::test]
async fn preview_uses_actual_mix_multiple_windows_and_version_without_creating_files() {
    let k = kernel().await;
    if !ffmpeg_ready(&k) {
        assert!(std::env::var_os("CHAUSAR_FFMPEG").is_none(), "Configured FFmpeg was not available");
        return;
    }
    let c = owner(&k);
    let a = import(&c, "first.jpg", &photo(400, 400, 0), json!({})).await;
    let b = import(&c, "second.jpg", &photo(400, 400, 255), json!({})).await;
    let voice = import(&c, "voice.wav", &noise(), json!({})).await;
    let p = call(
        &c,
        "content.video_create",
        json!({
            "title":"Cuts","asset_ids":[a["asset"]["id"],b["asset"]["id"]],
            "crossfade_ms":0, "seconds_per_picture":3.5, "voiceover_asset_id":voice["asset"]["id"]
        }),
    )
    .await;
    let id = &p["id"];
    let input = json!({"project_id":id,"version":p["version"],"at_ms":0});
    let first = call(&c, "content.video_preview", input.clone()).await;
    assert_eq!(first["end_ms"], 6000);
    let wav = b64d(first["wav"].as_str().unwrap());
    let offset = wav.windows(4).position(|s| s == b"data").unwrap() + 8;
    let sample = |n: usize| &wav[offset + n * 96..offset + (n + 50) * 96];
    assert!(sample(50).iter().all(|&x| x == 0), "narration should start at 300 ms");
    assert!(sample(400).iter().any(|&x| x != 0), "narration is audible");
    assert!(sample(1900).iter().all(|&x| x == 0), "narration has ended");
    let frames = first["frames"].as_array().unwrap();
    assert_eq!(frames.len(), 72);
    let red = |n: usize| {
        let img = image::load_from_memory(&b64d(frames[n].as_str().unwrap())).unwrap().into_rgb8();
        assert_eq!(img.height(), 512);
        img.get_pixel(60, 25)[0]
    };
    assert!(red(0).abs_diff(red(70)) > 20, "the picture changes after the cut");
    let last =
        call(&c, "content.video_preview", json!({"project_id":id,"version":p["version"],"at_ms":6500})).await;
    assert_eq!(last["start_ms"], 6000);
    assert_eq!(last["total_ms"], 7000);
    assert_eq!(last["frames"].as_array().unwrap().len(), 12);
    assert!(b64d(last["wav"].as_str().unwrap()).len().abs_diff(96_000) < 256);
    assert_eq!(call(&c, "content.renders", json!({"id":id})).await, json!([]));
    assert_eq!(call(&c, "content.project_get", json!({"id":id})).await["version"], p["version"]);
    call(
        &c,
        "content.captions_import",
        json!({"project_id":id,"burn_in":true,"text":"1\n00:00:00,400 --> 00:00:01,600\nHello\n"}),
    )
    .await;
    assert!(c.call("content.video_preview", input).await.is_err());
}

#[tokio::test]
async fn a_draft_cannot_be_opened_by_other_workspaces_agents_or_automations() {
    use chausar_kernel::{Actor, Autonomy, Code, Reach, testkit};
    let k = kernel().await;
    let c = owner(&k);
    let a = import(&c, "test.jpg", &photo(30, 30, 3), json!({})).await;
    let p = call(&c, "content.video_create", json!({"title":"Local","asset_ids":[a["asset"]["id"]]})).await;
    let input = json!({"project_id":p["id"],"version":p["version"],"at_ms":0});
    let other = k.ctx(Actor::Owner, Some("other-business"));
    assert!(other.call("content.video_preview", input.clone()).await.is_err());
    let agent = testkit::agent(&k, "helper");
    assert_eq!(agent.call("content.video_preview", input.clone()).await.unwrap_err().code, Code::Denied);
    let ws = testkit::first_workspace(&k);
    for autonomy in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let actor = Actor::Workflow {
            workflow_id: "w".into(),
            run_id: "r".into(),
            step: None,
            reach: Some(Reach { autonomy, agents: vec![], tools: None, author: None }),
        };
        assert_eq!(
            k.ctx(actor, Some(&ws)).call("content.video_preview", input.clone()).await.unwrap_err().code,
            Code::Denied
        );
    }
}

#[tokio::test]
async fn only_an_editor_can_preview_the_exact_unsaved_title_and_then_keep_it() {
    use chausar_kernel::{Code, testkit};
    let k = kernel().await;
    if !ffmpeg_ready(&k) {
        assert!(std::env::var_os("CHAUSAR_FFMPEG").is_none(), "Configured FFmpeg was not available");
        return;
    }
    let c = owner(&k);
    let a = import(&c, "sample.jpg", &photo(360, 560, 3), json!({})).await;
    let p = call(&c, "content.video_create", json!({"title":"Show","asset_ids":[a["asset"]["id"]]})).await;
    let id = &p["id"];
    let original = call(&c, "content.frame", json!({"project_id":id,"at_ms":750})).await;
    let edits = json!([{"edit":"add","kind":"text","track_id":"words","clip":{"id":"opening","text":"Workshop","start_ms":500,"duration_ms":1500,"rect":{"x":0.08,"y":0.68,"w":0.84,"h":0.2},"style":{"size":62,"colour":"#FFFFFF","background":"#172338","align":"centre"}}}]);
    let input = json!({"project_id":id,"version":p["version"],"at_ms":750,"edits":edits});
    let preview = call(&c, "content.frame", input.clone()).await;
    assert_eq!(preview["proposed"], true);
    assert_ne!(preview["png_base64"], original["png_base64"]);
    assert_eq!(call(&c, "content.project_get", json!({"id":id})).await["version"], p["version"]);
    let mut bad = input.clone();
    bad["edits"][0]["clip"]["rect"]["w"] = json!(990);
    assert!(c.call("content.frame", bad).await.is_err());
    assert_eq!(
        testkit::agent(&k, "reviewer").call("content.frame", input.clone()).await.unwrap_err().code,
        Code::Denied
    );
    let mut foreign = input.clone();
    foreign["edits"][0] = json!({"edit":"add","kind":"overlay","track_id":"mark","clip":{"id":"mark","asset_id":"other_workspace","duration_ms":500}});
    assert!(c.call("content.frame", foreign).await.is_err());
    let saved =
        call(&c, "content.timeline_edit", json!({"project_id":id,"version":p["version"],"edits":edits}))
            .await;
    assert!(c.call("content.frame", input).await.is_err());
    let proof =
        call(&c, "content.frame", json!({"project_id":id,"version":saved["version"],"at_ms":750})).await;
    assert_eq!(proof["png_base64"], preview["png_base64"]);
    assert_eq!(call(&c, "content.renders", json!({"id":id})).await, json!([]));
}

#[tokio::test]
async fn whole_design_and_halfway_transition_show_the_same_picture_as_playback() {
    use image::{ImageFormat, Rgb, RgbImage};
    let k = kernel().await;
    if !ffmpeg_ready(&k) {
        assert!(std::env::var_os("CHAUSAR_FFMPEG").is_none(), "Configured FFmpeg was not available");
        return;
    }
    let c = owner(&k);
    let mut canvas = RgbImage::from_pixel(800, 200, Rgb([0, 0, 250]));
    for (x, _, p) in canvas.enumerate_pixels_mut() {
        if !(160..=640).contains(&x) {
            *p = Rgb([255, 0, 0]);
        }
    }
    let mut bytes = std::io::Cursor::new(vec![]);
    canvas.write_to(&mut bytes, ImageFormat::Png).unwrap();
    let a = import(&c, "edges.png", &bytes.into_inner(), json!({})).await;
    let b = import(&c, "next.jpg", &photo(400, 400, 250), json!({})).await;
    let p=call(&c,"content.video_create",json!({"title":"Proof","asset_ids":[a["asset"]["id"],b["asset"]["id"]],"seconds_per_picture":2,"crossfade_ms":500})).await;
    let mut clip = p["body"]["tracks"][0]["clips"][0].clone();
    clip["fit"] = json!("contain_blur");
    clip["motion"] = json!(null);
    let changed=call(&c,"content.timeline_edit",json!({"project_id":p["id"],"version":p["version"],"edits":[{"edit":"delete","clip_id":"c1","ripple":false},{"edit":"add","track_id":"main","kind":"video","clip":clip}]})).await;
    let still = |frame: serde_json::Value| {
        image::load_from_memory(&b64d(frame["png_base64"].as_str().unwrap())).unwrap().into_rgb8()
    };
    let early = still(call(&c, "content.frame", json!({"project_id":p["id"],"at_ms":900})).await);
    assert!(early.get_pixel(early.width() / 10, early.height() / 2)[0] > 200, "red edge should be visible");
    let middle = still(call(&c, "content.frame", json!({"project_id":p["id"],"at_ms":1750})).await);
    let play = call(
        &c,
        "content.video_preview",
        json!({"project_id":p["id"],"version":changed["version"],"at_ms":1750}),
    )
    .await;
    let mid = image::load_from_memory(&b64d(play["frames"][21].as_str().unwrap())).unwrap().into_rgb8();
    let pixel = |img: &RgbImage| img.get_pixel(img.width() / 2, img.height() / 3)[1];
    assert!(pixel(&middle).abs_diff(pixel(&mid)) < 24, "still {} playback {}", pixel(&middle), pixel(&mid));
    assert!(pixel(&middle).abs_diff(pixel(&early)) > 30, "crossfade has started");
    // 250 ms into this 30 fps entrance is between frames. The requested
    // overlay starts right here, so the preceding frame would hide it.
    let overlay = still(
        call(
            &c,
            "content.frame",
            json!({
                "project_id":p["id"],"version":changed["version"],"at_ms":1750,
                "edits":[{"edit":"add","kind":"overlay","track_id":"watermark","clip":{
                    "id":"mark","asset_id":a["asset"]["id"],"start_ms":1750,"duration_ms":500,
                    "rect":{"x":0.0,"y":0.0,"w":0.8,"h":0.3}
                }}]
            }),
        )
        .await,
    );
    let mark = overlay.get_pixel(overlay.width() / 3, overlay.height() / 20);
    assert!(mark[2] > 220 && mark[1] < 22 && mark[0] < 22, "expected blue mark, got {mark:?}");
}
