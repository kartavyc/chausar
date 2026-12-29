mod support;

use chausar_kernel::{Code, testkit};
use serde_json::json;
use support::*;

#[tokio::test]
async fn replacing_burned_words_previews_the_saved_pixels_and_sound_without_writing() {
    let k = kernel().await;
    if !ffmpeg_ready(&k) {
        assert!(std::env::var_os("CHAUSAR_FFMPEG").is_none());
        return;
    }
    let c = testkit::owner(&k);
    let image = import(&c, "card.jpg", &photo(400, 250, 14), json!({})).await;
    let p = call(
        &c,
        "content.project_save",
        json!({
            "title":"Review", "kind":"video", "body":{
                "width":480, "height":320,
                "tracks":[{"id":"main", "kind":"video", "clips":[{
                    "id":"shot","asset_id":image["asset"]["id"],"duration_ms":1500
                }]}]
            }
        }),
    )
    .await;
    let id = &p["id"];
    let frame = |ms| json!({"project_id":id,"at_ms":ms});
    let clean = call(&c, "content.frame", frame(500)).await;
    let saved = call(
        &c,
        "content.captions_import",
        json!({"project_id":id, "burn_in":true,
        "text":"1\n00:00:00,000 --> 00:00:01,200\nOld words\n"}),
    )
    .await;
    let old = call(&c, "content.frame", frame(500)).await;
    assert_ne!(old["png_base64"], clean["png_base64"]);
    let caps = json!({"burn_in":true,"style":{"position":"top","look":"boxed"},
        "cues":[{"start_ms":200,"end_ms":800,"text":"नमस्ते दुनिया"}]});
    let input = json!({"project_id":id,"version":saved["version"],"at_ms":500,"captions":caps});
    let proof = call(&c, "content.frame", input.clone()).await;
    assert_eq!(proof["proposed"], true);
    assert_ne!(proof["png_base64"], old["png_base64"]);
    let playback = call(&c, "content.video_preview", input.clone()).await;
    let mut separate = input.clone();
    separate["captions"]["burn_in"] = json!(false);
    assert_eq!(call(&c, "content.frame", separate).await["png_base64"], clean["png_base64"]);
    let mut removed = input.clone();
    removed["captions"]["cues"] = json!([]);
    assert_eq!(call(&c, "content.frame", removed).await["png_base64"], clean["png_base64"]);
    let mut gap = input.clone();
    gap["at_ms"] = json!(900);
    let gap = call(&c, "content.frame", gap).await;
    let mut invalid = input.clone();
    invalid["captions"]["style"]["size"] = json!(90000);
    for op in ["content.frame", "content.video_preview"] {
        assert!(c.call(op, invalid.clone()).await.is_err());
        assert_eq!(
            testkit::agent(&k, "reader").call(op, input.clone()).await.unwrap_err().code,
            Code::Denied
        );
    }
    assert_eq!(call(&c, "content.project_get", json!({"id":id})).await, saved);
    assert_eq!(call(&c, "content.renders", json!({"id":id})).await, json!([]));
    let mut body = saved["body"].clone();
    body["captions"] = caps;
    let next =
        call(&c, "content.project_save", json!({"id":id,"version":saved["version"],"body":body})).await;
    assert_eq!(call(&c, "content.frame", frame(500)).await["png_base64"], proof["png_base64"]);
    assert_eq!(call(&c, "content.frame", frame(900)).await["png_base64"], gap["png_base64"]);
    let played =
        call(&c, "content.video_preview", json!({"project_id":id,"version":next["version"],"at_ms":500}))
            .await;
    assert!(played["frames"] == playback["frames"] && played["wav"] == playback["wav"]);
    for op in ["content.frame", "content.video_preview"] {
        assert_eq!(c.call(op, input.clone()).await.unwrap_err().code, Code::Conflict);
    }
}

#[tokio::test]
async fn render_and_sidecar_use_the_requested_version_and_measured_file() {
    let k = kernel().await;
    if !ffmpeg_ready(&k) {
        assert!(std::env::var_os("CHAUSAR_FFMPEG").is_none());
        return;
    }
    let c = testkit::owner(&k);
    let image = import(&c, "card.jpg", &photo(400, 250, 14), json!({})).await;
    let p = call(
        &c,
        "content.project_save",
        json!({
            "title":"नमस्ते", "kind":"video", "body":{
                "width":480, "height":320,
                "tracks":[{"id":"main", "kind":"video", "clips":[{
                    "id":"shot","asset_id":image["asset"]["id"],"duration_ms":1500
                }]}]
            }
        }),
    )
    .await;
    let id = &p["id"];
    let original = "1\n00:00:00,120 --> 00:00:01,200\nभोर का समय\n";
    let saved = call(
        &c,
        "content.captions_import",
        json!({"project_id":id, "burn_in":false,
        "text":original}),
    )
    .await;
    call(
        &c,
        "content.captions_import",
        json!({"project_id":id,"burn_in":true,
        "text":"1\n00:00:00,100 --> 00:00:01,100\nReplaced\n"}),
    )
    .await;
    let r =
        call(&c, "content.render", json!({"project_id":id, "version":saved["version"],"format":"mp4"})).await;
    let done = wait_render(&c, r["id"].as_str().unwrap(), 45).await;
    assert_eq!(done["state"], "done", "{done}");
    let info = &done["info"];
    assert_eq!(done["project_version"], saved["version"]);
    assert_eq!(info["width"], 480);
    assert_eq!(info["height"], 320);
    assert!(info["file_duration_ms"].as_i64().unwrap().abs_diff(1500) < 60);
    let srt = call(&c, "content.asset_get", json!({"id":info["captions_asset_id"]})).await;
    assert_eq!(srt["asset"]["provenance"]["render_id"], done["id"]);
    let data = chausar_content::store::get(&k, srt["asset"]["sha256"].as_str().unwrap()).unwrap();
    assert_eq!(data, original.as_bytes());
    let video = call(&c, "content.asset_get", json!({"id":done["asset_id"]})).await;
    assert_eq!(video["asset"]["duration_ms"], info["file_duration_ms"]);
    assert_eq!(video["asset"]["provenance"]["derived_from"], json!([image["asset"]["id"]]));
    assert_eq!(
        call(&c, "content.asset_get", json!({"id":image["asset"]["id"]})).await["asset"]["sha256"],
        image["asset"]["sha256"]
    );
}

#[tokio::test]
async fn refused_footage_cannot_be_previewed_or_queued_for_export() {
    let k = kernel().await;
    if !ffmpeg_ready(&k) {
        assert!(std::env::var_os("CHAUSAR_FFMPEG").is_none());
        return;
    }
    let c = testkit::owner(&k);
    let a = import(
        &c,
        "withdrawn.jpg",
        &photo(150, 100, 12),
        json!({"rights":{"licence":"owned","people":[{"name":"Example","consent":"refused"}]}}),
    )
    .await;
    let p = call(&c, "content.video_create", json!({"title":"Test","asset_ids":[a["asset"]["id"]]})).await;
    for (op, input) in [
        ("content.frame", json!({"project_id":p["id"],"at_ms":0})),
        ("content.video_preview", json!({"project_id":p["id"],"at_ms":0,"version":p["version"]})),
        ("content.render", json!({"project_id":p["id"],"format":"mp4"})),
    ] {
        assert_eq!(c.call(op, input).await.unwrap_err().code, Code::Denied);
    }
    assert_eq!(call(&c, "content.renders", json!({"id":p["id"]})).await, json!([]));
}
