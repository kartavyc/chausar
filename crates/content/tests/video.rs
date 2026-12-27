mod support;

use chausar_kernel::Ctx;
use chausar_kernel::testkit::owner;
use serde_json::{Value, json};
use support::*;

fn ffprobe(k: &chausar_kernel::Kernel, path: &std::path::Path) -> Value {
    let ff = chausar_content::tools::find_ffmpeg(k).unwrap();
    let out = std::process::Command::new(&ff.probe)
        .args(["-v", "error", "-print_format", "json", "-show_format", "-show_streams"])
        .arg(path)
        .output()
        .unwrap();
    serde_json::from_slice(&out.stdout).unwrap()
}

/// A short tone, made by FFmpeg, as music.
fn tone(k: &chausar_kernel::Kernel, dir: &std::path::Path) -> Vec<u8> {
    let ff = chausar_content::tools::find_ffmpeg(k).unwrap();
    let out = dir.join("tone.m4a");
    let st = std::process::Command::new(&ff.path)
        .args(["-hide_banner", "-y", "-f", "lavfi", "-i", "sine=frequency=330:duration=12", "-c:a", "aac"])
        .arg(&out)
        .output()
        .unwrap();
    assert!(st.status.success());
    std::fs::read(out).unwrap()
}

async fn photos(c: &Ctx, n: u8) -> Vec<String> {
    let mut ids = Vec::new();
    for i in 0..n {
        let a = import(c, &format!("Photo {i}.jpg"), &photo(1600, 1067, i.wrapping_mul(40)), json!({})).await;
        ids.push(a["asset"]["id"].as_str().unwrap().to_string());
    }
    ids
}

async fn asset_path(c: &Ctx, id: &str) -> std::path::PathBuf {
    let a = call(c, "content.asset_get", json!({"id": id})).await;
    chausar_content::store::blob_path(&c.k, a["asset"]["sha256"].as_str().unwrap()).unwrap()
}

#[tokio::test]
async fn a_captioned_vertical_reel_with_ducked_music_renders_and_probes_right() {
    let k = kernel().await;
    if !ffmpeg_ready(&k) {
        eprintln!("skipped: no FFmpeg on this machine");
        return;
    }
    let c = owner(&k);
    let dir = tempfile::tempdir().unwrap();
    let pics = photos(&c, 4).await;
    let music = import(&c, "Tone.m4a", &tone(&k, dir.path()), json!({})).await["asset"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    // Free narration from this computer's voice, when there is one.
    let voice = if chausar_content::tools::system_speech().is_some() {
        let g = call(&c, "content.generate", json!({"kind": "voice", "provider": "system_speech", "prompt": "Fresh coffee, every morning, from seven."})).await;
        assert_eq!(g["needs_confirmation"], false);
        let gid = g["generation"]["id"].as_str().unwrap().to_string();
        let mut got = json!(null);
        for _ in 0..100 {
            got = call(&c, "content.generation_get", json!({"id": gid})).await;
            if got["state"] == "done" || got["state"] == "failed" {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        assert_eq!(got["state"], "done", "{got}");
        got["asset_ids"][0].as_str().map(str::to_string)
    } else {
        None
    };
    let v = call(&c, "content.video_create", json!({"title": "Morning reel", "asset_ids": pics, "seconds_per_picture": 2.5, "music_asset_id": music, "voiceover_asset_id": voice, "variants": ["1:1"]})).await;
    let pid = v["id"].as_str().unwrap().to_string();
    // Edits by name, as an agent or the timeline screen sends them.
    call(&c, "content.timeline_edit", json!({"project_id": pid, "edits": [
        {"edit": "transition", "clip_id": "c3", "transition": {"kind": "fade_black", "ms": 400}},
        {"edit": "add", "track_id": "titles", "kind": "text", "clip": {"id": "t1", "text": "Kesar Coffee", "start_ms": 300, "duration_ms": 2000}}
    ]}))
    .await;
    call(&c, "content.captions_import", json!({"project_id": pid, "burn_in": true, "style": {"look": "boxed"}, "text": "1\n00:00:00,500 --> 00:00:03,000\nFresh coffee, every morning\n\n2\n00:00:03,200 --> 00:00:06,000\nfrom seven\n"})).await;

    let r =
        call(&c, "content.render", json!({"project_id": pid, "format": "mp4", "preset": "instagram_story"}))
            .await;
    let done = wait_render(&c, r["id"].as_str().unwrap(), 180).await;
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(done["progress"], 100);
    let path = asset_path(&c, done["asset_id"].as_str().unwrap()).await;
    let p = ffprobe(&k, &path);
    let streams = p["streams"].as_array().unwrap();
    let video = streams.iter().find(|s| s["codec_type"] == "video").unwrap();
    assert_eq!((video["width"].as_i64(), video["height"].as_i64()), (Some(1080), Some(1920)));
    assert_eq!(video["codec_name"], "h264");
    assert!(streams.iter().any(|s| s["codec_type"] == "audio"), "music and voice are mixed in");
    let secs: f64 = p["format"]["duration"].as_str().unwrap().parse().unwrap();
    assert!((8.0..=10.5).contains(&secs), "{secs}");

    // The square variant uses the same timeline.
    let sq = call(&c, "content.render", json!({"project_id": pid, "format": "mp4", "variant": "1:1"})).await;
    let sq = wait_render(&c, sq["id"].as_str().unwrap(), 180).await;
    assert_eq!(sq["state"], "done", "{sq}");
    let p = ffprobe(&k, &asset_path(&c, sq["asset_id"].as_str().unwrap()).await);
    let v = p["streams"].as_array().unwrap().iter().find(|s| s["codec_type"] == "video").unwrap().clone();
    assert_eq!((v["width"].as_i64(), v["height"].as_i64()), (Some(1080), Some(1080)));

    // A still at a moment comes from the same graph.
    let f = call(&c, "content.frame", json!({"project_id": pid, "at_ms": 1000})).await;
    assert_eq!((f["width"].as_i64(), f["height"].as_i64()), (Some(1080), Some(1920)));
    let srt = call(&c, "content.captions_export", json!({"project_id": pid, "format": "vtt"})).await;
    assert!(srt["text"].as_str().unwrap().starts_with("WEBVTT"));
}

#[tokio::test]
async fn a_render_can_be_cancelled() {
    let k = kernel().await;
    if !ffmpeg_ready(&k) {
        return;
    }
    let c = owner(&k);
    let pics = photos(&c, 8).await;
    let v = call(
        &c,
        "content.video_create",
        json!({"title": "Long", "asset_ids": pics, "seconds_per_picture": 6}),
    )
    .await;
    let r = call(&c, "content.render", json!({"project_id": v["id"], "format": "mp4"})).await;
    let id = r["id"].as_str().unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(600)).await;
    call(&c, "content.render_cancel", json!({"id": id})).await;
    let end = wait_render(&c, id, 30).await;
    assert_eq!(end["state"], "cancelled", "{end}");
}

#[tokio::test]
async fn video_needs_ffmpeg_and_says_so() {
    let k = kernel().await;
    let c = owner(&k);
    let caps = call(&c, "content.capabilities", json!({})).await;
    let video = caps["items"].as_array().unwrap().iter().find(|i| i["id"] == "video").unwrap().clone();
    assert_eq!(video["ready"].as_bool(), Some(ffmpeg_ready(&k)));
    let openai = caps["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == "generate:openai_images")
        .unwrap()
        .clone();
    assert_eq!(openai["ready"], false);
    assert_eq!(openai["fix_op"], "connections.start");
}
