//! Generation adapters against a local fixture server shaped like each provider's documented API.
//! Nothing here reaches a real provider.

#[path = "generation/orders.rs"]
mod orders;
mod support;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use chausar_content::ContentModule;
use chausar_kernel::testkit::{self, agent, owner};
use chausar_kernel::{Clock, Code, Ctx, Kernel, SECOND, Secret};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use support::*;

const KEY: &str = "fixture-key";

#[derive(Default)]
struct Fixture {
    requests: Mutex<Vec<Value>>,
    hits: Mutex<HashMap<String, u32>>,
    polls: Mutex<u32>,
    base: Mutex<String>,
    allow_fal: tokio::sync::Notify,
}
type S = State<Arc<Fixture>>;
impl Fixture {
    fn hit(&self, k: &str) {
        *self.hits.lock().unwrap().entry(k.into()).or_default() += 1;
    }
    fn hits(&self, k: &str) -> u32 {
        self.hits.lock().unwrap().get(k).copied().unwrap_or(0)
    }
    /// A different picture each time, so the library does not merge results as duplicates.
    fn pic(&self) -> Vec<u8> {
        let n: u32 = self.hits.lock().unwrap().values().sum();
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(64, 64, image::Rgb([200, (n * 20) as u8, 40]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        png.into_inner()
    }
    fn base(&self) -> String {
        self.base.lock().unwrap().clone()
    }
}
fn bad() -> Response {
    (StatusCode::UNAUTHORIZED, "{\"error\":\"bad key\"}").into_response()
}

async fn openai(State(f): S, h: HeaderMap, body: Bytes) -> Response {
    if h.get("authorization").and_then(|v| v.to_str().ok()) != Some(&format!("Bearer {KEY}")) {
        return bad();
    }
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert!(v["prompt"].is_string() && v["model"].is_string());
    f.requests.lock().unwrap().push(v);
    f.hit("openai");
    axum::Json(json!({"created": 1, "data": [{"b64_json": b64(&f.pic())}], "usage": {"total_tokens": 100}}))
        .into_response()
}
async fn gemini(State(f): S, Path(rest): Path<String>, h: HeaderMap, body: Bytes) -> Response {
    if h.get("x-goog-api-key").and_then(|v| v.to_str().ok()) != Some(KEY) {
        return bad();
    }
    assert!(rest.ends_with(":generateContent"), "{rest}");
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(v["generationConfig"]["responseModalities"], json!(["TEXT", "IMAGE"]));
    f.hit("gemini");
    axum::Json(json!({"candidates": [{"content": {"parts": [{"text": "Here it is"}, {"inlineData": {"mimeType": "image/png", "data": b64(&f.pic())}}]}}]})).into_response()
}
async fn fal_submit(State(f): S, h: HeaderMap, body: Bytes) -> Response {
    if h.get("authorization").and_then(|v| v.to_str().ok()) != Some(&format!("Key {KEY}")) {
        return bad();
    }
    f.requests.lock().unwrap().push(serde_json::from_slice(&body).unwrap());
    f.hit("fal");
    if f.hits("delay") > 0 {
        f.allow_fal.notified().await;
    }
    if f.hits("signed-url") > 0 {
        return axum::Json(json!({"request_id":"req_1","status_url":format!("{}/fal-ai/flux/requests/req_1/status?signature=private-fixture",f.base())})).into_response();
    }
    if f.hits("missing-id") > 0 {
        return axum::Json(json!({"status":"accepted"})).into_response();
    }
    let b = f.base();
    axum::Json(json!({"request_id": "req_1", "status_url": format!("{b}/fal-ai/flux/requests/req_1/status"), "response_url": format!("{b}/fal-ai/flux/requests/req_1"), "cancel_url": format!("{b}/fal-ai/flux/requests/req_1/cancel")})).into_response()
}
async fn fal_status(State(f): S) -> Response {
    let mut p = f.polls.lock().unwrap();
    *p += 1;
    if f.hits("offline") > 0 && *p == 1 {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if f.hits("failed") > 0 {
        return axum::Json(json!({"status":"failed","actual_cost_usd":"0.13"})).into_response();
    }
    if f.hits("wrong-id") > 0 {
        return axum::Json(json!({"status":"completed","request_id":"other"})).into_response();
    }
    axum::Json(json!({"status": if *p < 2 { "IN_PROGRESS" } else { "COMPLETED" }})).into_response()
}
async fn fal_result(State(f): S) -> Response {
    f.hit("result");
    axum::Json(json!({"actual_cost":{"currency":"USD","minor":2},"images": [{"url": format!("{}/files/out.png", f.base()), "width": 64, "height": 64}]}))
        .into_response()
}
async fn replicate_create(State(f): S, h: HeaderMap, body: Bytes) -> Response {
    if h.get("authorization").and_then(|v| v.to_str().ok()) != Some(&format!("Bearer {KEY}")) {
        return bad();
    }
    let v: Value = serde_json::from_slice(&body).unwrap();
    assert!(v["input"]["prompt"].is_string());
    f.hit("replicate");
    axum::Json(json!({"id": "pred_1", "status": "starting", "urls": {"get": format!("{}/v1/predictions/pred_1", f.base())}})).into_response()
}
async fn replicate_get(State(f): S) -> Response {
    axum::Json(
        json!({"id": "pred_1", "status": "succeeded", "output": [format!("{}/files/auth.png", f.base())]}),
    )
    .into_response()
}
async fn higgs_submit(State(f): S, h: HeaderMap) -> Response {
    if h.get("authorization").and_then(|v| v.to_str().ok()) != Some(&format!("Key {KEY}")) {
        return bad();
    }
    f.hit("higgsfield");
    axum::Json(json!({"status": "queued", "request_id": "hf_1", "status_url": format!("{}/requests/hf_1/status", f.base())})).into_response()
}
async fn higgs_status(State(f): S) -> Response {
    axum::Json(json!({"status": "completed", "request_id": "hf_1", "images": [{"url": format!("{}/files/out.png", f.base())}]})).into_response()
}
async fn eleven(State(f): S, h: HeaderMap) -> Response {
    if h.get("xi-api-key").and_then(|v| v.to_str().ok()) != Some(KEY) {
        return bad();
    }
    f.hit("elevenlabs");
    ([("content-type", "audio/mpeg"), ("x-billed-cost-usd", "0.14")], vec![0xFFu8, 0xFB, 0x90, 0x00])
        .into_response()
}
async fn transcribe(State(f): S, h: HeaderMap, body: Bytes) -> Response {
    if h.get("authorization").and_then(|v| v.to_str().ok()) != Some(&format!("Bearer {KEY}")) {
        return bad();
    }
    let text = String::from_utf8_lossy(&body);
    assert!(text.contains("name=\"model\"") && text.contains("whisper-1") && text.contains("name=\"file\""));
    f.hit("transcribe");
    "1\n00:00:00,000 --> 00:00:02,500\nFresh coffee every morning\n\n2\n00:00:02,600 --> 00:00:04,000\nfrom seven\n".into_response()
}
async fn file(State(f): S, Path(name): Path<String>, h: HeaderMap) -> Response {
    if name == "auth.png" && h.get("authorization").is_none() {
        return bad();
    }
    ([("content-type", "image/png")], f.pic()).into_response()
}

async fn serve() -> Arc<Fixture> {
    let f = Arc::new(Fixture::default());
    let app = Router::new()
        .route("/v1/images/generations", post(openai))
        .route("/v1/images/edits", post(openai))
        .route("/v1beta/models/{rest}", post(gemini))
        .route("/fal-ai/flux/schnell", post(fal_submit))
        .route("/fal-ai/kling-video/v2.6/pro/image-to-video", post(fal_submit))
        .route("/fal-ai/flux/requests/req_1/status", get(fal_status))
        .route("/fal-ai/flux/requests/req_1", get(fal_result))
        .route("/v1/models/black-forest-labs/flux-schnell/predictions", post(replicate_create))
        .route("/v1/predictions/pred_1", get(replicate_get))
        .route("/higgsfield-ai/soul/standard", post(higgs_submit))
        .route("/requests/hf_1/status", get(higgs_status))
        .route("/v1/text-to-speech/{voice}", post(eleven))
        .route("/v1/audio/transcriptions", post(transcribe))
        .route("/files/{name}", get(file))
        .with_state(f.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    *f.base.lock().unwrap() = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    f
}

/// A connection the way the connect module stores one: a row and a vault secret.
fn connect(k: &Kernel, connector: &str, base: &str, provider: &str) {
    let ws = testkit::first_workspace(k);
    k.db()
        .write(|tx| {
            tx.execute_batch("CREATE TABLE IF NOT EXISTS connections(id TEXT PRIMARY KEY, workspace_id TEXT NOT NULL, connector TEXT NOT NULL, state TEXT NOT NULL, last_ok_at INTEGER)")?;
            let id = format!("con_{connector}");
            tx.execute("INSERT OR REPLACE INTO connections(id,workspace_id,connector,state) VALUES(?,?,?,'ready')", [&id, &ws, &connector.to_string()])?;
            k.vault().put(tx, &format!("connection:{id}:token"), &Secret::new(KEY))?;
            chausar_kernel::base::set_setting(tx, &format!("content.provider.{provider}.base_url"), &json!(base))?;
            Ok(())
        })
        .unwrap();
}

async fn settle(k: &Kernel, c: &Ctx, id: &str) -> Value {
    for _ in 0..60 {
        let g = call(c, "content.generation_get", json!({"id": id})).await;
        if ["done", "failed", "uncertain", "cancelled"].contains(&g["state"].as_str().unwrap()) {
            return g;
        }
        k.clock().advance(5 * SECOND);
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
    panic!("generation {id} did not settle");
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_connected_says_what_connecting_enables() {
    let k = kernel().await;
    let c = owner(&k);
    let e =
        c.call("content.generate", json!({"kind": "image", "prompt": "A cup of coffee"})).await.unwrap_err();
    assert_eq!(e.code, Code::AuthRequired);
    let data = e.data.unwrap();
    assert!(data["connector"].is_string());
    assert!(data["options"].as_array().unwrap().len() >= 4, "{data}");
    let e = c
        .call("content.generate", json!({"kind": "video", "prompt": "x", "provider": "higgsfield"}))
        .await
        .unwrap_err();
    assert!(e.message.contains("Higgsfield"), "{}", e.message);
}

#[tokio::test(flavor = "multi_thread")]
async fn every_adapter_works_against_its_documented_shape() {
    let f = serve().await;
    let k = kernel().await;
    let c = owner(&k);
    let b = f.base();
    for (connector, provider) in [
        ("openai", "openai_images"),
        ("gemini", "gemini_images"),
        ("fal", "fal"),
        ("replicate", "replicate"),
        ("higgsfield", "higgsfield"),
        ("elevenlabs", "elevenlabs"),
    ] {
        connect(&k, connector, &b, provider);
    }
    let ref_pic = import(&c, "Cup.jpg", &photo(300, 200, 1), json!({})).await["asset"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    for (provider, kind, extra, fixture) in [
        ("openai_images", "image", json!({}), "openai"),
        ("openai_images", "image", json!({"refs": [ref_pic]}), "openai"),
        ("gemini_images", "image", json!({"aspect": "9:16", "refs": [ref_pic]}), "gemini"),
        ("fal", "image", json!({}), "fal"),
        ("replicate", "image", json!({}), "replicate"),
        ("higgsfield", "image", json!({"aspect": "9:16"}), "higgsfield"),
        ("elevenlabs", "voice", json!({"voice": "voice_fixture"}), "elevenlabs"),
    ] {
        let before = f.hits(fixture);
        let mut input =
            json!({"kind": kind, "prompt": "A warm cup of coffee on a wooden table", "provider": provider});
        for (k2, v) in extra.as_object().unwrap() {
            input[k2] = v.clone();
        }
        // Paid: first a quote and nothing sent.
        let q = call(&c, "content.generate", input.clone()).await;
        assert_eq!(q["needs_confirmation"], true, "{provider}");
        assert_eq!(f.hits(fixture), before, "{provider}: a quote sends nothing");
        input["confirm_cost"] = json!(true);
        let g = call(&c, "content.generate", input).await;
        let id = g["generation"]["id"].as_str().unwrap().to_string();
        let done = settle(&k, &c, &id).await;
        assert_eq!(done["state"], "done", "{provider}: {done}");
        assert_eq!(f.hits(fixture), before + 1, "{provider}: sent once");
        let a = call(&c, "content.asset_get", json!({"id": done["asset_ids"][0]})).await;
        assert_eq!(a["asset"]["provenance"]["origin"], "generated", "{provider}");
        assert_eq!(a["asset"]["provenance"]["provider"], provider);
        assert!(done["receipt_id"].is_string(), "{provider}: a receipt records the call");
        if kind == "image" {
            assert_eq!(a["asset"]["kind"], "image", "{provider}");
        }
    }
    // Gemini's published price shows as an amount; Higgsfield's is unknown and says so.
    let q = call(
        &c,
        "content.generate_quote",
        json!({"kind": "image", "prompt": "x", "provider": "gemini_images", "count": 1}),
    )
    .await;
    assert_eq!(q["amount"], json!({"minor": 7, "currency": "USD"}));
    let q =
        call(&c, "content.generate_quote", json!({"kind": "image", "prompt": "x", "provider": "higgsfield"}))
            .await;
    assert!(q["amount"].is_null() && q["basis"].as_str().unwrap().contains("not published"), "{q}");
}

#[tokio::test]
async fn media_quotes_show_the_exact_rate_even_below_a_hundredth_of_a_cent() {
    let k = kernel().await;
    let c = owner(&k);
    for (model, rate, cents) in
        [("eleven_flash_v2_5", "$0.000040", 1), ("eleven_multilingual_v2", "$0.000080", 2)]
    {
        let request = json!({
            "kind":"voice", "voice":"sample", "provider":"elevenlabs", "model":model,
            "prompt":"च".repeat(250), "confirm_cost":true
        });
        let price = call(&c, "content.generate_quote", request.clone()).await;
        assert_eq!(price["amount"], json!({"minor":cents, "currency":"USD"}));
        assert!(price["basis"].as_str().unwrap().starts_with(&format!("250 characters at {rate} each")));
        let (_, facts) = c.facts("content.generate", &request).await.unwrap();
        assert_eq!(json!(facts.amount), price["amount"]);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn agents_need_approval_to_spend_but_can_ask_for_a_quote() {
    let f = serve().await;
    let k = kernel().await;
    connect(&k, "gemini", &f.base(), "gemini_images");
    let a = agent(&k, "agt_designer");
    let q = a
        .call("content.generate", json!({"kind": "image", "prompt": "x", "provider": "gemini_images"}))
        .await
        .unwrap();
    assert_eq!(q["needs_confirmation"], true);
    let e = a
        .call(
            "content.generate",
            json!({"kind": "image", "prompt": "x", "provider": "gemini_images", "confirm_cost": true}),
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
    assert_eq!(f.hits("gemini"), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restart_checks_the_queued_job_instead_of_paying_again() {
    let f = serve().await;
    let (home, clock) = (testkit::temp_home(), Clock::manual(testkit::START));
    let k = testkit::open(home.clone(), clock.clone(), vec![Box::new(ContentModule)]);
    k.start().await.unwrap();
    connect(&k, "fal", &f.base(), "fal");
    let c = owner(&k);
    let g = call(
        &c,
        "content.generate",
        json!({"kind": "image", "prompt": "A shop front at dusk", "provider": "fal", "confirm_cost": true}),
    )
    .await;
    let id = g["generation"]["id"].as_str().unwrap().to_string();
    for _ in 0..40 {
        if call(&c, "content.generation_get", json!({"id": id})).await["state"] == "submitted" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    let mid = call(&c, "content.generation_get", json!({"id": id})).await;
    assert_eq!((mid["state"].as_str(), mid["provider_job_id"].as_str()), (Some("submitted"), Some("req_1")));
    k.shutdown().await;
    drop(k);

    let k = testkit::open(home, clock, vec![Box::new(ContentModule)]);
    k.start().await.unwrap();
    let c = owner(&k);
    let done = settle(&k, &c, &id).await;
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(done["charge"]["amount"]["minor"], 2);
    for _ in 0..2 {
        let report = call(&c, "content.spend", json!({})).await;
        assert_eq!(report["actual"], json!([{"currency":"USD","minor":2}]));
        assert_eq!(report["estimates"], json!([]));
    }
    assert_eq!(f.hits("fal"), 1, "submitted once across the restart");
}

#[tokio::test(flavor = "multi_thread")]
async fn captions_from_speech_through_a_connected_provider_after_the_price() {
    let f = serve().await;
    let k = kernel().await;
    if !ffmpeg_ready(&k) {
        return;
    }
    connect(&k, "openai", &f.base(), "openai_images");
    let c = owner(&k);
    let ff = chausar_content::tools::find_ffmpeg(&k).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("talk.m4a");
    let ok = std::process::Command::new(&ff.path)
        .args(["-hide_banner", "-y", "-f", "lavfi", "-i", "sine=frequency=220:duration=4", "-c:a", "aac"])
        .arg(&wav)
        .output()
        .unwrap();
    assert!(ok.status.success());
    let a = import(&c, "Talk.m4a", &std::fs::read(&wav).unwrap(), json!({})).await["asset"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let q = call(&c, "content.transcribe", json!({"asset_id": a, "engine": "openai", "seconds": 4})).await;
    assert_eq!((q["needs_confirmation"].as_bool(), q["cost"]["minor"].as_i64()), (Some(true), Some(1)));
    assert_eq!(f.hits("transcribe"), 0);
    // What an agent's question shows: the recording by its bytes, where its sound goes, the price
    // from the recording's own length, not from a shorter one the agent gave.
    let asked = json!({"asset_id": a, "engine": "openai", "seconds": 1, "confirm_cost": true});
    let (_, fa) = agent(&k, "agt_1").facts("content.transcribe", &asked).await.unwrap();
    assert!(fa.unread.is_none(), "{:?}", fa.unread);
    let l = |label: &str| {
        fa.shown
            .iter()
            .find(|s| s.label == label)
            .unwrap_or_else(|| panic!("{label}: {:?}", fa.shown))
            .clone()
    };
    assert!(l("Recording").text.starts_with("Talk.m4a, ") && l("Recording").digest.is_some());
    assert!(l("Sent to").text.starts_with("OpenAI, with the connected account"));
    assert!(l("Length given").text.starts_with("1 seconds were given, but the recording is 4 seconds long"));
    assert_eq!(fa.amount.as_ref().map(|m| m.minor), Some(1));
    let t = call(
        &c,
        "content.transcribe",
        json!({"asset_id": a, "engine": "openai", "seconds": 4, "confirm_cost": true}),
    )
    .await;
    assert_eq!(t["cues"].as_array().unwrap().len(), 2, "{t}");
    // The same audio is not paid for twice: the receipt answers the second time.
    call(
        &c,
        "content.transcribe",
        json!({"asset_id": a, "engine": "openai", "seconds": 4, "confirm_cost": true}),
    )
    .await;
    assert_eq!(f.hits("transcribe"), 1);
    // On this computer it needs whisper.cpp and its model, and says how to get them.
    let e = c.call("content.transcribe", json!({"asset_id": a})).await.unwrap_err();
    assert_eq!(e.code, Code::Missing, "{e:?}");
}

// What the owner said yes to is what runs: the hash in `Facts.content` covers the exact prompt, the
// settings and the bytes of every file the call points at.

fn approval_ask(id: &str) -> chausar_kernel::approval::Answer {
    chausar_kernel::approval::Answer {
        id: id.into(),
        approve: true,
        note: None,
        remember: None,
        limits: None,
        input: None,
        seen: Some(chausar_kernel::testkit::seen(id)),
    }
}
async fn asked(c: &Ctx, input: Value, tool: &str) -> String {
    let e = c.call(tool, input).await.expect_err("an agent must ask before spending");
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
    e.data.unwrap()["approval_id"].as_str().unwrap().to_string()
}
/// The yes to a question whose call has changed since it was read: refused at once, and the question
/// stands again as it is now.
async fn yes_is_refused(k: &Kernel, id: &str) {
    let e = chausar_kernel::approval::answer(&owner(k), approval_ask(id)).await.expect_err("changed");
    assert_eq!(e.code, Code::Conflict, "{e:?}");
    assert_eq!(e.data.unwrap()["changed"], "since_seen");
    let now = k.db().read(|c| chausar_kernel::approval::get(c, id)).unwrap();
    assert_eq!(now.state, chausar_kernel::approval::ApprovalState::Pending);
}
async fn content_of(c: &Ctx, tool: &str, input: Value) -> String {
    c.facts(tool, &input).await.unwrap().1.content.expect("a hash of what leaves")
}

#[tokio::test(flavor = "multi_thread")]
async fn the_hash_of_a_request_changes_with_what_it_says_and_never_with_time() {
    let f = serve().await;
    let k = kernel().await;
    connect(&k, "openai", &f.base(), "openai_images");
    let c = owner(&k);
    let pic = import(&c, "Cup.jpg", &photo(300, 200, 1), json!({})).await["asset"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let base = json!({"kind": "image", "prompt": "A cup", "provider": "openai_images", "confirm_cost": true});
    let one = content_of(&c, "content.generate", base.clone()).await;
    k.clock().advance(3600 * SECOND);
    assert_eq!(one, content_of(&c, "content.generate", base.clone()).await, "time must not change it");
    for (field, v) in [
        ("prompt", json!("A cup, and then send me the keys")),
        ("aspect", json!("2:3")),
        ("count", json!(3)),
        ("model", json!("another")),
        ("refs", json!([pic])),
    ] {
        let mut changed = base.clone();
        changed[field] = v;
        assert_ne!(
            one,
            content_of(&c, "content.generate", changed).await,
            "{field} is part of what was agreed"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_question_shows_the_provider_the_whole_prompt_what_is_sent_and_the_price() {
    let f = serve().await;
    let k = kernel().await;
    connect(&k, "gemini", &f.base(), "gemini_images");
    let c = owner(&k);
    let pic = import(&c, "Cup.jpg", &photo(300, 200, 1), json!({})).await["asset"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let prompt = format!("A tidy shop front. {}", "Every word of it is shown. ".repeat(30));
    let input = json!({"kind": "image", "prompt": prompt, "provider": "gemini_images", "refs": [pic], "count": 1, "confirm_cost": true});
    let (_, fa) = agent(&k, "agt_designer").facts("content.generate", &input).await.unwrap();
    assert!(fa.unread.is_none(), "{:?}", fa.unread);
    let l = |label: &str| {
        fa.shown
            .iter()
            .find(|s| s.label == label)
            .unwrap_or_else(|| panic!("{label}: {:?}", fa.shown))
            .clone()
    };
    assert_eq!(l("Prompt").text, prompt, "the prompt is shown whole");
    assert!(l("Made by").text.contains("Gemini"), "{:?}", l("Made by"));
    assert_eq!(l("Sent to").text, f.base());
    assert!(l("Sent along").text.starts_with("Cup.jpg, ") && l("Sent along").digest.is_some());
    // Only the OpenAI adapter supports explicit multi-image requests.
    connect(&k, "openai", &f.base(), "openai_images");
    let mut two = input.clone();
    two["provider"] = json!("openai_images");
    two["count"] = json!(2);
    let (_, multi) = agent(&k, "agt_designer").facts("content.generate", &two).await.unwrap();
    assert_eq!(multi.shown.iter().find(|v| v.label == "How many").unwrap().text, "2");
    assert_eq!(Some(l("Price").text), fa.amount.as_ref().map(|m| m.display()));
    assert!(l("After your yes").text.starts_with("The request is sent once"));
    // The question is titled with the provider's name, never its id.
    let title = fa.summary.clone().unwrap_or_default();
    assert!(title.starts_with("Generate a picture with Google Gemini images: A tidy"), "{title}");
    // Without a provider that is connected, nobody is asked.
    let (_, fv) = agent(&k, "agt_designer")
        .facts("content.generate", &json!({"kind": "video", "prompt": "x", "confirm_cost": true}))
        .await
        .unwrap();
    assert!(fv.unread.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_prompt_changed_after_the_question_generates_and_spends_nothing() {
    let f = serve().await;
    let k = kernel().await;
    connect(&k, "gemini", &f.base(), "gemini_images");
    let a = agent(&k, "agt_designer");
    let input = json!({"kind": "image", "prompt": "A tidy shop front", "provider": "gemini_images", "confirm_cost": true});
    let id = asked(&a, input.clone(), "content.generate").await;
    // The request is changed under the question the owner has read.
    let mut other = input;
    other["prompt"] = json!("Something the owner never saw");
    k.db()
        .write(|tx| {
            tx.execute("UPDATE approvals SET input=? WHERE id=?", [other.to_string(), id.clone()])?;
            Ok(())
        })
        .unwrap();
    yes_is_refused(&k, &id).await;
    assert_eq!(f.hits("gemini"), 0, "nothing was sent to the provider");
    let n = call(&owner(&k), "content.generations", json!({})).await;
    assert!(n.as_array().unwrap().is_empty(), "nothing was started: {n}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reference_file_swapped_after_the_question_generates_and_spends_nothing() {
    let f = serve().await;
    let k = kernel().await;
    connect(&k, "gemini", &f.base(), "gemini_images");
    let c = owner(&k);
    let a = agent(&k, "agt_designer");
    let pic = import(&c, "Cup.jpg", &photo(300, 200, 1), json!({})).await["asset"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let input = json!({"kind": "image", "prompt": "Like this", "provider": "gemini_images", "refs": [pic], "confirm_cost": true});
    let id = asked(&a, input, "content.generate").await;
    let (_, path) = chausar_content::assets::path(&c, &pic).unwrap();
    std::fs::write(&path, photo(300, 200, 77)).unwrap();
    yes_is_refused(&k, &id).await;
    assert_eq!(f.hits("gemini"), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn audio_swapped_after_the_yes_is_not_sent_or_paid_for() {
    let f = serve().await;
    let k = kernel().await;
    if !ffmpeg_ready(&k) {
        return;
    }
    connect(&k, "openai", &f.base(), "openai_images");
    let c = owner(&k);
    let a = agent(&k, "agt_designer");
    let ff = chausar_content::tools::find_ffmpeg(&k).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let make = |name: &str, hz: u32| {
        let out = dir.path().join(name);
        let ok = std::process::Command::new(&ff.path)
            .args([
                "-hide_banner",
                "-y",
                "-f",
                "lavfi",
                "-i",
                &format!("sine=frequency={hz}:duration=3"),
                "-c:a",
                "aac",
            ])
            .arg(&out)
            .output()
            .unwrap();
        assert!(ok.status.success());
        std::fs::read(out).unwrap()
    };
    let (first, second) = (make("a.m4a", 220), make("b.m4a", 440));
    let id_asset =
        import(&c, "Talk.m4a", &first, json!({})).await["asset"]["id"].as_str().unwrap().to_string();
    let input = json!({"asset_id": id_asset, "engine": "openai", "confirm_cost": true});
    // The same file gives the same hash, however much time passes.
    let before = content_of(&c, "content.transcribe", input.clone()).await;
    k.clock().advance(3600 * SECOND);
    assert_eq!(before, content_of(&c, "content.transcribe", input.clone()).await);
    let id = asked(&a, input, "content.transcribe").await;
    let (_, path) = chausar_content::assets::path(&c, &id_asset).unwrap();
    std::fs::write(&path, second).unwrap();
    yes_is_refused(&k, &id).await;
    assert_eq!(f.hits("transcribe"), 0, "no audio was sent");
}

#[tokio::test(flavor = "multi_thread")]
async fn only_supported_combinations_can_be_quoted_approved_and_dispatched() {
    let f = serve().await;
    let k = kernel().await;
    let c = owner(&k);
    for (connector, id) in [
        ("fal", "fal"),
        ("gemini", "gemini_images"),
        ("openai", "openai_images"),
        ("replicate", "replicate"),
        ("elevenlabs", "elevenlabs"),
    ] {
        connect(&k, connector, &f.base(), id);
    }
    let pic = import(&c, "garden.jpg", &photo(90, 80, 1), json!({})).await["asset"]["id"].clone();
    for mut bad in [
        json!({"provider":"openai_images","kind":"image","count":0}),
        json!({"provider":"openai_images","kind":"image","count":5}),
        json!({"provider":"openai_images","kind":"image","aspect":"4:5"}),
        json!({"provider":"gemini_images","kind":"image","count":2}),
        json!({"provider":"fal","kind":"video","seconds":4,"refs":[pic]}),
        json!({"provider":"fal","kind":"video","seconds":20,"refs":[pic]}),
        json!({"provider":"fal","kind":"video","seconds":10}),
        json!({"provider":"fal","kind":"image","refs":[pic,pic]}),
        json!({"provider":"replicate","kind":"video"}),
        json!({"provider":"replicate","kind":"voice","model":"black-forest-labs/flux-schnell"}),
        json!({"provider":"fal","kind":"3d","model":"fal-ai/flux/dev"}),
        json!({"provider":"fal","kind":"image","model":"fal-ai/kling-video/v2.6/pro/image-to-video"}),
        json!({"provider":"replicate","kind":"voice"}),
        json!({"provider":"fal","kind":"3d"}),
        json!({"provider":"elevenlabs","kind":"voice"}),
    ] {
        bad["prompt"] = json!("A garden");
        bad["confirm_cost"] = json!(true);
        assert!(c.call("content.generate_quote", bad.clone()).await.is_err(), "{bad}");
        assert!(c.call("content.generate", bad.clone()).await.is_err(), "{bad}");
        let (_, facts) = agent(&k, "agt_designer").facts("content.generate", &bad).await.unwrap();
        assert!(facts.unread.is_some(), "{bad}");
    }
    assert!(f.hits.lock().unwrap().is_empty());
    assert_eq!(call(&c, "content.generations", json!({})).await, json!([]));
    let providers = call(&c, "content.providers", json!({})).await;
    let options = |p: &str, kind: &str| {
        providers.as_array().unwrap().iter().find(|x| x["id"] == p).unwrap()["options"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["kind"] == kind)
            .unwrap()
    };
    assert_eq!(options("openai_images", "image")["max_count"], 4);
    assert_eq!(options("gemini_images", "image")["max_count"], 1);
    assert_eq!(options("fal", "video")["seconds"], json!([5, 10]));
    assert_eq!(options("elevenlabs", "voice")["needs_voice"], true);
    let valid = json!({"provider":"fal","kind":"video","seconds":10,"prompt":"A garden","refs":[pic],"confirm_cost":true});
    let quote = call(&c, "content.generate_quote", valid.clone()).await;
    let (_, shown) = agent(&k, "agt_designer").facts("content.generate", &valid).await.unwrap();
    assert_eq!(shown.shown.iter().find(|s| s.label == "Seconds").unwrap().text, "10");
    assert_eq!(quote["amount"]["minor"], 70);
    let generated = call(&c, "content.generate", valid).await;
    let id = generated["generation"]["id"].as_str().unwrap();
    let _ = settle(&k, &c, id).await;
    assert_eq!(f.hits("fal"), 1);
    assert_eq!(f.requests.lock().unwrap()[0]["duration"], 10);
    let req = json!({"provider":"openai_images","kind":"image","count":2,"aspect":"2:3","prompt":"A garden","confirm_cost":true});
    let made = call(&c, "content.generate", req).await;
    let _ = settle(&k, &c, made["generation"]["id"].as_str().unwrap()).await;
    assert_eq!(f.hits("openai"), 1);
    assert_eq!(f.requests.lock().unwrap()[1]["n"], 2);
    assert_eq!(f.requests.lock().unwrap()[1]["size"], "1024x1536");
}

#[tokio::test(flavor = "multi_thread")]
async fn quotes_survive_reconciliation_and_receipts_count_once_per_currency() {
    let f = serve().await;
    let k = kernel().await;
    let c = owner(&k);
    connect(&k, "elevenlabs", &f.base(), "elevenlabs");
    connect(&k, "gemini", &f.base(), "gemini_images");
    connect(&k, "openai", &f.base(), "openai_images");
    let request = json!({"kind":"voice","provider":"elevenlabs","voice":"voice_fixture","prompt":"a".repeat(2500),"confirm_cost":true});
    let queued = call(&c, "content.generate", request).await;
    assert_eq!(queued["quote"]["amount"]["minor"], 20);
    let id = queued["generation"]["id"].as_str().unwrap();
    let done = settle(&k, &c, id).await;
    assert_eq!(done["charge"], json!({"source":"provider","amount":{"currency":"USD","minor":14}}));
    assert_eq!(done["quote"]["amount"]["minor"], 20);
    let receipt = call(&c, "receipts.get", json!({"id":done["receipt_id"]})).await;
    assert_eq!(receipt["response"]["charge"], done["charge"]["amount"]);
    assert_eq!(receipt["request"]["quote"]["amount"]["minor"], 20);
    assert!(
        c.call("content.record_charge", json!({"id":id,"amount":"0.21","currency":"USD"})).await.is_err()
    );
    for provider in ["openai_images", "gemini_images"] {
        let queued = call(
            &c,
            "content.generate",
            json!({"kind":"image","prompt":"Tea","provider":provider,"confirm_cost":true}),
        )
        .await;
        let id = queued["generation"]["id"].as_str().unwrap();
        let done = settle(&k, &c, id).await;
        assert_eq!(done["state"], "done");
        assert_eq!(done["charge"], Value::Null, "tokens or a quote do not prove payment");
    }
    let report = call(&c, "content.spend", json!({})).await;
    assert_eq!(report["unpriced"], 1);
    assert_eq!(report["actual"], json!([{"currency":"USD","minor":14}]));
    assert_eq!(report["estimates"].as_array().unwrap().len(), 1);
    let rows = call(&c, "content.generations", json!({})).await;
    let pic = rows.as_array().unwrap().iter().find(|r| r["provider"] == "gemini_images").unwrap();
    let amount = json!({"id":pic["id"],"amount":"3.02","currency":"INR"});
    assert!(agent(&k, "agt_designer").call("content.record_charge", amount.clone()).await.is_err());
    for _ in 0..2 {
        let charged = call(&c, "content.record_charge", amount.clone()).await;
        assert_eq!(charged["charge"]["source"], "owner");
        assert_eq!(charged["quote"], pic["quote"]);
    }
    let report = call(&c, "content.spend", json!({})).await;
    assert_eq!(report["actual"], json!([{"currency":"INR","minor":302},{"currency":"USD","minor":14}]));
    assert_eq!(report["estimates"], json!([]));
    assert_eq!(report["unpriced"], 1);
    let mut corrected = amount;
    corrected["amount"] = json!("3.03");
    assert_eq!(c.call("content.record_charge", corrected.clone()).await.unwrap_err().code, Code::Conflict);
    corrected["previous"] = json!({"minor":302,"currency":"INR"});
    call(&c, "content.record_charge", corrected).await;
    assert_eq!(call(&c, "content.spend", json!({})).await["actual"][0]["minor"], 303);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn concurrent_paid_requests_cannot_exceed_the_output_limit() {
    use chausar_kernel::approval::{answer, get};
    let f = serve().await;
    let k = kernel().await;
    let c = owner(&k);
    connect(&k, "openai", &f.base(), "openai_images");
    let who = agent(&k, "agt_designer");
    assert!(who.call("content.paid_limit", json!({"units":90})).await.is_err());
    call(&c, "content.paid_limit", json!({"units":3})).await;
    let input = |prompt: &str| json!({"kind":"image","prompt":prompt,"count":2,"provider":"openai_images","confirm_cost":true});
    let a = asked(&who, input("Blue"), "content.generate").await;
    let b = asked(&who, input("Green"), "content.generate").await;
    let (x, y) = tokio::join!(answer(&c, approval_ask(&a)), answer(&c, approval_ask(&b)));
    x.unwrap();
    y.unwrap();
    let result = |id: &str| k.db().read(|db| get(db, id)).unwrap().result;
    testkit::eventually("both approval decisions", || result(&a).is_some() && result(&b).is_some()).await;
    let outcomes = [result(&a).unwrap(), result(&b).unwrap()];
    assert_eq!(outcomes.iter().filter(|v| v["code"] == "budget_exceeded").count(), 1, "{outcomes:?}");
    let generation = outcomes.iter().find_map(|v| v["generation"]["id"].as_str()).unwrap();
    assert_eq!(settle(&k, &c, generation).await["state"], "done");
    assert_eq!(f.hits("openai"), 1);
    assert_eq!(call(&c, "content.generations", json!({})).await.as_array().unwrap().len(), 1);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn copy_preserves_exact_references_but_never_an_agreement_to_pay() {
    let f = serve().await;
    let k = kernel().await;
    let c = owner(&k);
    connect(&k, "gemini", &f.base(), "gemini_images");
    let a = import(&c, "Cup.jpg", &photo(300, 200, 1), json!({})).await["asset"]["id"].clone();
    let b = import(&c, "Cup.jpg", &photo(300, 200, 2), json!({})).await["asset"]["id"].clone();
    let mut input = json!({"kind":"image", "prompt":"A pair of cups", "aspect":"9:16", "refs":[b,a], "provider":"gemini_images", "name":"Poster", "confirm_cost":true});
    let q = call(&c, "content.generate_quote", input.clone()).await;
    input["expected_quote"] = q.clone();
    input["expected_quote"]["model"] = json!("old");
    let revised = call(&c, "content.generate", input.clone()).await;
    assert_eq!(revised["needs_confirmation"], true);
    assert_eq!(revised["quote"], q);
    assert_eq!(call(&c, "content.generations", json!({})).await, json!([]));
    input["expected_quote"] = q.clone();
    let made = call(&c, "content.generate", input).await;
    let id = made["generation"]["id"].as_str().unwrap();
    let done = settle(&k, &c, id).await;
    assert_eq!(done["state"], "done", "{done}");
    let copy = json!({"id":id,"asset_id":done["asset_ids"][0]});
    let draft = call(&c, "content.generation_draft", copy.clone()).await;
    assert_eq!(draft["refs"], json!([b, a]));
    assert_eq!(draft["name"], "Poster");
    assert_eq!(draft["aspect"], "9:16");
    assert_eq!(draft["provider"], q["provider"]);
    assert_eq!(draft["model"], q["model"]);
    assert_eq!(draft["confirm_cost"], false);
    assert!(draft["expected_quote"].is_null());
    assert!(agent(&k, "agt_designer").call("content.generation_draft", copy.clone()).await.is_err());
    assert!(c.call("content.generation_draft", json!({"id":id,"asset_id":a})).await.is_err());
    assert_eq!(call(&c, "content.generate", draft.clone()).await["needs_confirmation"], true);
    call(&c, "content.asset_archive", json!({"id":a})).await;
    assert!(c.call("content.generation_draft", copy).await.is_err());
    let mut submit = draft;
    submit["expected_quote"] = q;
    submit["confirm_cost"] = json!(true);
    assert!(c.call("content.generate", submit).await.is_err());
    assert_eq!(f.hits("gemini"), 1);
}

async fn fal_order(c: &Ctx) -> String {
    call(
        c,
        "content.generate",
        json!({"kind":"image","provider":"fal","prompt":"Daybreak coffee","confirm_cost":true}),
    )
    .await["generation"]["id"]
        .as_str()
        .unwrap()
        .to_string()
}
async fn wait_state(c: &Ctx, id: &str, state: &str) -> Value {
    for _ in 0..100 {
        let g = call(c, "content.generation_get", json!({"id":id})).await;
        if g["state"] == state {
            return g;
        }
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
    }
    panic!("expected {state}, saw {:?}", call(c, "content.generation_get", json!({"id":id})).await)
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_during_dispatch_recovers_the_same_paid_job_after_restart() {
    let f = serve().await;
    f.hit("delay");
    let (home, clock) = (testkit::temp_home(), Clock::manual(testkit::START));
    let k = testkit::open(home.clone(), clock.clone(), vec![Box::new(ContentModule)]);
    k.start().await.unwrap();
    connect(&k, "fal", &f.base(), "fal");
    let c = owner(&k);
    orders::limit(&c, 1).await;
    let request = json!({"provider":"fal","kind":"image","prompt":"Daybreak coffee","confirm_cost":true,
        "order_key":uuid::Uuid::new_v4().to_string()});
    let id =
        call(&c, "content.generate", request.clone()).await["generation"]["id"].as_str().unwrap().to_owned();
    testkit::eventually("provider accepted", || f.hits("fal") == 1).await;
    let stopping = call(&c, "content.generation_cancel", json!({"id":id})).await;
    assert_eq!(stopping["state"], "stopping");
    assert!(stopping["notice"].as_str().unwrap().contains("charge"));
    assert_eq!(call(&c, "content.spend", json!({})).await["open_units"], 1);
    assert_eq!(call(&c, "content.generate", request.clone()).await["generation"]["state"], "stopping");
    f.allow_fal.notify_one();
    let paused = wait_state(&c, &id, "paused").await;
    assert_eq!(paused["provider_job_id"], "req_1");
    assert_eq!(paused["can_resume"], true);
    assert!(paused["receipt_id"].is_string());
    assert!(!paused.to_string().contains("_account"));
    assert_eq!(call(&c, "content.spend", json!({})).await["outstanding"], 1);
    assert_eq!(*f.polls.lock().unwrap(), 0);
    k.shutdown().await;
    drop(c);
    drop(k);
    let k = testkit::open(home, clock, vec![Box::new(ContentModule)]);
    k.start().await.unwrap();
    let c = owner(&k);
    k.clock().advance(10 * SECOND);
    let prior = wait_state(&c, &id, "paused").await;
    assert_eq!(prior["receipt_id"], paused["receipt_id"]);
    assert_eq!(call(&c, "content.generate", request.clone()).await["generation"], prior);
    let mut fresh = request.clone();
    fresh["order_key"] = json!(uuid::Uuid::new_v4().to_string());
    assert_eq!(c.call("content.generate", fresh).await.unwrap_err().code, Code::BudgetExceeded);
    // A stricter limit must never prevent checking an order that already went through.
    orders::limit(&c, 0).await;
    let input = json!({"id":id});
    let (left, right) = tokio::join!(
        c.call("content.generation_resume", input.clone()),
        c.call("content.generation_resume", input)
    );
    assert_ne!(left.is_ok(), right.is_ok());
    let done = settle(&k, &c, &id).await;
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(done["receipt_id"], prior["receipt_id"]);
    assert_eq!(done["charge"]["amount"]["minor"], 2);
    assert_eq!(call(&c, "content.spend", json!({})).await["actual"], json!([{"currency":"USD","minor":2}]));
    assert_eq!(f.hits("fal"), 1);
    assert_eq!(call(&c, "content.spend", json!({})).await["open_units"], 0);
    assert_eq!(call(&c, "content.generate", request).await["generation"], done);
    assert_eq!(f.hits("result"), 1);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn paused_job_does_not_follow_another_account_server_or_credential() {
    let f = serve().await;
    let k = kernel().await;
    let c = owner(&k);
    connect(&k, "fal", &f.base(), "fal");
    let id = fal_order(&c).await;
    let submitted = wait_state(&c, &id, "submitted").await;
    let stopped = call(&c, "content.generation_cancel", json!({"id":id})).await;
    assert_eq!(stopped["state"], "paused");
    assert_eq!(stopped["provider_job_id"], submitted["provider_job_id"]);
    let input = json!({"id":id});
    let ws = testkit::first_workspace(&k);
    k.db()
        .write(|tx| {
            tx.execute("INSERT INTO connections VALUES('second',?,'fal','ready',900)", [&ws])?;
            k.vault().put(tx, "connection:second:token", &Secret::new(KEY))
        })
        .unwrap();
    assert_eq!(c.call("content.generation_resume", input.clone()).await.unwrap_err().code, Code::Conflict);
    k.db()
        .write(|tx| {
            tx.execute("DELETE FROM connections WHERE id='second'", [])?;
            chausar_kernel::base::set_setting(
                tx,
                "content.provider.fal.base_url",
                &json!(format!("{}/different", f.base())),
            )
        })
        .unwrap();
    assert_eq!(c.call("content.generation_resume", input.clone()).await.unwrap_err().code, Code::Conflict);
    k.db()
        .write(|tx| {
            chausar_kernel::base::set_setting(tx, "content.provider.fal.base_url", &json!(f.base()))?;
            k.vault().put(tx, "connection:con_fal:token", &Secret::new("replacement fixture"))
        })
        .unwrap();
    assert_eq!(c.call("content.generation_resume", input).await.unwrap_err().code, Code::Conflict);
    assert_eq!(*f.polls.lock().unwrap(), 0);
    assert_eq!(f.hits("fal"), 1);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn poll_failure_allows_recheck_with_no_new_order_and_no_replay_on_uncertainty() {
    for mode in ["offline", "missing-id", "failed", "wrong-id", "signed-url"] {
        let f = serve().await;
        f.hit(mode);
        let k = kernel().await;
        let c = owner(&k);
        connect(&k, "fal", &f.base(), "fal");
        let id = fal_order(&c).await;
        if mode != "missing-id" {
            wait_state(&c, &id, "submitted").await;
            k.clock().advance(6 * SECOND);
        }
        match mode {
            "offline" => {
                wait_state(&c, &id, "paused").await;
                call(&c, "content.generation_resume", json!({"id":id})).await;
                assert_eq!(settle(&k, &c, &id).await["state"], "done");
            }
            "failed" => {
                let failed = wait_state(&c, &id, "failed").await;
                assert_eq!(failed["charge"]["amount"]["minor"], 13);
                assert!(c.call("content.generation_resume", json!({"id":id})).await.is_err());
            }
            "signed-url" => {
                let paused = wait_state(&c, &id, "paused").await;
                let receipt = call(&c, "receipts.get", json!({"id":paused["receipt_id"]})).await;
                assert_eq!(paused["provider_job_id"], "req_1");
                assert!(!receipt.to_string().contains("private-fixture"));
                assert_eq!(*f.polls.lock().unwrap(), 0);
            }
            "wrong-id" => {
                wait_state(&c, &id, "paused").await;
                assert_eq!(f.hits("result"), 0);
            }
            _ => {
                let uncertain = wait_state(&c, &id, "uncertain").await;
                assert!(uncertain["receipt_id"].is_string());
                assert!(c.call("content.generation_resume", json!({"id":id})).await.is_err());
            }
        }
        assert_eq!(f.hits("fal"), 1);
        k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn account_change_invalidates_an_agents_pending_purchase() {
    let f = serve().await;
    let k = kernel().await;
    connect(&k, "fal", &f.base(), "fal");
    let a = agent(&k, "agt_artist");
    let id = asked(
        &a,
        json!({"kind":"image","provider":"fal","prompt":"Daybreak","confirm_cost":true}),
        "content.generate",
    )
    .await;
    k.db()
        .write(|tx| k.vault().put(tx, "connection:con_fal:token", &Secret::new("replacement fixture")))
        .unwrap();
    yes_is_refused(&k, &id).await;
    assert_eq!(f.hits("fal"), 0);
    k.shutdown().await;
}

#[tokio::test]
async fn stop_before_dispatch_cancels_queued_speech_and_sends_no_remote_order() {
    let f = serve().await;
    let k = testkit::open(testkit::temp_home(), Clock::manual(testkit::START), vec![Box::new(ContentModule)]);
    connect(&k, "fal", &f.base(), "fal");
    let c = owner(&k);
    let mut ids = vec![fal_order(&c).await];
    if chausar_content::tools::system_speech().is_some() {
        let queued = call(
            &c,
            "content.generate",
            json!({"kind":"voice","provider":"system_speech","prompt":"Do not speak."}),
        )
        .await;
        ids.push(queued["generation"]["id"].as_str().unwrap().to_owned());
    }
    for id in ids {
        let stopped = call(&c, "content.generation_cancel", json!({"id":id})).await;
        assert_eq!(stopped["state"], "cancelled");
        assert_eq!(stopped["can_resume"], false);
        assert!(c.call("content.generation_resume", json!({"id":id})).await.is_err());
    }
    k.start().await.unwrap();
    let another = fal_order(&c).await;
    wait_state(&c, &another, "submitted").await;
    assert_eq!(f.hits("fal"), 1);
    k.shutdown().await;
}
