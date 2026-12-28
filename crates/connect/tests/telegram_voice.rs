//! Telegram voice notes against a local Bot API fixture, with stand-ins for the converter and the
//! recognizer: the owner's yes, the kept original, one announcement, retry and the time budget.

mod common;

use axum::extract::{Path, State};
use axum::routing::{get, post};
use base64::{Engine, engine::general_purpose::STANDARD};
use chausar_kernel::{Code, Ctx, Effect, Error, Kernel, Module, Op, Setup, testkit};
use common::*;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

const TOKEN: &str = "123456:test-token";
const OGG: &[u8] = b"OggS synthetic voice note";

#[derive(Default)]
struct Bot {
    updates: Mutex<Vec<Value>>,
    looked_up: AtomicUsize,
    downloaded: AtomicUsize,
}

async fn method(
    State(b): State<Arc<Bot>>,
    Path((_, m)): Path<(String, String)>,
    body: axum::Json<Value>,
) -> axum::Json<Value> {
    let result = match m.as_str() {
        "getMe" => json!({ "id": 42, "is_bot": true, "first_name": "Shop bot", "username": "shop_bot" }),
        "getUpdates" => {
            let offset = body["offset"].as_i64().unwrap_or(0);
            let all = b.updates.lock().unwrap().clone();
            Value::Array(all.into_iter().filter(|u| u["update_id"].as_i64().unwrap() >= offset).collect())
        }
        "getFile" => {
            b.looked_up.fetch_add(1, SeqCst);
            json!({ "file_id": body["file_id"], "file_size": OGG.len(), "file_path": "voice/file_1.oga" })
        }
        _ => Value::Null,
    };
    axum::Json(json!({ "ok": true, "result": result }))
}

async fn bytes(State(b): State<Arc<Bot>>, Path((bot, path)): Path<(String, String)>) -> Vec<u8> {
    assert_eq!(bot, format!("bot{TOKEN}"));
    assert_eq!(path, "voice/file_1.oga");
    b.downloaded.fetch_add(1, SeqCst);
    OGG.to_vec()
}

enum Say {
    Words(&'static str),
    Fail(Code),
    Hang,
}

/// Stand-ins for `voice.decode_local` and `voice.hear_local`.
#[derive(Default, Clone)]
struct Voice {
    plan: Arc<Mutex<VecDeque<Say>>>,
    heard: Arc<AtomicUsize>,
}
impl Module for Voice {
    fn name(&self) -> &'static str {
        "voice_stub"
    }
    fn register(&self, s: &mut Setup) {
        s.ops.add(
            Op::new(Effect::Write, "voice.decode_local", "Stub decode"),
            |_: Ctx, i: Value| async move {
                assert_eq!(STANDARD.decode(i["audio"].as_str().unwrap()).unwrap(), OGG);
                Ok::<Value, Error>(json!({ "audio": STANDARD.encode(b"RIFF\0\0\0\0WAVE") }))
            },
        );
        let me = self.clone();
        s.ops.add(Op::new(Effect::Write, "voice.hear_local", "Stub hear"), move |_: Ctx, i: Value| {
            let me = me.clone();
            async move {
                assert!(STANDARD.decode(i["audio"].as_str().unwrap()).unwrap().starts_with(b"RIFF"));
                me.heard.fetch_add(1, SeqCst);
                let next = me.plan.lock().unwrap().pop_front();
                match next {
                    Some(Say::Words(w)) => {
                        Ok::<Value, Error>(json!({ "text": w, "listen": "this_computer" }))
                    }
                    Some(Say::Fail(code)) => Err(Error::new(code, "The stand-in could not hear it.")),
                    Some(Say::Hang) | None => std::future::pending().await,
                }
            }
        });
    }
}

fn voice(update: i64, chat: i64) -> Value {
    json!({ "update_id": update, "message": {
        "message_id": update, "date": 1_767_587_400,
        "chat": { "id": chat, "type": "private" },
        "from": { "id": chat, "first_name": "Asha" },
        "voice": { "file_id": "file-1", "file_unique_id": "u1", "duration": 4, "mime_type": "audio/ogg", "file_size": OGG.len() },
    }})
}

struct World {
    k: Kernel,
    bot: Arc<Bot>,
    stub: Voice,
    connection: String,
}

async fn world(consent: bool, plan: Vec<Say>, extra: Value) -> World {
    let stub = Voice::default();
    stub.plan.lock().unwrap().extend(plan);
    let k = testkit::kernel(vec![
        Box::new(chausar_connect::Connect::default()) as Box<dyn Module>,
        Box::new(stub.clone()),
    ])
    .await;
    let bot = Arc::new(Bot::default());
    let url = serve(
        axum::Router::new()
            .route("/{bot}/{method}", post(method))
            .route("/file/{bot}/{*path}", get(bytes))
            .with_state(bot.clone()),
    )
    .await;
    let mut config =
        json!({ "base_url": url, "long_poll_seconds": 0, "poll_seconds": 5, "timeout_seconds": 2 });
    for (key, value) in extra.as_object().into_iter().flatten() {
        config[key] = value.clone();
    }
    let ctx = testkit::owner(&k);
    let connection = connect(&ctx, "telegram", json!({ "token": TOKEN }), config).await;
    if consent {
        ctx.call("inbox.voice_notes_set", json!({ "connection_id": connection, "write_down": true }))
            .await
            .unwrap();
    }
    World { k, bot, stub, connection }
}

fn events(k: &Kernel, kind: &str) -> Vec<Value> {
    k.db()
        .read(|c| {
            let mut q = c.prepare("SELECT data FROM events WHERE topic='inbox' AND kind=? ORDER BY seq")?;
            let rows: Vec<String> = q.query_map([kind], |r| r.get(0))?.collect::<Result<_, _>>()?;
            Ok(rows.iter().map(|r| serde_json::from_str(r).unwrap()).collect())
        })
        .unwrap()
}

async fn message(k: &Kernel, id: &str) -> Value {
    let ctx = testkit::owner(k);
    let threads = ctx.call("inbox.threads", json!({})).await.unwrap();
    let view = ctx.call("inbox.thread", json!({ "id": threads[0]["id"] })).await.unwrap();
    view["messages"].as_array().unwrap().iter().find(|m| m["id"] == id).unwrap().clone()
}

/// Send one voice note and wait until it has been announced.
async fn arrive(w: &World) -> String {
    // Telegram may give the same update twice.
    w.bot.updates.lock().unwrap().extend([voice(1, 555), voice(1, 555)]);
    advance_until(&w.k, "announcement", || !events(&w.k, "received").is_empty()).await;
    events(&w.k, "received")[0]["message_id"].as_str().unwrap().to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn written_down_once_with_the_original_kept() {
    let w = world(true, vec![Say::Words("Please send the price list")], json!({})).await;
    let id = arrive(&w).await;
    let m = message(&w.k, &id).await;
    assert_eq!(m["text"], "Please send the price list");
    assert_eq!(m["meta"]["voice_note"]["state"], "written_down", "{m}");
    assert_eq!(m["meta"]["voice_note"]["by"], "this_computer");
    assert_eq!(m["attachments"][0]["name"], "voice-note.ogg");
    let heard = events(&w.k, "received");
    assert_eq!(heard.len(), 1);
    assert_eq!(heard[0]["preview"], "Please send the price list");
    assert_eq!(heard[0]["has_files"], true);
    assert_eq!(heard[0]["untrusted"], true);
    assert_eq!(w.stub.heard.load(SeqCst), 1);
    assert_eq!(w.bot.downloaded.load(SeqCst), 1);
    let file = testkit::owner(&w.k).call("inbox.voice_note_audio", json!({ "id": id })).await.unwrap();
    assert_eq!(STANDARD.decode(file["base64"].as_str().unwrap()).unwrap(), OGG);
    assert!(!in_db(&w.k, "file/bot123456"), "no address with the token is kept");
    w.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn without_the_owners_yes_nothing_is_fetched_or_heard() {
    let w = world(false, vec![], json!({})).await;
    let agent = testkit::agent(&w.k, "agt_helper");
    let ask = json!({ "connection_id": w.connection, "write_down": true });
    assert!(agent.call("inbox.voice_notes_set", ask).await.is_err());
    let id = arrive(&w).await;
    let m = message(&w.k, &id).await;
    assert_eq!(m["attachments"][0]["name"], "voice-note.ogg");
    assert!(m["meta"]["voice_note"].is_null(), "{m}");
    assert_eq!(w.bot.looked_up.load(SeqCst), 0);
    assert_eq!(w.stub.heard.load(SeqCst), 0);
    w.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failure_leaves_the_file_and_the_owner_can_try_again() {
    let w = world(true, vec![Say::Fail(Code::InvalidInput), Say::Words("Tuesday works")], json!({})).await;
    let id = arrive(&w).await;
    let m = message(&w.k, &id).await;
    assert_eq!(m["text"], "");
    assert_eq!(m["meta"]["voice_note"]["state"], "file_only", "{m}");
    assert_eq!(m["meta"]["voice_note"]["reason"], "failed");
    let ctx = testkit::owner(&w.k);
    let file = ctx.call("inbox.voice_note_audio", json!({ "id": id })).await.unwrap();
    assert_eq!(STANDARD.decode(file["base64"].as_str().unwrap()).unwrap(), OGG);
    ctx.call("inbox.voice_note_retry", json!({ "id": id })).await.unwrap();
    advance_until(&w.k, "second try", || !events(&w.k, "edited").is_empty()).await;
    assert_eq!(message(&w.k, &id).await["text"], "Tuesday works");
    assert_eq!(events(&w.k, "received").len(), 1, "a message arrives once");
    assert_eq!(w.bot.downloaded.load(SeqCst), 1, "the kept file is used again");
    assert!(ctx.call("inbox.voice_note_retry", json!({ "id": id })).await.is_err());
    w.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_passing_fault_is_tried_again_without_fetching_twice() {
    let w = world(true, vec![Say::Fail(Code::Unavailable), Say::Words("Yes")], json!({})).await;
    let id = arrive(&w).await;
    assert_eq!(message(&w.k, &id).await["text"], "Yes");
    assert_eq!(w.stub.heard.load(SeqCst), 2);
    assert_eq!(w.bot.downloaded.load(SeqCst), 1);
    w.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recognizer_that_never_answers_is_given_up_on() {
    let w = world(true, vec![Say::Hang, Say::Hang, Say::Hang], json!({ "voice_note_seconds": 1 })).await;
    let id = arrive(&w).await;
    let m = message(&w.k, &id).await;
    assert_eq!(m["meta"]["voice_note"]["state"], "file_only", "{m}");
    assert_eq!(w.stub.heard.load(SeqCst), 3);
    assert_eq!(events(&w.k, "received").len(), 1);
    w.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_spoken_stop_is_honoured() {
    let w = world(true, vec![Say::Words("Stop.")], json!({})).await;
    arrive(&w).await;
    assert_eq!(events(&w.k, "received")[0]["opted_out"], true);
    assert_eq!(events(&w.k, "opted_out").len(), 1);
    w.k.shutdown().await;
}
